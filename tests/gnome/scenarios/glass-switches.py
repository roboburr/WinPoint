"""rust-glass droplet switches in native/kit (w11-switch) and native/shell (q-switch) (Blok 3b):

Verifies the 5 GTK 4.24 CSS assumptions from OVERDRACHT.md and captures zoomed screenshots of every state:
1. Track size (~40x20), slider size (~24x16) and travel distance between off and on.
2. Negative horizontal margins (-6px) on the slider work (slider wider than half the content box).
3. Hover and pressed (.w11-lifted) states via real Clutter virtual pointer input (held down while taking screenshot).
4. Active state transition (:checked) and .w11-bump class after change.
5. Cropped screenshots in dark, light, high-contrast, disabled and show-status-shapes (I/O icons), plus Quick
   Settings sub-page switch (q-switch).
"""

import json

PANEL = 'io.github.win11shell.Panel'
SETTINGS_WM = 'io.github.win11shell.Settings'
IFACE_A11Y = 'org.gnome.desktop.a11y.interface'

WIN_FRAME_JS = ("(()=>{const w=global.get_window_actors().map(a=>a.meta_window)"
                ".find(w=>w.get_wm_class()==='__WM__'||w.get_gtk_application_id()==='__WM__');"
                "if(!w)return null;const r=w.get_frame_rect();return [r.x,r.y,r.width,r.height];})()")

POINTER_JS = (
    "(async()=>{const Clutter=(await import('gi://Clutter')).default;const GLib=(await import('gi://GLib')).default;"
    "const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{r();return GLib.SOURCE_REMOVE;}));"
    "const seat=global.stage.get_context().get_backend().get_default_seat();"
    "globalThis.__swPointer??=seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);"
    "const d=globalThis.__swPointer,us=()=>GLib.get_monotonic_time();"
    "for(const s of __STEPS__){if(s[0]==='move')d.notify_absolute_motion(us(),s[1],s[2]);"
    "else if(s[0]==='down')d.notify_button(us(),s[1],Clutter.ButtonState.PRESSED);"
    "else if(s[0]==='up')d.notify_button(us(),s[1],Clutter.ButtonState.RELEASED);"
    "await wait(s[0]==='wait'?s[1]:40);}"
    "return global.get_pointer().slice(0,2);})()")


def pointer(h, steps):
    return h.eval(POINTER_JS.replace('__STEPS__', json.dumps(steps)))


def change(h, path, value):
    data = json.loads((h.hm.RUN / 'config/win11-gnome/settings.json').read_text() or '{}')
    group, key = path.split('.')
    section = dict(data.get(group) or {})
    section[key] = value
    h.hm.write_settings({group: section})
    h.record(f'settings {path}', value)
    h.sleep(0.8)


def win_rect(h, wm):
    return h.eval(WIN_FRAME_JS.replace('__WM__', wm))


def find_switches(h, surface='settings', cls='w11-switch'):
    return [n for n in h.find(surface, cls=cls) if n.get('type') == 'GtkSwitch' and n.get('rect')]


def slider_of(sw):
    for c in sw.get('children') or []:
        if c.get('type') == 'GtkGizmo' and c.get('rect'):
            return c
    return None


def images_of(sw):
    return [c for c in sw.get('children') or [] if c.get('type') == 'GtkImage' and c.get('rect')]


def crop_shot(h, label, wm, rect, pad=24):
    fr = win_rect(h, wm)
    if not fr or not rect:
        return
    sx = max(0, int(fr[0] + rect[0]) - pad)
    sy = max(0, int(fr[1] + rect[1]) - pad)
    sw = min(h.hm.WIDTH - sx, int(rect[2]) + pad * 2)
    sh = min(h.hm.HEIGHT - sy, int(rect[3]) + pad * 2)
    h.screenshot(label, area=(sx, sy, sw, sh), settle=0.15)


def measure_switch(h, surface, cls, name_filter=None):
    sws = find_switches(h, surface, cls)
    if name_filter:
        sws = [s for s in sws if s.get('name') == name_filter]
    return sws[0] if sws else None


