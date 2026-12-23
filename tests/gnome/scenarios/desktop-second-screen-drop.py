"""Real private Wayland drags from Explorer onto the desktop of the second monitor (1.0.7, Robin: "problemen met multi
screen. dan kan je niet naar desktop slepen").

The icons live on the main display's desktop; every other monitor has a desktop window of its own (screens.rs). As
on Windows, that desktop takes files too (dnd.rs install_screen): they go into ~/Desktop by the same rules and appear
among the icons on the main display.

1. A file dragged from Explorer (on monitor 1) onto the empty desktop of monitor 2 is moved into ~/Desktop (same
   drive), byte for byte, and shows on the desktop.
2. With Ctrl held it is copied: the source stays.

Run with a second monitor, like multi-monitor.py, and a nineteen-program --build-dir, like desktop-explorer-drop.py:
    tools/heavy.sh --min-mb 2560 --tag ssd -- python3 -B tests/gnome/harness.py launch run --lang nl \\
        --session-mode winpoint --source worktree --build-dir <dir> --second-monitor 1280x960 \\
        --scenario tests/gnome/scenarios/desktop-second-screen-drop.py
"""
import importlib.util
from pathlib import Path


def _load(name, file):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(file))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


E = _load('explorer_drop', 'desktop-explorer-drop.py')
D, G, MM = E.D, E.G, E.MM
E.EXPLORER = EXPLORER = 'second-screen-explorer'
NAMES = ('Naar scherm twee.txt', 'Kopie naar scherm twee.txt')


def second_screen_point(h):
    """The middle of the second monitor, low enough to miss its own taskbar: empty desktop there."""
    other = [m for m in h.monitors() if not m['primary']]
    if not other:
        return None
    m = other[0]
    return [m['x'] + m['w'] / 2, m['y'] + m['h'] * 0.4]


def run(h):
    original = G.settings(h)
    home = h.hm.RUN / 'home'
    desktop, source = home / 'Desktop', home / 'Documents' / 'Sleepbron twee'
    made = []
    explorer_open = False
    try:
        h.require('two monitors', len(h.monitors()) == 2, monitors=h.monitors())
        h.eval(MM.KEYBOARD_PREPARE_JS)
        h.eval('(()=>{const ws=global.get_window_actors().map(a=>a.meta_window).filter(w=>'
               'w.get_window_type()===Meta.WindowType.NORMAL&&!w.minimized);for(const w of ws)w.minimize();'
               'return ws.length;})()')
        source.mkdir(parents=True)
        made.append(source)
        payload = {}
        for i, name in enumerate(NAMES):
            (source / name).write_bytes(f'Second screen payload {i}\n'.encode())
            payload[name] = E.digest(source / name)
        h.until(lambda: MM.desktop_windows(h).get('io.github.win11shell.SecondaryDesktop.Monitor1') or None,
                'monitor 2 has a desktop window of its own', 15)
        D.close_prior_explorers(h)
        explorer = h.open('explorer', path=str(source), name=EXPLORER)
        explorer_open = True
        monitor = next(m for m in h.monitors() if m['primary'])
        D.place_window(h, explorer.pid, [monitor['x'] + monitor['w'] - 700, monitor['y'] + 120, 660, 520])
        target = second_screen_point(h)

        # 1. A plain drag onto monitor 2 moves the file into the desktop folder.
        moved = NAMES[0]
        start = h.until(lambda: E.explorer_point(h, moved), 'Explorer shows the files to drag', 15)
        E.drag(h, start, target)
        h.until(lambda: (desktop / moved).is_file() and not (source / moved).exists() or None,
                'a plain drag onto the second monitor moves the file into the desktop folder', 15)
        h.require('the moved file is byte-identical', E.digest(desktop / moved) == payload[moved])
        h.until(lambda: D.desktop_point(h, moved), 'the moved file shows among the icons on the main display', 10)
        h.screenshot('second-screen-file-moved', settle=0.3)

        # 2. Ctrl copies.
        copied = NAMES[1]
        start = h.until(lambda: E.explorer_point(h, copied), 'Explorer still shows the second file', 10)
        E.drag(h, start, target, ctrl=True)
        h.until(lambda: (desktop / copied).is_file() or None,
                'a Ctrl drag onto the second monitor copies the file onto the desktop', 15)
        h.require('Ctrl keeps the source and the copy is byte-identical',
                  E.digest(source / copied) == E.digest(desktop / copied) == payload[copied])
        h.until(lambda: D.desktop_point(h, copied), 'the copy shows among the icons on the main display', 10)

        failed = [c['check'] for c in h.results['checks'] if not c['ok']]
        h.require('All second-screen drop checks passed', not failed, failed=failed)
    finally:
        if explorer_open:
            h.close(EXPLORER)
        for name in NAMES:
            if (desktop / name).is_file():
                (desktop / name).unlink()
        for path in reversed(made):
            for child in sorted(path.glob('*'), reverse=True):
                if child.is_file():
                    child.unlink()
            if path.is_dir():
                path.rmdir()
        G.settings_set(h, 'desktop', original.get('desktop', {}))
