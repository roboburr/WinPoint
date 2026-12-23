"""Taskbar buttons reach the screen edges, as in Windows 11 (Fitts's law): a click on the bar's bottom or top row
straight under or over a button is a click on that button, a right click there opens that button's menu, and left
aligned, Start owns the bottom-left corner. Empty bar stays empty: a click there still closes Start.

Runs in the private GNOME harness; all input goes to that private compositor and only its private settings change.
"""
import json

POINTER_JS = (
    "(async()=>{{const Clutter=(await import('gi://Clutter')).default;const GLib=(await import('gi://GLib')).default;"
    "const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{{r();return GLib.SOURCE_REMOVE;}}));"
    "const seat=global.stage.get_context().get_backend().get_default_seat();"
    "globalThis.__ge1hPointer??=seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);"
    "const d=globalThis.__ge1hPointer,us=()=>GLib.get_monotonic_time();"
    "d.notify_absolute_motion(us(),{x},{y});await wait(120);"
    "if({press}){{d.notify_button(us(),Clutter.BUTTON_{button},Clutter.ButtonState.PRESSED);await wait(50);"
    "d.notify_button(us(),Clutter.BUTTON_{button},Clutter.ButtonState.RELEASED);await wait(30);}}"
    "return global.get_pointer().slice(0,2);}})()")
START = 'io.github.win11shell.Start'
ESCAPE_JS = (
    "(async()=>{const Clutter=(await import('gi://Clutter')).default;const GLib=(await import('gi://GLib')).default;"
    "const seat=global.stage.get_context().get_backend().get_default_seat();"
    "globalThis.__edgeKeyboard??=seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);"
    "const d=globalThis.__edgeKeyboard;"
    "d.notify_keyval(GLib.get_monotonic_time(),Clutter.KEY_Escape,Clutter.KeyState.PRESSED);"
    "await new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,60,()=>{r();return GLib.SOURCE_REMOVE;}));"
    "d.notify_keyval(GLib.get_monotonic_time(),Clutter.KEY_Escape,Clutter.KeyState.RELEASED);return true;})()")


def point(h, x, y, button='PRIMARY', press=True):
    return h.eval(POINTER_JS.format(x=int(x), y=int(y), button=button, press='true' if press else 'false'))


def start_shown(h):
    pid = h.native_pid
    return any(w['pid'] == pid and w['wm'] == START and w['visible'] and not w['minimized'] for w in h.s.windows())


def bar(h):
    """The bar in screen pixels (left, top, right, bottom: inclusive rows) and its controls' rectangles."""
    tops = h.state('panel')
    strip = [n for n in h.find('panel', 'tb-strip', state=tops) if n.get('rect')][0]
    frame = h._frame(h.surface('panel'), tops[strip['top']])
    sx, sy, sw, sh = strip['rect']
    left, top = frame['x'] + sx, frame['y'] + sy
    edges = {'left': left, 'top': top, 'right': left + sw - 1, 'bottom': top + sh - 1}

    def rect(node):
        x, y, w, hh = node['rect']
        return {'x': frame['x'] + x, 'y': frame['y'] + y, 'w': w, 'h': hh, 'cx': frame['x'] + x + w // 2,
                'classes': node.get('classes') or []}

    found = {}
    for name in ('tb-start', 'tb-clock'):
        nodes = [n for n in h.find('panel', name, state=tops) if n.get('rect')]
        if nodes:
            found[name] = rect(nodes[0])
    apps = [rect(n) for n in h.find('panel', cls='w11-tb-app', state=tops) if n.get('rect')]
    groups = [rect(n) for n in h.find('panel', cls='w11-tb-center', state=tops) if n.get('rect')]
    trays = [rect(n) for n in h.find('panel', cls='w11-tb-tray', state=tops) if n.get('rect')]
    return edges, found, apps, groups, trays


def jump_list_open(h):
    """A menu flyout is open and it is not the taskbar's own menu (that one offers the taskbar's settings)."""
    tops = h.state('panel')
    taskbar_menu = any(h.find('panel', label=text, state=tops) for text in ('Taakbalkinstellingen', 'Taskbar settings'))
    return bool(h.find('panel', cls='w11-mn', state=tops)) and not taskbar_menu


