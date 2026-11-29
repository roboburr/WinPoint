"""Real private Wayland DND: two desktop files into an independent GTK app, then Escape.

Run through the heavy/harness path with --session-mode winpoint, --source worktree,
the reviewed nineteen-program --build-dir and this --scenario. The shell-fixes scenario
checks internal grid/folder behavior separately. This receiver never mutates source files.
"""
import hashlib
import importlib.util
import json
from pathlib import Path
import sys

_spec = importlib.util.spec_from_file_location('desktop_drop_grid', Path(__file__).with_name('desktop-grid-edge.py'))
G = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(G)
MM = G.MM
NAMES = ('DND space # één.txt', 'DND 100% 日本語.txt')
FORMATS = {'text/uri-list', 'application/x-win11shell-paths', 'text/plain;charset=utf-8'}
EXPLORER = 'dnd-explorer'
FOLDER = 'DND target folder'


def receiver_state(path):
    return json.loads(path.read_text()) if path.exists() else None


def geometry(h, pid):
    return h.eval('(()=>{const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_pid()==='
        + str(pid) + '&&w.get_window_type()===Meta.WindowType.NORMAL);if(!w)return null;'
        'const r=w.get_frame_rect();return {x:r.x,y:r.y,w:r.width,h:r.height,'
        'mapped:Boolean(w.get_compositor_private()?.mapped)};})()')


def stable_geometry(h, pid, expected=None):
    previous, repeats = None, 0
    def ready():
        nonlocal previous, repeats
        frame = geometry(h, pid)
        if not frame or not frame['mapped'] or frame['w'] <= 0 or frame['h'] <= 0:
            return None
        repeats = repeats + 1 if frame == previous else 0
        previous = frame
        # The client can enforce a larger minimum size; stage position must match.
        positioned = expected is None or all(abs(frame[k] - v) <= 2 for k, v in zip(('x', 'y'), expected[:2]))
        return frame if positioned and repeats >= 3 else None
    return h.until(ready, 'mapped private window reaches stable geometry', 12, .15)


def place_window(h, pid, rect):
    before = stable_geometry(h, pid)
    h.record('desktop-app-drop.placement-request.' + str(pid), {'requested': rect, 'before': before})
    h.eval('(()=>{const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_pid()==='
        + str(pid) + '&&w.get_window_type()===Meta.WindowType.NORMAL);if(!w)return false;'
        'if(w.is_maximized())w.unmaximize();w.move_resize_frame(false,' + ','.join(map(str, rect))
        + ');Main.activateWindow(w,global.get_current_time());return true;})()')
    try:
        actual = stable_geometry(h, pid, rect)
    except TimeoutError:
        h.record('desktop-app-drop.placement-timeout.' + str(pid), {'requested': rect, 'actual': geometry(h, pid)})
        raise
    h.record('desktop-app-drop.placement-actual.' + str(pid), {'requested': rect, 'actual': actual})
    return actual


def receiver_target(h, pid, label):
    frame = stable_geometry(h, pid)
    point = [frame['x'] + frame['w'] / 2, frame['y'] + frame['h'] / 2]
    h.record('desktop-app-drop.target.' + label, {'actual': frame, 'point': point})
    return point


def close_prior_explorers(h):
    # A second Explorer launch is forwarded to its running GApplication and emits no
    # new boot row. A surface alias alone cannot give the harness an independent boot.
    h.record('desktop-app-drop.closed-prior-explorer-windows', h.eval(
        '(()=>{const ws=global.get_window_actors().map(a=>a.meta_window).filter(w=>'
        'w.get_wm_class()==="io.github.win11shell.Explorer");'
        'const pids=[...new Set(ws.map(w=>w.get_pid()))];'
        'for(const w of ws)w.delete(global.get_current_time());return {count:ws.length,pids};})()'))
    query = ('(()=>{const G=imports.gi.Gio,L=imports.gi.GLib;return G.DBus.session.call_sync('
        '"org.freedesktop.DBus","/org/freedesktop/DBus","org.freedesktop.DBus","NameHasOwner",'
        'new L.Variant("(s)",["io.github.win11shell.Explorer"]),new L.VariantType("(b)"),'
        'G.DBusCallFlags.NO_AUTO_START,1000,null).deep_unpack()[0];})()')
    h.until(lambda: h.eval(query) is False, 'previous private Explorer GApplication releases its name', 15)
    for surface in h.surfaces.values():
        if surface.kind == 'explorer':
            surface.dead = True


