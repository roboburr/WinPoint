"""Quick Settings' glass while the flyout slides open (1.0.2, Robin: the blur faded in with the card; the blur must stay
as it is, only the card fades).

The card fades and rises 24 px (quick.css q-slide-in, 250 ms, cubic-bezier(0, 0, 0, 1)); its glass rises with it in
the extension. Recorded in every frame the compositor paints during the opening:
1. the glass is fully opaque in every frame it exists (no fade of the blurred layer: the sharp desktop never shows
   through it),
2. it rises from the shell's own start time (riseAt, the frame that drew the card first), on the CSS curve: its
   offset in each frame is 24 * (1 - y(t)) with y = 3t^(2/3) - 2t,
3. it comes to rest at 0.
A screenshot from the middle of the slide and one at rest, in dark theme, for a visual check.
"""
import json

BRIDGE = "Main.extensionManager.lookup('winp-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"
SHOT_AT_MS = 70

RECORD_JS = """(async () => {
  const GLib = (await import('gi://GLib')).default;
  const Gio = (await import('gi://Gio')).default;
  const Shell = (await import('gi://Shell')).default;
  const fb = __BRIDGE__;
  const state = globalThis.__qsRise = {frames: [], shot: null, riseAt: null, error: null};
  // The time of the frame: taken before it paints, just after the timelines (the glass's own) moved things.
  let before = GLib.get_monotonic_time();
  const pre = global.stage.connect('before-paint', () => { before = GLib.get_monotonic_time(); });
  const id = global.stage.connect('after-paint', () => {
    try {
      const now = before;
      for (const layers of fb._flyouts.values()) {
        const g = layers.get('quick');
        if (g && g.riseAt && !state.riseAt) state.riseAt = g.riseAt;
      }
      const e = fb._entries.get('flyout:quick:0');
      state.frames.push({
        us: now, has: Boolean(e), effect: Boolean(e && e.effect),
        opacity: e ? e.outer.opacity : null, ty: e ? Math.round(e.outer.translation_y * 100) / 100 : null,
        rect: e && e.rect ? [e.rect.x, e.rect.y, e.rect.w, e.rect.h] : null,
      });
      if (e && e.rect && state.riseAt && !state.shot && now - state.riseAt >= __SHOT_US__) {
        const r = e.rect, path = __PATH__;
        // Around the card, inside the screen (Screenshot refuses an area past its edge).
        const x = Math.max(0, r.x - 24), y = Math.max(0, r.y - 48);
        const w = Math.min(global.stage.width, r.x + r.w + 24) - x, hgt = Math.min(global.stage.height, r.y + r.h + 24) - y;
        state.shot = {us: now, area: [x, y, w, hgt], ty: e.outer.translation_y};
        const stream = Gio.File.new_for_path(path).replace(null, false, Gio.FileCreateFlags.NONE, null);
        new Shell.Screenshot().screenshot_area(x, y, w, hgt, stream)
          .then(() => { stream.close(null); state.shot.done = true; })
          .catch(err => { state.shot.error = String(err); });
      }
    } catch (err) { state.error = String(err); }
  });
  GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1500, () => { global.stage.disconnect(id); global.stage.disconnect(pre); return GLib.SOURCE_REMOVE; });
  return true;
})()"""


def curve(t):
    return 0.0 if t <= 0 else 1.0 if t >= 1 else 3 * (t * t) ** (1 / 3) - 2 * t


def run(h):
    for path, value in (('theme.mode', 'dark'), ('theme.transparency', True), ('accessibility.highContrast', False)):
        group, key = path.split('.')
        data = json.loads((h.hm.RUN / 'config/winp-gnome/settings.json').read_text() or '{}')
        h.hm.write_settings({group: {**(data.get(group) or {}), key: value}})
        h.sleep(0.8)
    shot = h.hm.RUN / 'shots' / 'quick-glass-mid-slide.png'
    shot.parent.mkdir(parents=True, exist_ok=True)
    for attempt in (1, 2):
        h.eval(RECORD_JS.replace('__BRIDGE__', BRIDGE).replace('__SHOT_US__', str(SHOT_AT_MS * 1000))
               .replace('__PATH__', json.dumps(str(shot))))
        h.native({'native': 'flyout', 'name': 'quick'})
        h.sleep(1.8)
        state = h.eval('globalThis.__qsRise')
        if state and state.get('riseAt'):
            break
        h.native({'native': 'flyout', 'name': 'quick'})  # closed again: one more try
        h.sleep(1.0)
    h.record('rise-state', state)
    h.require('the recorder ran without errors', state and not state.get('error'), error=state and state.get('error'))
    rise_at = state.get('riseAt')
    h.require('the shell sent riseAt (the frame its slide began)', bool(rise_at))
    glass = [f for f in state['frames'] if f['has'] and f['effect']]
    h.require('the quick glass exists in the recorded frames', bool(glass), frames=len(state['frames']))
    first = glass[0]
    h.record('first-glass-frame', {'msAfterRiseAt': round((first['us'] - rise_at) / 1000, 1), 'ty': first['ty']})
    moving = [f for f in glass if f['ty'] and f['ty'] > 0.01]
    h.check('the glass rises over several frames', len(moving) >= 3, moving=len(moving))
    h.check('the glass is fully opaque in every frame (the blur does not fade in)',
            all(f['opacity'] == 255 for f in glass), opacities=sorted({f['opacity'] for f in glass}))
    off = [(round((f['us'] - rise_at) / 1000, 1), f['ty'], round(24 * (1 - curve((f['us'] - rise_at) / 250000)), 2))
           for f in glass]
    worst = max(abs(ty - want) for _, ty, want in off if ty is not None)
    h.record('glass-offset-per-frame', off[:24])
    h.check('each frame the glass sits on the CSS curve counted from riseAt (within 1.5 px)', worst <= 1.5,
            worst=round(worst, 2))
    h.check('the glass comes to rest at 0', glass[-1]['ty'] == 0, last=glass[-1])
    mid = state.get('shot') or {}
    h.check('a screenshot was taken in the middle of the slide', bool(mid.get('done')) and shot.is_file(), shot=mid)
    if mid.get('done'):
        h.results['shots'].append(shot.name)
        h.s.shots.append({'file': shot.name, 'group': 'scenario', 'bytes': shot.stat().st_size, 'area': mid['area']})
        area = [int(v) for v in mid['area']]
        h.screenshot('quick-glass-at-rest', area=tuple(area), settle=0.2)
    h.native({'native': 'flyout', 'name': 'quick'})

    failed = [c['check'] for c in h.results['checks'] if not c['ok']]
    h.require('All quick glass rise checks passed', not failed, failed=failed)