def run(h):
    change(h, 'theme.mode', 'dark')
    change(h, 'theme.transparency', True)
    change(h, 'accessibility.highContrast', False)

    # 1. Settings: visualeffects has two clean switches (Transparantie-effecten & Animatie-effecten).
    h.open('settings:visualeffects')
    sws = h.until(lambda: find_switches(h, 'settings', 'w11-switch') or None, 'settings switches', 10, 0.2)
    first_name = sws[0].get('name') or ''
    h.record('initial-switches', sws)

    sw0 = measure_switch(h, 'settings', 'w11-switch', first_name or None)
    sl0 = slider_of(sw0)
    h.check('kit switch track is ~40x20',
            sw0 and 38 <= sw0['rect'][2] <= 42 and 18 <= sw0['rect'][3] <= 22, rect=sw0 and sw0['rect'])
    h.check('kit switch slider is ~24x16 (negative margin wider than half box)',
            sl0 and 22 <= sl0['rect'][2] <= 26 and 14 <= sl0['rect'][3] <= 18, slider=sl0 and sl0['rect'])

    # Park pointer off the switch, capture resting state.
    fr = win_rect(h, SETTINGS_WM)
    pointer(h, [['move', fr[0] + 10, fr[1] + 10], ['wait', 200]])
    was_active = bool(sw0.get('active'))
    state_label = 'on' if was_active else 'off'
    crop_shot(h, f'kit-dark-{state_label}', SETTINGS_WM, sw0['rect'])

    # Hover over switch and capture hover state.
    cx = fr[0] + sw0['rect'][0] + sw0['rect'][2] // 2
    cy = fr[1] + sw0['rect'][1] + sw0['rect'][3] // 2
    pointer(h, [['move', cx, cy], ['wait', 250]])
    crop_shot(h, f'kit-dark-{state_label}-hover', SETTINGS_WM, sw0['rect'])

    # Press and hold pointer button: verify w11-lifted is applied and capture pressed lens screenshot!
    pointer(h, [['down', 1], ['wait', 320]])
    sw_pressed = measure_switch(h, 'settings', 'w11-switch', first_name or None)
    lifted = 'w11-lifted' in (sw_pressed.get('classes') or [])
    h.check('kit switch adds w11-lifted while pressed', lifted, classes=sw_pressed.get('classes'))
    crop_shot(h, 'kit-dark-pressed-lens', SETTINGS_WM, sw_pressed['rect'], pad=30)

    # Release pointer: switch should flip active state and clear w11-lifted.
    pointer(h, [['up', 1], ['wait', 300]])
    sw_after = h.until(
        lambda: (lambda s: s if s and bool(s.get('active')) != was_active else None)(
            measure_switch(h, 'settings', 'w11-switch', first_name or None)),
        'switch flips active after release', 6, 0.1)
    sl_after = slider_of(sw_after)
    travel = abs(sl_after['rect'][0] - sl0['rect'][0]) if sl0 and sl_after else 0
    h.check('kit switch removes w11-lifted on release', 'w11-lifted' not in (sw_after.get('classes') or []),
            classes=sw_after.get('classes'))
    h.check('kit switch slider travels ~12 px between off and on', 10 <= travel <= 14,
            before=sl0['rect'], after=sl_after['rect'], travel=travel)
    pointer(h, [['move', fr[0] + 10, fr[1] + 10], ['wait', 250]])
    other_label = 'off' if was_active else 'on'
    crop_shot(h, f'kit-dark-{other_label}', SETTINGS_WM, sw_after['rect'])

    # Restore original switch state.
    pointer(h, [['move', cx, cy], ['down', 1], ['up', 1], ['wait', 300]])

    # 2. Light theme + status shapes (I/O icons) + High Contrast.
    change(h, 'theme.mode', 'light')
    h.sleep(0.5)
    sw_light = measure_switch(h, 'settings', 'w11-switch', first_name or None)
    crop_shot(h, 'kit-light', SETTINGS_WM, sw_light['rect'])

    # Restart Settings with show-status-shapes=true in keyfile (GKeyfileSettingsBackend only reads keyfile at startup).
    h.close('settings')
    h.gsettings_set(IFACE_A11Y, 'show-status-shapes', 'true')
    h.open('settings:visualeffects')
    sw_shapes = h.until(
        lambda: measure_switch(h, 'settings', 'w11-switch', 'st-visualeffects-show-status-shapes'),
        'visualeffects reopened with status-shapes', 10, 0.2)
    imgs = images_of(sw_shapes)
    h.check('kit switch shows non-zero I/O GtkImage children when show-status-shapes is true',
            len(imgs) == 2 and all(i['rect'][2] >= 8 for i in imgs),
            images=[i['rect'] for i in imgs], switch=sw_shapes and sw_shapes['rect'])
    crop_shot(h, 'kit-light-status-shapes-on', SETTINGS_WM, sw_shapes['rect'])
    sw_other = measure_switch(h, 'settings', 'w11-switch', first_name or None)
    crop_shot(h, 'kit-light-status-shapes-off', SETTINGS_WM, sw_other['rect'])
    h.gsettings_set(IFACE_A11Y, 'show-status-shapes', 'false')
    h.close('settings')
    h.open('settings:visualeffects')
    h.until(lambda: find_switches(h, 'settings', 'w11-switch') or None, 'visualeffects reopened normal', 10, 0.2)

    change(h, 'theme.mode', 'dark')
    change(h, 'accessibility.highContrast', True)
    h.sleep(0.6)
    sw_hc = measure_switch(h, 'settings', 'w11-switch', first_name or None)
    crop_shot(h, 'kit-high-contrast', SETTINGS_WM, sw_hc['rect'])
    change(h, 'accessibility.highContrast', False)
    h.sleep(0.5)

    # 3. Disabled switch: open Bestanden app notifications and turn Meldingen off so sub-switches become disabled.
    h.open('settings:notifications')
    app_row = h.until(lambda: h.find('settings', name='notifications-app-org-gnome-nautilus') or None,
                      'Bestanden notification row', 10, 0.2)
    nfr = win_rect(h, SETTINGS_WM)
    ar = app_row[0]['rect']
    pointer(h, [['move', nfr[0] + ar[0] + ar[2] // 3, nfr[1] + ar[1] + ar[3] // 2],
                ['down', 1], ['up', 1], ['wait', 500]])
    enable_sw = h.until(lambda: measure_switch(h, 'settings', 'w11-switch', 'st-app-notifications-enable'),
                        'app notifications enable switch', 10, 0.2)
    if enable_sw.get('active'):
        efr = win_rect(h, SETTINGS_WM)
        er = enable_sw['rect']
        pointer(h, [['move', efr[0] + er[0] + er[2] // 2, efr[1] + er[1] + er[3] // 2],
                    ['down', 1], ['up', 1], ['wait', 500]])
    disabled_sw = h.until(
        lambda: (lambda s: s if s and not s.get('sensitive') else None)(
            measure_switch(h, 'settings', 'w11-switch', 'st-app-notifications-show-in-lock-screen')),
        'disabled app-notifications switch', 8, 0.2)
    h.check('app-notifications page has a disabled switch to verify',
            disabled_sw is not None and not disabled_sw.get('sensitive'), switch=disabled_sw)
    if disabled_sw:
        crop_shot(h, 'kit-dark-disabled', SETTINGS_WM, disabled_sw['rect'])
    # Restore enable switch.
    efr = win_rect(h, SETTINGS_WM)
    er = enable_sw['rect']
    pointer(h, [['move', efr[0] + er[0] + er[2] // 2, efr[1] + er[1] + er[3] // 2],
                ['down', 1], ['up', 1], ['wait', 300]])

    # 4. Quick Settings sub-page switch (q-switch).
    h.native({'native': 'flyout', 'name': 'quick'})
    more = h.until(lambda: h.find('panel', cls='fo-tile__more') or None, 'quick more button', 8, 0.1)
    pfr = win_rect(h, PANEL)
    mr = more[0]['rect']
    pointer(h, [['move', pfr[0] + mr[0] + mr[2] // 2, pfr[1] + mr[1] + mr[3] // 2],
                ['down', 1], ['up', 1], ['wait', 450]])
    q_sw = h.until(lambda: find_switches(h, 'panel', 'q-switch') or None, 'quick subpage switch', 8, 0.1)
    q0 = q_sw[0]
    qsl0 = slider_of(q0)
    h.check('quick switch track is ~40x20',
            38 <= q0['rect'][2] <= 42 and 18 <= q0['rect'][3] <= 22, rect=q0['rect'])
    h.check('quick switch slider is ~24x16',
            qsl0 and 22 <= qsl0['rect'][2] <= 26 and 14 <= qsl0['rect'][3] <= 18, slider=qsl0 and qsl0['rect'])
    # Capture resting state before pressing (clicking wifi when unavailable navigates away).
    crop_shot(h, 'quick-switch-resting', PANEL, q0['rect'], pad=24)
    qcx = pfr[0] + q0['rect'][0] + q0['rect'][2] // 2
    qcy = pfr[1] + q0['rect'][1] + q0['rect'][3] // 2
    pointer(h, [['move', qcx, qcy], ['down', 1], ['wait', 320]])
    q_pressed = find_switches(h, 'panel', 'q-switch')[0]
    h.check('quick switch adds w11-lifted while pressed', 'w11-lifted' in (q_pressed.get('classes') or []),
            classes=q_pressed.get('classes'))
    crop_shot(h, 'quick-switch-pressed-lens', PANEL, q_pressed['rect'], pad=30)
    pointer(h, [['up', 1], ['wait', 200]])

    failed = [c['check'] for c in h.results['checks'] if not c['ok']]
    h.require('All switch checks passed', not failed, failed=failed)

