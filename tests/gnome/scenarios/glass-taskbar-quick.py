"""Glass on the taskbar, the flyouts and the apps' windows, and glass that keeps the scene behind it in place during a
drag.

A. The taskbar: compositor blur with its top-edge refraction, the strip in the glass material.
B. Quick Settings, the notification centre with its calendar and the Win+X menu, in dark and light: one glass per
   visible card (GLASS_CARD), where GTK draws the card, with refraction; the frame carries w11-flyout-glass;
   closing removes the glass at once.
C. Transparency off and high contrast: no flyout glass, no glass class.
D. The focused Settings window (window blur on) has glass with refraction and wears w11-glass. Dragging it: in every
   frame that is painted while it moves, each layer of the scene behind its glass is exactly where its window is. A
   control run with the layers' constraints switched off (the old behaviour: placed from an idle after the frame)
   must show the offset this test catches.
"""

import json

BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"
PANEL = 'io.github.win11shell.Panel'
CONFIGURE_JS = (f"JSON.stringify({BRIDGE}.configure({{enabled: true, blur: true, windowBlur: true, "
                "shadows: true, radius: 16}))")
PANEL_BUFFER_JS = ("(()=>{const w=global.get_window_actors().map(a=>a.meta_window)"
                   f".find(w=>w.get_wm_class()==='{PANEL}');const r=w.get_buffer_rect();"
                   "return [r.x,r.y,r.width,r.height];})()")
# Every glass entry with a blur: the worst distance (px) between a layer and the window it copies, on the stage.
# The desktop is left out where its picture is held at the glass's edge (it is not under the glass there).
MEASURE = (f"const measure=()=>{{let worst=0,n=0;for(const e of {BRIDGE}._entries.values()){{if(!e.effect)continue;"
           "for(const [s,l] of e.layers){if(Math.abs(s.scale_x-1)>0.001||Math.abs(s.scale_y-1)>0.001)continue;"
           "const p=e.places.get(s);if(p&&p.span){const b=l.get_allocation_box();"
           "if(b.x1>-0.5||b.x1<-p.span[0]+0.5||b.y1>-0.5||b.y1<-p.span[1]+0.5)continue;}"
           "const [lx,ly]=l.get_transformed_position();const [sx,sy]=s.get_transformed_position();"
           "worst=Math.max(worst,Math.abs(lx-sx),Math.abs(ly-sy));n++;}}return {worst,n};};")
# Settings dragged by its title bar with a virtual pointer, 12 steps of 15 px, 40 ms apart: as with a real mouse,
# the motion reaches Mutter inside a frame, which moves the window and paints it in that frame. Measured in every
# frame painted meanwhile (after-paint: after that frame's layout and paint, before any idle). control: the
# constraints of the existing layers do nothing (the scene waits for sync() from an idle, as before).
DRAG_JS = ("(async()=>{const Clutter=(await import('gi://Clutter')).default;const GLib=(await import('gi://GLib')).default;"
           "const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{r();return GLib.SOURCE_REMOVE;}));"
           + MEASURE +
           "const seat=global.stage.get_context().get_backend().get_default_seat();"
           "globalThis.__w11GlassPointer??=seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);"
           "const p=globalThis.__w11GlassPointer;const us=()=>GLib.get_monotonic_time();"
           "const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==='io.github.win11shell.Settings');"
           "if(!w)return {error:'no Settings window'};Main.activateWindow(w,global.display.get_current_time_roundtrip());"
           "await wait(400);const saved=[];"
           f"if(%s)for(const e of {BRIDGE}._entries.values())for(const q of e.places.values()){{saved.push([q,q.source]);q.source=null;}}"
           "const r0=w.get_frame_rect();const x0=r0.x+Math.round(r0.width*0.6),y0=r0.y+14;let worst=0,frames=0,layers=0;"
           "p.notify_absolute_motion(us(),x0,y0);await wait(100);"
           "p.notify_button(us(),Clutter.BUTTON_PRIMARY,Clutter.ButtonState.PRESSED);await wait(100);"
           "const id=global.stage.connect('after-paint',()=>{const m=measure();worst=Math.max(worst,m.worst);"
           "layers=Math.max(layers,m.n);frames++;});"
           "for(let i=1;i<=12;i++){p.notify_absolute_motion(us(),x0+15*i,y0+(i%%2)*6);await wait(40);}"
           "global.stage.disconnect(id);"
           "p.notify_button(us(),Clutter.BUTTON_PRIMARY,Clutter.ButtonState.RELEASED);await wait(300);"
           "const r1=w.get_frame_rect();for(const [q,s] of saved)q.source=s;"
           "w.move_frame(true,r0.x,r0.y);await wait(400);"
           "return {worst:Math.round(worst*10)/10,frames,layers,disabled:saved.length,moved:r1.x-r0.x};})()")


