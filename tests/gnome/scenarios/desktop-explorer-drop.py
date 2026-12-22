"""Real private Wayland drags from Explorer onto the desktop (1.0.2: the desktop used to refuse them).

1. A file dragged from an Explorer folder onto an empty desktop cell is moved into ~/Desktop (same drive), byte for
   byte, appears in that cell and is selected.
2. With Ctrl held it is copied: the source stays.
3. Onto a folder icon on the desktop it is moved into that folder.
4. Ctrl+Z on the desktop moves it back where it came from.
Run like desktop-app-drop.py: --session-mode winpoint, --source worktree, a nineteen-program --build-dir.
"""
import hashlib
import importlib.util
from pathlib import Path


def _load(name, file):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(file))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


D = _load('explorer_drop_app', 'desktop-app-drop.py')
G, MM = D.G, D.MM
EXPLORER = 'drop-explorer'
NAMES = ('Verplaats mij #1 één.txt', 'Kopieer mij 100%.txt', 'In de map.txt')
FOLDER = 'Doelmap'
KEYS_MIME = 'application/x-win11shell-keys'


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None


def explorer_point(h, name):
    tops = h.state(EXPLORER)
    found = h.find(EXPLORER, cls='xp-item-name', state=tops, where=lambda n: n.get('label') in (name, Path(name).stem))
    if not found:
        return None
    node = found[0]
    top = tops[node['top']]
    frame = h._frame(h.surface(EXPLORER), top)
    if not frame or not node.get('rect'):
        return None
    x, y = D.center(node['rect'])
    return [frame['x'] + x * frame['w'] / top['width'], frame['y'] + y * frame['h'] / top['height']]


def cell_point(h, cell):
    """The screen point of a desktop cell's icon centre (as desktop-app-drop.py's grid target)."""
    top = MM.desk_top(h)
    m = G.metrics(h, top, 'medium', 1.0, False)
    tile = MM.node_named(top, 'desktop-item-' + FOLDER)
    px, py = G.spot(m, cell)
    frame = MM.desktop_windows(h)['io.github.win11shell.Desktop']['frame']
    return [frame[0] + (px + tile['rect'][2] / 2) * frame[2] / top['width'],
            frame[1] + (py + tile['rect'][3] / 2) * frame[3] / top['height']]


def drag(h, start, end, ctrl=False):
    """Press on `start`, move to `end` in 24 steps, release; with `ctrl` Ctrl goes down halfway (during the drag,
    as people do; a Ctrl press on the item would be a selection click in Explorer) and up after the release."""
    path = [[round(start[0] + (end[0] - start[0]) * i / 24), round(start[1] + (end[1] - start[1]) * i / 24)]
            for i in range(1, 25)]
    try:
        MM.pointer(h, [['move', *map(round, start)], ['wait', 160], ['down', 1], ['wait', 120]]
                   + [['move', *p] for p in path[:12]])
        if ctrl:
            D.modifier(h, True)
        MM.pointer(h, [['move', *p] for p in path[12:]] + [['wait', 220]])
    finally:
        D.release(h)
        if ctrl:
            D.modifier(h, False)


