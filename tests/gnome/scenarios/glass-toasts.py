"""Toast notifications on glass (Blok 3a):

1. Trigger a notification (MessageTray.Source + addNotification), verify fb._entries has key 'flyout:toasts:0'
   with kind 'flyout', blur effect and refraction, matching the toast card's rect in the dev-tree, and .fo-toasts
   carries w11-flyout-glass.
2. Measure the slide-in frame by frame: track fb._entries.get('flyout:toasts:0') across after-paint frames while
   the toast enters and rests.
3. Open Quick Settings alongside a toast: both flyout:quick:0 and flyout:toasts:0 have glass with blur and
   refraction at once.
4. Dark and light themes: screenshots for visual translucency inspection; transparency off and high contrast remove
   toast glass.
"""

import json

BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"
PANEL = 'io.github.win11shell.Panel'
PANEL_BUFFER_JS = ("(()=>{const w=global.get_window_actors().map(a=>a.meta_window)"
                   f".find(w=>w.get_wm_class()==='{PANEL}');const r=w.get_buffer_rect();"
                   "return [r.x,r.y,r.width,r.height];})()")

NOTIFY_JS = r"""(async () => {
  const MT = await import('resource:///org/gnome/shell/ui/messageTray.js');
  const Shell = (await import('gi://Shell')).default;
  const app = Shell.AppSystem.get_default().lookup_app('org.gnome.Nautilus.desktop');
  const source = app
    ? new MT.Source({title: app.get_name(), policy: MT.NotificationPolicy.newForApp(app)})
    : new MT.Source({title: 'WinPoint Toast Test'});
  Main.messageTray.add(source);
  const n = new MT.Notification({source, title: TITLE, body: BODY});
  source.addNotification(n);
  return {ok: true};
})()"""

SLIDE_JS = f"""(async () => {{
  const GLib = (await import('gi://GLib')).default;
  const MT = await import('resource:///org/gnome/shell/ui/messageTray.js');
  const Shell = (await import('gi://Shell')).default;
  const wait = ms => new Promise(r => GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {{ r(); return GLib.SOURCE_REMOVE; }}));
  const fb = {BRIDGE};
  const now = () => GLib.get_monotonic_time() / 1000;
  const t0 = now();
  const frames = [];
  const id = global.stage.connect('after-paint', () => {{
    const e = fb._entries.get('flyout:toasts:0');
    const r = e ? e.rect : null;
    frames.push({{
      t: Math.round((now() - t0) * 10) / 10,
      hasKey: Boolean(e),
      effect: Boolean(e && e.effect),
      refraction: Boolean(e && e.refraction),
      rect: r ? [Math.round(r.x), Math.round(r.y), Math.round(r.w), Math.round(r.h)] : null,
    }});
  }});
  const app = Shell.AppSystem.get_default().lookup_app('org.gnome.Nautilus.desktop');
  const source = app
    ? new MT.Source({{title: app.get_name(), policy: MT.NotificationPolicy.newForApp(app)}})
    : new MT.Source({{title: 'WinPoint Toast Test'}});
  Main.messageTray.add(source);
  const n = new MT.Notification({{source, title: TITLE, body: BODY}});
  source.addNotification(n);
  await wait(700);
  global.stage.disconnect(id);
  return frames;
}})()"""

ENTRIES_JS = f"""(()=>[...{BRIDGE}._entries.entries()].map(([key, e])=>({{
  key, kind: e.kind, effect: Boolean(e.effect), refraction: Boolean(e.refraction),
  rect: e.rect ? {{x: e.rect.x, y: e.rect.y, w: e.rect.w, h: e.rect.h}} : null
}})))()"""


def change(h, path, value):
    data = json.loads((h.hm.RUN / 'config/win11-gnome/settings.json').read_text() or '{}')
    group, key = path.split('.')
    section = dict(data.get(group) or {})
    section[key] = value
    h.hm.write_settings({group: section})
    h.record(f'settings {path}', value)
    h.sleep(0.8)


def toast_entries(h):
    return [e for e in h.eval(ENTRIES_JS) if e['key'].startswith('flyout:toasts:')]


def toast_cards(h):
    return [n['rect'] for n in h.find('panel', cls='fo-toast') if n.get('rect')]


def dismiss_all_toasts(h):
    for n in h.find('panel', cls='fo-toast-close'):
        name = n.get('name')
        if name:
            h.native({'native': 'click', 'name': name})
    # Fallback: click any close button inside .fo-toasts via dev-tree or wait out auto-hide
    h.sleep(0.5)


def wait_no_toasts(h, timeout=10):
    try:
        h.until(lambda: not toast_cards(h) and not toast_entries(h), 'toasts cleared', timeout, 0.2)
    except TimeoutError:
        pass


def send_toast(h, title, body='Toast glass verification'):
    js = NOTIFY_JS.replace('TITLE', json.dumps(title)).replace('BODY', json.dumps(body))
    return h.eval(js)


