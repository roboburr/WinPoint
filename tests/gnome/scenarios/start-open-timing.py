"""How Start opens, frame by frame, as GNOME Shell paints it: when the window first shows, how often GTK delivers a new
picture while it rises, how long the compositor's frames take, and where the glass is meanwhile.

Robin, 17-12: "waarom start hapert bij het openen van startmenu". It did because the panel (GTK's clock) and its
glass (the compositor's) rose apart: the first frame showed Start without glass, and the glass trailed 15-35 px
behind the panel. Now the compositor moves the window and the glass together (frostedBridge.js _riseStart):
every frame that shows Start has its glass, exactly as far down as the window.
"""

import json

PANEL_BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge"
OPEN_JS = ("(async()=>{const GLib=(await import('gi://GLib')).default;"
           "const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{r();return GLib.SOURCE_REMOVE;}));"
           f"const pb={PANEL_BRIDGE};const fb=pb._frostedBridge;"
           "const now=()=>GLib.get_monotonic_time()/1000;const START='io.github.win11shell.Start';"
           "const find=()=>global.get_window_actors().find(a=>{const w=a.meta_window;"
           "return w.get_gtk_application_id()===START||w.get_wm_class()===START;});"
           "const frames=[];let commits=0,actor=null,dmg=0,last=null,closing=false;const t0=now();"
           "const id=global.stage.connect('after-paint',()=>{const t=now();const a=find();"
           "if(a&&a!==actor){if(actor&&dmg)actor.disconnect(dmg);actor=a;dmg=a.connect('damaged',()=>commits++);}"
           "const e=[...fb._entries.values()].find(e=>e.kind==='start');"
           "let worstLayer=0,layerCount=0;const layers=[];"
           "if(e&&e.effect&&e.layers){for(const [s,l] of e.layers){"
           "layers.push(s.meta_window?.get_wm_class()||s.meta_window?.get_gtk_application_id());"
           "if(Math.abs(s.scale_x-1)>0.001||Math.abs(s.scale_y-1)>0.001)continue;"
           "const p=e.places.get(s);if(p&&p.span){const b=l.get_allocation_box();"
           "if(b.x1>-0.5||b.x1<-p.span[0]+0.5||b.y1>-0.5||b.y1<-p.span[1]+0.5)continue;}"
           "const [lx,ly]=l.get_transformed_position();const [sx,sy]=s.get_transformed_position();"
           "worstLayer=Math.max(worstLayer,Math.abs(lx-sx),Math.abs(ly-sy));layerCount++;}}"
           "frames.push({t:Math.round((t-t0)*10)/10,dt:last===null?0:Math.round((t-last)*10)/10,closing,"
           "shown:Boolean(a&&a.mapped&&a.visible&&a.opacity>0),commits,ty:a?Math.round(a.translation_y*10)/10:null,"
           "glass:e?(e.effect?Math.round((e.outer.translation_y+e.backdrop.translation_y)*10)/10:'noblur'):null,"
           "worstLayer:Math.round(worstLayer*10)/10,layerCount,layers});last=t;});"
           "pb._toggleStart();await wait(%d);closing=true;pb._toggleStart();await wait(400);"
           "global.stage.disconnect(id);if(actor&&dmg)actor.disconnect(dmg);await wait(100);return frames;})()")