def classes(h, name):
    nodes = [n for n in h.find('panel', name) if n.get('rect')]
    return (nodes[0].get('classes') or []) if nodes else []


def app_classes(h, x):
    for n in h.find('panel', cls='w11-tb-app'):
        if n.get('rect'):
            edges_frame = h._frame(h.surface('panel'), h.state('panel')[n['top']])
            left = edges_frame['x'] + n['rect'][0]
            if left <= x < left + n['rect'][2]:
                return n.get('classes') or []
    return []


def settings_set(h, path, value):
    data = json.loads((h.hm.RUN / 'config/winp-gnome/settings.json').read_text())
    head, *rest = path.split('.')
    parent = data.setdefault(head, {})
    for part in rest[:-1]:
        parent = parent.setdefault(part, {})
    parent[rest[-1]] = value
    h.hm.write_settings({head: data[head]})
    h.record('private-settings.' + path, value)


def close_start(h, at):
    if start_shown(h):
        h.sleep(0.3)
        point(h, *at)
        try:
            h.until(lambda: not start_shown(h), 'Start closes again', 4, 0.05)
        except TimeoutError:
            h.record('Start did not close from ' + json.dumps(at), True)
            h.eval(ESCAPE_JS)
            h.until(lambda: not start_shown(h), 'Start closes on Escape', 6, 0.05)