def drag_diagnostics(h, label, report, pid):
    """Called before mouse-up, while the failed native drag is still observable."""
    tops = []
    for top in h.native_state():
        nodes = [{'name': n.get('name'), 'rect': n.get('rect'), 'classes': n.get('classes')}
                 for n in MM.lib_tree(top) if str(n.get('name', '')).startswith('desktop')][:32]
        if nodes:
            tops.append({'title': top.get('title'), 'size': [top.get('width'), top.get('height')],
                         'mapped': top.get('mapped'), 'focus': top.get('focus'), 'nodes': nodes})
    h.record('desktop-app-drop.held-diagnostics.' + label, {'nativeDesktop': tops,
        'dragState': h.native({'native': 'desktop-dnd-state'}),
        'receiverGeometry': geometry(h, pid), 'receiverReport': receiver_state(report),
        'pointer': h.eval('global.get_pointer().slice(0,2)'), 'desktops': MM.desktop_windows(h)})
    h.screenshot('desktop-drop-held-' + label, settle=0)


def wait_enter(h, label, report, pid, entered):
    h.record('desktop-app-drop.drag-state.' + label, h.native({'native': 'desktop-dnd-state'}))
    try:
        return h.until(lambda: receiver_state(report)['enters'] > entered, label, 10)
    except TimeoutError:
        try:
            drag_diagnostics(h, label, report, pid)
        except Exception as error:
            h.record('desktop-app-drop.diagnostics-error', str(error))
        raise


def modifier(h, down):
    h.eval('(async()=>{const C=(await import("gi://Clutter")).default,G=(await import("gi://GLib")).default;'
        'globalThis.__mmKeyboard?.notify_keyval(G.get_monotonic_time(),C.KEY_Control_L,C.KeyState.'
        + ('PRESSED' if down else 'RELEASED') + ');return true;})()')


def center(rect):
    return [rect[0] + rect[2] / 2, rect[1] + rect[3] / 2]


def desktop_points(h):
    top = MM.desk_top(h)
    if not top:
        return None
    frame = MM.desktop_windows(h).get('io.github.win11shell.Desktop', {}).get('frame')
    nodes = [MM.node_named(top, 'desktop-item-' + name) for name in NAMES]
    if not frame or not all(node and node.get('rect') for node in nodes):
        return None
    return [[frame[0] + p[0] * frame[2] / top['width'], frame[1] + p[1] * frame[3] / top['height']]
            for p in map(lambda node: center(node['rect']), nodes)]


def selected_desktop(h):
    top = MM.desk_top(h)
    return {n['name'].removeprefix('desktop-item-') for n in MM.lib_tree(top or {})
            if n.get('name', '').startswith('desktop-item-') and 'is-selected' in n.get('classes', [])}


def explorer_points(h):
    tops = h.state(EXPLORER)
    nodes = [h.find(EXPLORER, cls='xp-item-name', state=tops,
                    where=lambda n, name=name: n.get('label') in (name, Path(name).stem)) for name in NAMES]
    if not all(nodes):
        return None
    result = []
    for found in nodes:
        node = found[0]
        top = tops[node['top']]
        frame = h._frame(h.surface(EXPLORER), top)
        if not frame or not node.get('rect'):
            return None
        x, y = center(node['rect'])
        result.append([frame['x'] + x * frame['w'] / top['width'], frame['y'] + y * frame['h'] / top['height']])
    return result


def select_two(h, points):
    MM.click_at(h, *points[0])
    modifier(h, True)
    try:
        MM.click_at(h, *points[1])
    finally:
        modifier(h, False)


def drag_held(h, start, end):
    steps = [['move', *map(round, start)], ['wait', 160], ['down', 1], ['wait', 120]]
    steps += [['move', round(start[0] + (end[0] - start[0]) * i / 24),
               round(start[1] + (end[1] - start[1]) * i / 24)] for i in range(1, 25)]
    steps += [['wait', 220]]
    MM.pointer(h, steps)


def release(h):
    MM.pointer(h, [['up', 1], ['wait', 180]])