def change(h, path, value):
    """Rewrite the private settings.json as the host does; the shell follows the file."""
    data = json.loads((h.hm.RUN / 'config/win11-gnome/settings.json').read_text() or '{}')
    group, key = path.split('.')
    section = dict(data.get(group) or {})
    section[key] = value
    h.hm.write_settings({group: section})
    h.record(f'settings {path}', value)
    h.sleep(0.8)


def status(h):
    return h.eval(f'{BRIDGE}.status()')


def entries(h, kind):
    return [e for e in status(h)['entries'] if e['kind'] == kind]


def wait_flyout(h, count, label, timeout=6.0):
    try:
        return h.until(lambda: (lambda es: es if len([e for e in es if e['effect']]) == count else None)(
            entries(h, 'flyout')), label, timeout, 0.1)
    except TimeoutError:
        return entries(h, 'flyout')


def cards(h):
    """The flyout cards on glass that GTK shows (flyouts/mod.rs GLASS_CARD; window coordinates, as the dev channel
    measures them)."""
    return [n['rect'] for n in h.find('panel', cls='w11-glass-card') if n.get('rect')]


# The flyouts with cards on glass: dev flyout name, a class that shows it is open, how many cards it shows (Quick
# Settings' media card only while something plays; the private session plays nothing).
FLYOUTS = {'quick': ('fo-qs', 1), 'notifications': ('fo-nc', 2), 'winx': ('w11-winx', 1)}


def quick(h, name, expected, flyout='quick'):
    marker, count = FLYOUTS[flyout]
    h.native({'native': 'flyout', 'name': flyout})
    h.until(lambda: bool(h.find('panel', cls=marker)), f'{flyout} opens in {name}', 8)
    h.sleep(0.6)
    shown = cards(h)
    h.check(f'B: {flyout} shows {count} glass card(s) in {name}', len(shown) == count, cards=shown)
    glass = wait_flyout(h, len(shown) if expected else 0, f'flyout glass in {name}')
    with_blur = [e for e in glass if e['effect']]
    h.check(f'B: one glass per card of {flyout} in {name}' if expected else f'C: no {flyout} glass in {name}',
            len(with_blur) == (len(shown) if expected else 0), entries=glass, cards=shown)
    framed = bool(h.find('panel', cls='w11-flyout-glass'))
    h.check(f'B: the frame of {flyout} wears w11-flyout-glass in {name}' if expected
            else f'C: no glass class on {flyout} in {name}',
            framed == expected)
    if expected and with_blur:
        bx, by, _, _ = h.eval(PANEL_BUFFER_JS)
        placed = sorted((e['rect']['x'] - bx, e['rect']['y'] - by, e['rect']['w'], e['rect']['h']) for e in with_blur)
        drawn = sorted(tuple(r) for r in shown)
        h.check(f'B: the glass lies under the cards of {flyout} in {name}', len(placed) == len(drawn) and all(
            all(abs(a - b) <= 2 for a, b in zip(p, d)) for p, d in zip(placed, drawn)), glass=placed, cards=drawn)
        h.check(f'B: the glass of {flyout} bends light at its edges in {name}', all(e['refraction'] for e in with_blur),
                entries=with_blur)
        shot = cards(h)
        if shot:
            x = max(0, int(bx + min(r[0] for r in shot)) - 24)
            y = max(0, int(by + min(r[1] for r in shot)) - 24)
            right = min(h.hm.WIDTH, int(bx + max(r[0] + r[2] for r in shot)) + 24)
            bottom = min(h.hm.HEIGHT, int(by + max(r[1] + r[3] for r in shot)) + 72)
            h.screenshot(f'{flyout}-glass-{name}', area=(x, y, right - x, bottom - y), settle=0.2)
    h.native({'native': 'flyout', 'name': flyout})
    h.until(lambda: not h.find('panel', cls=marker), f'{flyout} closes in {name}', 8)
    gone = h.until(lambda: not entries(h, 'flyout') or None, f'flyout glass released in {name}', 3, 0.05)
    h.check(f'B: closing {flyout} removes its glass in {name}', bool(gone))