def check_toast_glass(h, label, expected):
    h.until(lambda: toast_cards(h) or None, f'toast card appears ({label})', 8, 0.1)
    h.sleep(0.6)
    cards = toast_cards(h)
    entries = h.eval(ENTRIES_JS)
    toasts = [e for e in entries if isinstance(e.get('key'), str) and e['key'].startswith('flyout:toasts:')]
    has_key0 = any(e['key'] == 'flyout:toasts:0' for e in toasts)
    stack_nodes = h.find('panel', cls='fo-toasts')
    has_glass_cls = any('w11-flyout-glass' in (n.get('classes') or []) for n in stack_nodes)
    card_glass_cls = all('w11-glass-card' in (n.get('classes') or []) for n in h.find('panel', cls='fo-toast'))
    h.check(f'{label}: toast stack w11-flyout-glass == {expected}', has_glass_cls == expected,
            classes=[n.get('classes') for n in stack_nodes])
    h.check(f'{label}: toast card carries w11-glass-card', bool(cards) and card_glass_cls)
    if expected:
        h.check(f'{label}: fb._entries has flyout:toasts:0 with kind=flyout, blur and refraction',
                has_key0 and all(e['kind'] == 'flyout' and e['effect'] and e['refraction'] for e in toasts),
                toasts=toasts)
        if toasts and cards:
            bx, by, _, _ = h.eval(PANEL_BUFFER_JS)
            placed = sorted((e['rect']['x'] - bx, e['rect']['y'] - by, e['rect']['w'], e['rect']['h']) for e in toasts)
            drawn = sorted(tuple(r) for r in cards)
            h.check(f'{label}: toast glass rect matches dev-tree card rect',
                    len(placed) == len(drawn) and all(
                        all(abs(a - b) <= 2 for a, b in zip(p, d)) for p, d in zip(placed, drawn)),
                    glass=placed, cards=drawn)
            x = max(0, int(bx + min(r[0] for r in cards)) - 24)
            y = max(0, int(by + min(r[1] for r in cards)) - 24)
            right = min(h.hm.WIDTH, int(bx + max(r[0] + r[2] for r in cards)) + 24)
            bottom = min(h.hm.HEIGHT, int(by + max(r[1] + r[3] for r in cards)) + 24)
            h.screenshot(f'toast-glass-{label}', area=(x, y, right - x, bottom - y), settle=0.2)
    else:
        h.check(f'{label}: no toast blur entries when glass is off',
                not any(e['effect'] for e in toasts), toasts=toasts)


def run(h):
    change(h, 'theme.mode', 'dark')
    change(h, 'theme.transparency', True)
    change(h, 'accessibility.highContrast', False)

    # 1. Measure slide-in frame-by-frame in dark mode.
    slide_js = SLIDE_JS.replace('TITLE', json.dumps('Slide-in Toast')).replace('BODY', json.dumps('Frame-by-frame'))
    frames = h.eval(slide_js)
    h.record('slide-frames', frames)
    glass_frames = [f for f in frames if f['hasKey'] and f['effect']]
    xs = [f['rect'][0] for f in glass_frames if f['rect']]
    h.check('slide: flyout:toasts:0 appears during slide-in with blur and refraction',
            len(glass_frames) >= 3 and all(f['refraction'] for f in glass_frames),
            total=len(frames), glassCount=len(glass_frames))
    h.check('slide: toast glass x moves inward across frames as it slides in',
            len(xs) >= 3 and max(xs) - min(xs) >= 40, xs=xs[:20])
    wait_no_toasts(h, timeout=10)

    # 2. Dark theme static check + rect alignment + screenshot.
    send_toast(h, 'Dark Glass Toast', 'Checking blur, refraction and translucency')
    check_toast_glass(h, 'dark', True)

    # 3. Simultaneous Quick Settings flyout + toast.
    h.native({'native': 'flyout', 'name': 'quick'})
    h.until(lambda: bool(h.find('panel', cls='fo-qs')), 'quick opens beside toast', 8)
    h.sleep(0.5)
    entries = h.eval(ENTRIES_JS)
    quick_e = [e for e in entries if isinstance(e.get('key'), str) and e['key'].startswith('flyout:quick:') and e['effect']]
    toast_e = [e for e in entries if isinstance(e.get('key'), str) and e['key'].startswith('flyout:toasts:') and e['effect']]
    h.check('coexist: both quick and toast have active glass simultaneously',
            len(quick_e) >= 1 and len(toast_e) >= 1, entries=entries)
    h.screenshot('toast-and-quick-dark', area=(h.hm.WIDTH - 440, 100, 440, h.hm.HEIGHT - 100), settle=0.2)
    h.native({'native': 'flyout', 'name': 'quick'})
    h.until(lambda: not h.find('panel', cls='fo-qs'), 'quick closes', 8)
    wait_no_toasts(h, timeout=10)

    # 4. Light theme toast.
    change(h, 'theme.mode', 'light')
    send_toast(h, 'Light Glass Toast', 'Light mode acrylic translucency')
    check_toast_glass(h, 'light', True)
    wait_no_toasts(h, timeout=10)

    # 5. Transparency off & high contrast.
    change(h, 'theme.mode', 'dark')
    change(h, 'theme.transparency', False)
    send_toast(h, 'Opaque Toast', 'Transparency disabled')
    check_toast_glass(h, 'opaque', False)
    wait_no_toasts(h, timeout=10)

    change(h, 'theme.transparency', True)
    change(h, 'accessibility.highContrast', True)
    send_toast(h, 'High Contrast Toast', 'HC active')
    check_toast_glass(h, 'high-contrast', False)
    change(h, 'accessibility.highContrast', False)
    wait_no_toasts(h, timeout=10)

    failed = [c['check'] for c in h.results['checks'] if not c['ok']]
    h.require('All toast glass checks passed', not failed, failed=failed)