def snapshot(files):
    return {p.name: {'size': p.stat().st_size, 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
            for p in files if p.is_file()}


def positions(h):
    return G.settings(h).get('desktop', {}).get('positions', {})


def desktop_point(h, key):
    top = MM.desk_top(h)
    node = MM.node_named(top, 'desktop-item-' + key) if top else None
    if not node or not node.get('rect'):
        return None
    frame = MM.desktop_windows(h)['io.github.win11shell.Desktop']['frame']
    x, y = center(node['rect'])
    return [frame[0] + x * frame[2] / top['width'], frame[1] + y * frame[3] / top['height']]


def assert_payload(h, label, received, files):
    h.require(label + ': typed FileList has both absolute local paths', received['receivedType'] == 'GdkFileList'
              and len(received['paths']) == 2 and set(received['paths']) == {str(p) for p in files}, received=received)
    h.require(label + ': URI encoding preserves spaces, Unicode, # and %',
              set(received['uris']) == {p.as_uri() for p in files}, uris=received['uris'])
    h.require(label + ': same public file formats as Explorer', FORMATS <= set(received['mimeTypes']),
              advertised=received['mimeTypes'])
    h.require(label + ': independent COPY-only target negotiated COPY', received['accepted']
              and received['negotiatedAction'] == 'copy' and received['actions'] == received['targetActions'] == 1,
              actions=received['actions'], targetActions=received['targetActions'])


def run(h):
    original = G.settings(h)
    old_text = h.gsettings_get('org.gnome.desktop.interface', 'text-scaling-factor')
    desktop = h.hm.RUN / 'home/Desktop'
    files = [desktop / name for name in NAMES]
    folder = desktop / FOLDER
    report = h.hm.RUN / 'logs/desktop-drop-receiver.json'
    receiver = None
    created, explorer_open, folder_created = [], False, False
    try:
        h.eval(MM.KEYBOARD_PREPARE_JS)
        # Earlier scenarios can leave a maximized Explorer above the desktop. This is
        # only the harness's private compositor; leave desktop/dock surfaces untouched.
        h.record('desktop-app-drop.minimized-prior-windows', h.eval(
            '(()=>{const ws=global.get_window_actors().map(a=>a.meta_window).filter(w=>'
            'w.get_window_type()===Meta.WindowType.NORMAL&&!w.minimized);'
            'for(const w of ws)w.minimize();return ws.length;})()'))
        G.configure(h, 'medium', 1.0)
        folder.mkdir()
        folder_created = True
        for i, path in enumerate(files):
            with path.open('xb') as stream:
                stream.write(f'Private desktop drag payload {i}\n'.encode())
            created.append(path)
        h.until(lambda: desktop_points(h), 'both private desktop files visible', 15)
        G.settings_set(h, 'desktop.positions', {'::thispc': {'x': 0, 'y': 0}, '::trash': {'x': 0, 'y': 1},
            NAMES[0]: {'x': 1, 'y': 0}, NAMES[1]: {'x': 1, 'y': 1}, FOLDER: {'x': 2, 'y': 0}})
        h.sleep(.9)  # Let initial placement/settings persistence finish before the immutable baseline.
        before_files, before_pos = snapshot(files), positions(h)
        receiver = h.spawn('desktop-drop-receiver', ['/usr/bin/python3', '-B',
            str(Path(__file__).parents[1] / 'lib/desktop_drop_receiver.py'), '--report', str(report)])
        h.until(lambda: (s if (s := receiver_state(report)) and s['ready'] else None), 'independent GTK receiver ready', 15)
        monitor = next(m for m in h.monitors() if m['primary'])
        place_window(h, receiver.pid, [monitor['x'] + monitor['w'] - 520, monitor['y'] + 250, 480, 320])
        points = h.until(lambda: desktop_points(h), 'desktop source coordinates', 10)
        select_two(h, points)
        h.until(lambda: selected_desktop(h) == set(NAMES), 'real Ctrl-click selects both files', 5)
        h.require('desktop selection contains exactly the two real files', selected_desktop(h) == set(NAMES))
        entered = receiver_state(report)['enters']
        target = receiver_target(h, receiver.pid, 'desktop-copy')
        try:
            drag_held(h, points[0], target)
            wait_enter(h, 'real-desktop-drag-enters-another-app', report, receiver.pid, entered)
        finally:
            release(h)
        result = h.until(lambda: (s if (s := receiver_state(report)) and len(s['drops']) == 1 else None),
                         'independent receiver gets the first drop', 10)
        assert_payload(h, 'desktop → app', result['drops'][0], files)
        h.sleep(.7)
        h.require('external COPY keeps both source files byte-identical', snapshot(files) == before_files)
        h.require('external app drop does not save icon coordinates', positions(h) == before_pos,
                  before=before_pos, after=positions(h))
        h.screenshot('desktop-two-files-dropped-in-independent-app', settle=.2)

        # Enter the same target while holding the mouse, then cancel before release.
        select_two(h, h.until(lambda: desktop_points(h), 'sources remain visible after external drop', 5))
        entered, dropped = receiver_state(report)['enters'], len(receiver_state(report)['drops'])
        target = receiver_target(h, receiver.pid, 'desktop-cancel')
        try:
            drag_held(h, desktop_points(h)[0], target)
            wait_enter(h, 'second-real-drag-reaches-receiver', report, receiver.pid, entered)
            MM.key(h, 'Escape')
            h.sleep(.3)
        finally:
            release(h)
        h.sleep(.7)
        h.require('Escape cancels the native drag without another drop', len(receiver_state(report)['drops']) == dropped)
        h.require('cancelled external drag leaves source bytes and positions unchanged',
                  snapshot(files) == before_files and positions(h) == before_pos)

        # Use the same independent target for Explorer's established public contract.
        close_prior_explorers(h)
        explorer = h.open('explorer', path=str(desktop), name=EXPLORER)
        explorer_open = True
        place_window(h, explorer.pid, [monitor['x'] + 20, monitor['y'] + 140, 680, 520])
        points = h.until(lambda: explorer_points(h), 'Explorer shows the same two source files', 15)
        select_two(h, points)
        entered = receiver_state(report)['enters']
        target = receiver_target(h, receiver.pid, 'explorer-reference')
        try:
            drag_held(h, points[0], target)
            wait_enter(h, 'real-explorer-drag-enters-same-app', report, receiver.pid, entered)
        finally:
            release(h)
        result = h.until(lambda: (s if (s := receiver_state(report)) and len(s['drops']) == 2 else None),
                         'Explorer reference drop arrives', 10)
        reference = result['drops'][1]
        assert_payload(h, 'Explorer → app reference', reference, files)
        h.require('desktop and Explorer expose the same file/URI contract to another app',
                  set(reference['paths']) == set(result['drops'][0]['paths'])
                  and set(reference['uris']) == set(result['drops'][0]['uris'])
                  and FORMATS <= set(reference['mimeTypes']) & set(result['drops'][0]['mimeTypes']))
        h.require('both real COPY sources still exist unchanged and desktop positions stay saved',
                  snapshot(files) == before_files and positions(h) == before_pos)
        h.close(EXPLORER)
        explorer_open = False

        # A real file uses GdkDrag/GdkDropTarget internally too (special Trash drags do not).
        point = h.until(lambda: desktop_point(h, NAMES[0]), 'normal desktop drag source remains visible', 5)
        MM.click_at(h, *point)
        h.until(lambda: selected_desktop(h) == {NAMES[0]}, 'single normal file selected for internal drag', 5)
        before_internal = positions(h)
        top = MM.desk_top(h)
        m = G.metrics(h, top, 'medium', 1.0, False)
        occupied = {(round(p['x']), round(p['y'])) for p in before_internal.values()}
        cell = next(({'x': c, 'y': r} for c in range(2, min(6, m['cols'])) for r in range(2, m['rows'])
                     if (c, r) not in occupied), None)
        h.require('an empty desktop cell exists left of the receiver', cell is not None)
        tile = MM.node_named(top, 'desktop-item-' + NAMES[0])
        px, py = G.spot(m, cell)
        frame = MM.desktop_windows(h)['io.github.win11shell.Desktop']['frame']
        grid_target = [frame[0] + (px + tile['rect'][2] / 2) * frame[2] / top['width'],
                       frame[1] + (py + tile['rect'][3] / 2) * frame[3] / top['height']]
        try:
            drag_held(h, point, grid_target)
        finally:
            release(h)
        def placed():
            p = positions(h).get(NAMES[0])
            return p if p and all(abs(p[k] - cell[k]) < .04 for k in ('x', 'y')) else None
        h.until(placed, 'normal file internal drop saves the requested grid cell', 10)
        h.require('normal file internal drag preserves bytes and all other stored positions',
                  snapshot(files) == before_files and all(positions(h).get(k) == v
                    for k, v in before_internal.items() if k != NAMES[0]))

        # Drop that one file on our own empty folder: one resulting file, unchanged bytes.
        point = desktop_point(h, NAMES[0])
        folder_point = h.until(lambda: desktop_point(h, FOLDER), 'own folder drop target is visible', 5)
        try:
            drag_held(h, point, folder_point)
        finally:
            release(h)
        moved = folder / NAMES[0]
        h.until(lambda: not files[0].exists() and moved.is_file(), 'normal internal folder drop moves the file', 15)
        h.require('internal folder drop has one byte-identical result and leaves the other source untouched',
                  {p.name for p in folder.iterdir()} == {NAMES[0]}
                  and snapshot([moved])[NAMES[0]] == before_files[NAMES[0]]
                  and snapshot([files[1]])[NAMES[1]] == before_files[NAMES[1]])
        h.require('internal drops never reach the unrelated app receiver', len(receiver_state(report)['drops']) == 2)
        h.record('desktop-app-drop.receiver', receiver_state(report))
    finally:
        modifier(h, False)
        release(h)
        if explorer_open:
            h.close(EXPLORER)
        if receiver and receiver.poll() is None:
            receiver.terminate()
            receiver.wait(timeout=10)
        for path in created:
            if path.is_file():
                path.unlink()
        if folder_created:
            moved = folder / NAMES[0]
            if moved.is_file():
                moved.unlink()
            # Preserve unexpected results on failure for inspection; remove only our empty fixture folder.
            try:
                folder.rmdir()
            except OSError:
                pass
        G.settings_set(h, 'desktop', original.get('desktop', {}))
        G.settings_set(h, 'taskbar.autoHide', original.get('taskbar', {}).get('autoHide', False))
        G.restore_text_scale(h, old_text)