def run(h):
    original = G.settings(h)
    old_text = h.gsettings_get('org.gnome.desktop.interface', 'text-scaling-factor')
    home = h.hm.RUN / 'home'
    desktop, source = home / 'Desktop', home / 'Documents' / 'Sleepbron'
    folder = desktop / FOLDER
    made = []
    explorer_open = False
    try:
        h.eval(MM.KEYBOARD_PREPARE_JS)
        h.eval('(()=>{const ws=global.get_window_actors().map(a=>a.meta_window).filter(w=>'
               'w.get_window_type()===Meta.WindowType.NORMAL&&!w.minimized);for(const w of ws)w.minimize();'
               'return ws.length;})()')
        G.configure(h, 'medium', 1.0)
        source.mkdir(parents=True)
        made.append(source)
        payload = {}
        for i, name in enumerate(NAMES):
            (source / name).write_bytes(f'Explorer to desktop payload {i}\n'.encode())
            payload[name] = digest(source / name)
        folder.mkdir()
        made.append(folder)
        G.settings_set(h, 'desktop.positions', {'::thispc': {'x': 0, 'y': 0}, '::trash': {'x': 0, 'y': 1},
                                               FOLDER: {'x': 0, 'y': 2}})
        h.until(lambda: D.desktop_point(h, FOLDER), 'the desktop folder is visible', 15)
        D.close_prior_explorers(h)
        explorer = h.open('explorer', path=str(source), name=EXPLORER)
        explorer_open = True
        monitor = next(m for m in h.monitors() if m['primary'])
        D.place_window(h, explorer.pid, [monitor['x'] + monitor['w'] - 700, monitor['y'] + 120, 660, 520])

        # 1. Move onto an empty cell.
        moved = NAMES[0]
        start = h.until(lambda: explorer_point(h, moved), 'Explorer shows the files to drag', 15)
        drag(h, start, cell_point(h, {'x': 3, 'y': 1}))
        h.until(lambda: (desktop / moved).is_file() and not (source / moved).exists() or None,
                'a plain drag moves the file into the desktop folder', 15)
        h.require('the moved file is byte-identical', digest(desktop / moved) == payload[moved])
        h.until(lambda: D.desktop_point(h, moved), 'the moved file shows on the desktop', 10)
        place = D.positions(h).get(moved)
        h.check('the moved file sits in the cell it was dropped on', place == {'x': 3, 'y': 1}, position=place)
        h.check('the moved file is selected', D.selected_desktop(h) == {moved}, selected=sorted(D.selected_desktop(h)))
        # Explorer reports the keys held at the drop (drag_keys.rs); the desktop asks on every drop of Explorer's and
        # uses the answer on Hyprland, which hides Ctrl and Shift. Here it proves the answer arrives in a real drag.
        last = h.native({'native': 'desktop-dnd-state'})['nativeSession']['lastForeignDrop'] or {}
        h.check('an Explorer drag offers the keys held at the drop', KEYS_MIME in (last.get('formats') or []),
                formats=last.get('formats'))
        h.check('Explorer answers no Ctrl and no Shift for a plain drag',
                last.get('reportedKeys') == {'ctrl': False, 'shift': False}, reported=last.get('reportedKeys'))
        h.screenshot('explorer-file-moved-onto-desktop', settle=0.3)

        # 2. Ctrl copies.
        copied = NAMES[1]
        start = h.until(lambda: explorer_point(h, copied), 'Explorer still shows the second file', 10)
        drag(h, start, cell_point(h, {'x': 3, 'y': 2}), ctrl=True)
        h.until(lambda: (desktop / copied).is_file() or None, 'a Ctrl drag copies the file onto the desktop', 15)
        h.require('Ctrl keeps the source and the copy is byte-identical',
                  digest(source / copied) == digest(desktop / copied) == payload[copied])
        # GNOME decides by its own Ctrl; what Explorer saw is recorded only (Hyprland's case is checked by hand).
        h.record('desktop-explorer-drop.ctrl-reported',
                 (h.native({'native': 'desktop-dnd-state'})['nativeSession']['lastForeignDrop'] or {}).get('reportedKeys'))

        # 3. Onto a folder icon.
        into = NAMES[2]
        start = h.until(lambda: explorer_point(h, into), 'Explorer still shows the third file', 10)
        target = h.until(lambda: D.desktop_point(h, FOLDER), 'the desktop folder is a drop target', 5)
        drag(h, start, target)
        h.until(lambda: (folder / into).is_file() and not (source / into).exists() or None,
                'a drag onto a desktop folder moves the file into it', 15)
        h.require('the file in the folder is byte-identical', digest(folder / into) == payload[into])

        # 4. Ctrl+Z on the desktop moves it back.
        MM.click_at(h, *cell_point(h, {'x': 5, 'y': 4}))
        h.sleep(0.4)
        D.modifier(h, True)
        try:
            MM.key(h, 'z')
        finally:
            D.modifier(h, False)
        h.until(lambda: (source / into).is_file() and not (folder / into).exists() or None,
                'Ctrl+Z moves the file back to its Explorer folder', 15)
        h.screenshot('explorer-drops-after-undo', settle=0.3)

        failed = [c['check'] for c in h.results['checks'] if not c['ok']]
        h.require('All Explorer-to-desktop checks passed', not failed, failed=failed)
    finally:
        if explorer_open:
            h.close(EXPLORER)
        for name in NAMES:
            for leftover in (desktop / name, folder / name):
                if leftover.is_file():
                    leftover.unlink()
        for path in reversed(made):
            for child in sorted(path.glob('*'), reverse=True):
                if child.is_file():
                    child.unlink()
            if path.is_dir():
                path.rmdir()
        G.settings_set(h, 'desktop', original.get('desktop', {}))
        h.gsettings_set('org.gnome.desktop.interface', 'text-scaling-factor', old_text)