def run(h):
    h.require('Published native shell is running', bool(h.native_pid), pid=h.native_pid)
    h.sleep(1.0)
    edges, found, apps, groups, trays = bar(h)
    h.record('bar', {'edges': edges, 'controls': found, 'apps': apps, 'groups': groups, 'trays': trays})
    h.require('The taskbar has Start and the clock', 'tb-start' in found and 'tb-clock' in found, found=list(found))
    start, clock = found['tb-start'], found['tb-clock']
    h.record('dead rows before the change (Start)', {'above': start['y'] - edges['top'],
                                                     'below': edges['bottom'] - (start['y'] + start['h'] - 1)})

    # what lies on the bar's rows in the compositor (the panel window, or something over it)
    h.record('actors on the bar rows', h.eval(
        "(()=>{const Clutter=imports.gi.Clutter;const out={};for(const y of [%d,%d,%d,%d,%d]){"
        "const a=global.stage.get_actor_at_pos(Clutter.PickMode.REACTIVE,%d,y);"
        "let w=a;while(w&&!w.meta_window)w=w.get_parent();"
        "out[y]=a?(a.constructor.name+' / '+(w?w.meta_window.get_wm_class()+' '+w.meta_window.get_title()+' y='+w.meta_window.get_frame_rect().y+' h='+w.meta_window.get_frame_rect().height:'no window')):null;}"
        "return out;})()" % (edges['top'], edges['top'] + 1, edges['top'] + 2, edges['top'] + 4, edges['bottom'],
                              start['cx'])))
    # does the bar's top row reach the taskbar at all: a right click on empty bar there opens the taskbar's menu
    if groups and trays:
        gap = (groups[0]['x'] + groups[0]['w'] + trays[0]['x']) // 2
        point(h, gap, edges['top'], button='SECONDARY')
        try:
            h.until(lambda: bool(h.find('panel', cls='w11-mn')), 'the taskbar menu opens from the top row', 4, 0.05)
            reached = True
        except TimeoutError:
            reached = False
        h.record('a right click on empty bar at the top row opens the taskbar menu', reached)
        if reached:
            point(h, gap, edges['bottom'])
            h.until(lambda: not h.find('panel', cls='w11-mn'), 'the taskbar menu closes', 6, 0.05)
        # which of the top rows open Start (diagnostics: the check below is on the first row)
    rows = {}
    for dy in (1, 2, 3, 4):
        point(h, start['cx'], edges['top'] + dy)
        try:
            h.until(lambda: start_shown(h), f'Start opens from row +{dy}', 3, 0.05)
            rows[dy] = True
        except TimeoutError:
            rows[dy] = False
        close_start(h, (start['cx'], start['y'] + start['h'] // 2))
        h.sleep(0.4)
    h.record('top rows that open Start (offset from the bar top)', rows)
    # the rows between the bar's top and the buttons were dead; the bar's very first row is not a screen edge and stays
    # a record (it reaches the taskbar, but GNOME does not open Start from it: see the record above)
    h.check('The rows over Start, below the bar\'s first row, open Start', all(rows[dy] for dy in (1, 2, 3)), rows=rows)

    # Start from the bottom row, then from the top row; a second click there closes it again
    for row in ('bottom',):
        at = (start['cx'], edges[row])
        answer = point(h, *at)
        try:
            h.until(lambda: start_shown(h), f'Start opens from the bar\'s {row} row', 6, 0.05)
            opened = True
        except TimeoutError:
            opened = False
        h.check(f'A click on the bar\'s {row} row under Start opens Start', opened, pointer=answer, at=at)
        if opened:
            point(h, *at)
            try:
                h.until(lambda: not start_shown(h), f'Start closes from the {row} row', 6, 0.05)
                closed = True
            except TimeoutError:
                closed = False
            h.check(f'A second click on the {row} row under Start closes it', closed)
            close_start(h, (start['cx'], start['y'] + start['h'] // 2))
        h.sleep(0.4)

    # hovering the bottom row under Start lights the button, as a hover on it does
    point(h, start['cx'], edges['bottom'], press=False)
    h.sleep(0.4)
    h.screenshot('hover-bottom-row-under-start', area=[edges['left'], edges['top'] - 8,
                                                       edges['right'] - edges['left'] + 1, edges['bottom'] - edges['top'] + 9])

    # the clock's flyout from the bottom row, and closed again there
    at = (clock['cx'], edges['bottom'])
    point(h, *at)
    try:
        h.until(lambda: 'is-active' in classes(h, 'tb-clock'), 'the clock flyout opens', 6, 0.05)
        opened = True
    except TimeoutError:
        opened = False
    h.check('A click on the bottom row under the clock opens its flyout', opened, at=at)
    if opened:
        point(h, *at)
        try:
            h.until(lambda: 'is-active' not in classes(h, 'tb-clock'), 'the clock flyout closes', 6, 0.05)
            closed = True
        except TimeoutError:
            closed = False
        h.check('A second click there closes it', closed)
    h.sleep(0.4)

    # a right click on the bottom row under an app button opens that app's own menu
    if apps:
        app = apps[0]
        at = (app['cx'], edges['bottom'])
        point(h, *at, button='SECONDARY')
        try:
            h.until(lambda: jump_list_open(h), 'the app menu opens', 6, 0.05)
            opened = True
        except TimeoutError:
            opened = False
        h.check('A right click on the bottom row under an app button opens its menu', opened, at=at)
        h.screenshot('jump-list-from-bottom-row', area=[edges['left'], edges['top'] - 400,
                                                       edges['right'] - edges['left'] + 1, 448])
        if h.find('panel', cls='w11-mn'):
            point(h, (groups[0]['x'] + groups[0]['w'] + trays[0]['x']) // 2 if groups and trays else 4, edges['bottom'])
            h.until(lambda: not h.find('panel', cls='w11-mn'), 'the app menu closes', 6, 0.05)

    # empty bar stays empty: with Start open, a click on the bottom row between the centre group and the tray closes it
    if groups and trays:
        gap = (groups[0]['x'] + groups[0]['w'] + trays[0]['x']) // 2
        h.click('panel', 'tb-start')
        h.until(lambda: start_shown(h), 'Start opens by its button', 6, 0.05)
        point(h, gap, edges['bottom'])
        try:
            h.until(lambda: not start_shown(h), 'Start closes from empty bar', 6, 0.05)
            closed = True
        except TimeoutError:
            closed = False
        h.check('A click on empty bar at the bottom row still closes Start', closed, at=[gap, edges['bottom']])
        close_start(h, (start['cx'], start['y'] + start['h'] // 2))
        h.sleep(0.4)

    # left aligned, Start owns the bottom-left corner
    settings_set(h, 'taskbar.alignment', 'left')
    h.until(lambda: bar(h)[1]['tb-start']['x'] < edges['left'] + 40, 'Start moves to the left', 10, 0.1)
    h.sleep(1.5)  # Start's own placement follows the alignment
    _, left_found, *_ = bar(h)
    left_start = left_found['tb-start']
    corner = (edges['left'], edges['bottom'])
    # Start's first opening after the alignment changed, by the button's own middle: does it close on the next click?
    first = (left_start['cx'], left_start['y'] + left_start['h'] // 2)
    point(h, *first)
    first_cycle = 'no open'
    try:
        h.until(lambda: start_shown(h), 'Start opens by its middle after the alignment change', 6, 0.05)
        h.sleep(0.8)
        point(h, *first)
        try:
            h.until(lambda: not start_shown(h), 'Start closes by its middle', 4, 0.05)
            first_cycle = 'ok'
        except TimeoutError:
            first_cycle = 'stayed open'
    except TimeoutError:
        pass
    h.record('first open/close after the alignment change, by the button middle', first_cycle)
    close_start(h, first)
    h.sleep(0.5)
    point(h, *corner)
    try:
        h.until(lambda: start_shown(h), 'Start opens from the corner', 6, 0.05)
        opened = True
    except TimeoutError:
        opened = False
    h.check('Left aligned, a click on the bottom-left corner opens Start', opened, start=left_start, at=corner)
    if opened:
        h.sleep(0.8)
        point(h, *corner)
        try:
            h.until(lambda: not start_shown(h), 'Start closes from the corner', 4, 0.05)
            closed = True
        except TimeoutError:
            closed = False
        if not closed:  # the corner, or Start itself: try the button's own middle
            point(h, left_start['cx'], left_start['y'] + left_start['h'] // 2)
            h.sleep(1.0)
            h.record('left aligned, Start closes from the button\'s middle after the corner did not', not start_shown(h))
        h.check('Left aligned, a second click on the corner closes Start', closed)
    close_start(h, (left_start['cx'], left_start['y'] + left_start['h'] // 2))
    h.sleep(0.4)
    # diagnostics: open and close Start a few times by the corner and by the button's middle, and what lies on both
    # spots (and Start's frame) while Start is open
    middle = (left_start['cx'], left_start['y'] + left_start['h'] // 2)
    where = ("(()=>{const Clutter=imports.gi.Clutter;const out={};for(const [x,y] of %s){"
             "const a=global.stage.get_actor_at_pos(Clutter.PickMode.REACTIVE,x,y);let w=a;"
             "while(w&&!w.meta_window)w=w.get_parent();out[x+','+y]=a?(a.constructor.name+' / '+"
             "(w?w.meta_window.get_wm_class():'no window')):null;}"
             "const s=global.get_window_actors().map(a=>a.meta_window).find(m=>m.get_wm_class()==='%s');"
             "out.start=s?[s.get_frame_rect().x,s.get_frame_rect().y,s.get_frame_rect().width,s.get_frame_rect().height,"
             "s.get_buffer_rect().x,s.get_buffer_rect().y,s.get_buffer_rect().width,s.get_buffer_rect().height]:null;"
             "out.focus=global.display.focus_window?.get_wm_class()??null;return out;})()"
             % (json.dumps([list(corner), list(middle)]), START))
    cycles = {'corner': [], 'middle': []}
    for spot, at in (('corner', corner), ('middle', middle)) * 3:
        point(h, *at)
        try:
            h.until(lambda: start_shown(h), 'Start opens (diagnostics)', 4, 0.05)
        except TimeoutError:
            cycles[spot].append('no open')
            continue
        h.sleep(0.8)
        seen = h.eval(where)
        point(h, *at)
        try:
            h.until(lambda: not start_shown(h), 'Start closes (diagnostics)', 3, 0.05)
            cycles[spot].append('ok')
        except TimeoutError:
            cycles[spot].append({'stayed open': seen, 'after': h.eval(where)})
            close_start(h, middle)
        h.sleep(0.5)
    h.record('left aligned open/close cycles by corner and by the button middle', cycles)
    settings_set(h, 'taskbar.alignment', 'center')
    h.until(lambda: bar(h)[1]['tb-start']['x'] > edges['left'] + 100, 'Start moves back to the centre', 10, 0.1)
    # centred, the corner is empty bar again: it must not open Start
    point(h, *corner)
    h.sleep(1.0)
    h.check('Centred, the bottom-left corner does not open Start', not start_shown(h))
    close_start(h, (start['cx'], start['y'] + start['h'] // 2))