def summary(all_frames):
    frames = [f for f in all_frames if not f.get('closing')]
    closing = [f for f in all_frames if f.get('closing') and f['shown']]
    shown = next((f for f in frames if f['shown']), None)
    if not shown:
        return {'shown': None}
    t1 = shown['t']
    rise = [f for f in frames if t1 <= f['t'] <= t1 + 300]
    gaps = [f['dt'] for f in rise[1:]]
    first_glass = next((f['t'] for f in frames if isinstance(f['glass'], (int, float))), None)
    return {
        'firstShownMs': t1,
        'framesIn300ms': len(rise),
        'gtkPicturesIn300ms': rise[-1]['commits'] - shown['commits'] if rise else 0,
        'longestFrameMs': max(gaps) if gaps else None,
        'framesOver25ms': sum(1 for g in gaps if g > 25),
        'glassStartsMsAfterShown': None if first_glass is None else round(first_glass - t1, 1),
        'shownWithoutGlass': sum(1 for f in frames if f['shown'] and not isinstance(f['glass'], (int, float))),
        'shownWithoutSettings': sum(1 for f in frames if f['shown'] and 'io.github.win11shell.Settings' not in f.get('layers', [])),
        'worstGlassOffsetPx': max((abs(f['glass'] - f['ty']) for f in frames
                                   if f['shown'] and isinstance(f['glass'], (int, float)) and f['ty'] is not None),
                                  default=None),
        'rose': max((f['ty'] for f in frames if f['shown'] and f['ty'] is not None), default=0) >= 10,
        'closingFrames': len(closing),
        'closingWorstGlassOffsetPx': max((abs(f['glass'] - f['ty']) for f in closing
                                          if isinstance(f['glass'], (int, float)) and f['ty'] is not None), default=None),
        'worstLayerOffsetPx': max((f['worstLayer'] for f in frames + closing
                                   if f['shown'] and f['layerCount'] > 0), default=None),
        'dropped': max((f['ty'] for f in closing if f['ty'] is not None), default=0) >= 8,
    }


def configure(h, blur):
    bridge = f'{PANEL_BRIDGE}._frostedBridge'
    return h.eval(f"JSON.stringify({bridge}.configure({{enabled: true, blur: {str(blur).lower()}, windowBlur: true, "
                  "shadows: true, radius: 36}))")


def run(h):
    h.open('settings:personalization')
    h.sleep(0.5)
    out = {}
    for label, blur in (('glass', True), ('no-glass', False)):
        h.record(f'configure-{label}', configure(h, blur))
        h.sleep(0.5)
        runs = []
        for i in range(4):
            frames = h.eval(OPEN_JS % 700)
            runs.append({'summary': summary(frames), 'frames': frames})
            h.sleep(0.4)
        out[label] = runs
        h.record(f'open-{label}', [r['summary'] for r in runs])
    (h.hm.RUN / 'start-open-timing.json').write_text(json.dumps(out, indent=1))
    h.record('frames', out)
    h.check('Start was measured', all(r['summary'].get('firstShownMs') is not None for rs in out.values() for r in rs))
    glass = [r['summary'] for r in out['glass']]
    h.check('Every frame that shows Start has its glass', all(s['shownWithoutGlass'] == 0 for s in glass), runs=glass)
    h.check('Every frame that shows Start over Settings includes Settings behind the glass',
            all(s['shownWithoutSettings'] == 0 for s in glass), runs=glass)
    h.check('The window and its glass rise together (within 0.5 px in every frame)',
            all(s['worstGlassOffsetPx'] is not None and s['worstGlassOffsetPx'] <= 0.5 for s in glass), runs=glass)
    h.check('The compositor moves Start (it starts 10+ px low)', all(s['rose'] for s in glass), runs=glass)
    h.check('Start drops on closing, its glass with it (within 0.5 px)',
            all(s['dropped'] and (s['closingWorstGlassOffsetPx'] or 0) <= 0.5 for s in glass), runs=glass)
    h.check('Background layers stay locked to the real scene while Start moves (within 1.0 px)',
            all(s['worstLayerOffsetPx'] is not None and s['worstLayerOffsetPx'] <= 1.0 for s in glass), runs=glass)
    h.check('No frame over 25 ms (1.5 frames) while Start rises', all(s['framesOver25ms'] == 0 for s in glass),
            runs=glass)
    failed = [c['check'] for c in h.results['checks'] if not c['ok']]
    h.require('Start opens smoothly', not failed, failed=failed)