def run(h):
    change(h, 'theme.mode', 'dark')
    change(h, 'theme.transparency', True)
    change(h, 'accessibility.highContrast', False)

    # A. The taskbar.
    try:
        bar = h.until(lambda: (lambda es: es if es and es[0]['effect'] else None)(entries(h, 'taskbar')),
                      'taskbar blur', 8, 0.1)
    except TimeoutError:
        bar = entries(h, 'taskbar')
    h.check('A: the taskbar has its blur', len(bar) == 1 and bar[0]['effect'], entries=bar)
    h.check('A: the taskbar\'s glass bends light along its top edge', len(bar) == 1 and bar[0]['refraction'], entries=bar)
    h.check('A: the strip wears the glass class', bool(h.find('panel', cls='w11-glass')))
    h.screenshot('taskbar-glass-dark', area=(0, h.hm.HEIGHT - 96, h.hm.WIDTH, 96))

    # B. Quick Settings on glass, dark and light; C. without glass.
    quick(h, 'dark', True)
    quick(h, 'dark', True, 'notifications')
    quick(h, 'dark', True, 'winx')
    change(h, 'theme.mode', 'light')
    h.sleep(0.5)
    h.screenshot('taskbar-glass-light', area=(0, h.hm.HEIGHT - 96, h.hm.WIDTH, 96))
    quick(h, 'light', True)
    quick(h, 'light', True, 'notifications')
    change(h, 'theme.mode', 'dark')
    change(h, 'theme.transparency', False)
    h.sleep(0.5)
    quick(h, 'opaque', False)
    quick(h, 'opaque', False, 'notifications')
    change(h, 'theme.transparency', True)
    change(h, 'accessibility.highContrast', True)
    h.sleep(0.5)
    quick(h, 'high-contrast', False)
    change(h, 'accessibility.highContrast', False)
    h.sleep(0.5)

    # D. A drag of a window with glass.
    h.open('settings')
    h.record('D.configure', h.eval(CONFIGURE_JS))
    try:
        h.until(lambda: any(e['effect'] for e in entries(h, 'window')) or None, 'Settings blur', 8, 0.1)
    except TimeoutError:
        pass
    window = [e for e in entries(h, 'window') if e['effect']]
    h.require('D: the focused Settings window has its glass', bool(window), entries=entries(h, 'window'))
    h.check('D: the Settings window\'s glass bends light at its edges', all(e['refraction'] for e in window),
            entries=window)
    # kit/backdrop.rs: the window wears w11-glass while the extension blurs it, which frame.css turns into glass.
    h.check('D: the Settings window wears w11-glass', bool(h.find('settings', cls='w11-glass')))
    h.screenshot('settings-glass', surface='settings', settle=0.4)
    control = h.eval(DRAG_JS % 'true')
    h.record('D.control', control)
    fixed = h.eval(DRAG_JS % 'false')
    h.record('D.fixed', fixed)
    ok = isinstance(fixed, dict) and 'error' not in fixed
    h.check('D: the title bar drag moved the window', ok and fixed.get('moved', 0) >= 100, fixed=fixed)
    h.check('D: frames were painted and measured during the drag', ok and fixed['frames'] >= 5 and fixed['layers'] >= 1,
            fixed=fixed)
    h.check('D: the control run (constraints off) shows the scene a frame behind',
            isinstance(control, dict) and control.get('worst', 0) >= 8 and control.get('disabled', 0) >= 1,
            control=control)
    h.check('D: in every painted frame the scene is where its windows are', ok and fixed['worst'] <= 1.5, fixed=fixed)

    failed = [check['check'] for check in h.results['checks'] if not check['ok']]
    h.require('Every glass check passed', not failed, failed=failed)
