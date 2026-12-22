"""Exercise Acrylic focus, real dragging over text and surface corner shapes in GNOME."""
import json
from PIL import Image, ImageChops, ImageStat

BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge._frostedBridge"
EXPLORER = 'io.github.win11shell.Explorer'
SETTINGS = 'io.github.win11shell.Settings'

# A deliberately difficult, windowed source: mixed glyph sizes, hard black/white
# contrast and repeated narrow strokes, including at the acrylic rim.
PROBE = r'''
import gi, cairo

gi.require_version('Gtk', '4.0')
from gi.repository import Gtk

app = Gtk.Application(application_id='org.winpoint.AcrylicTextProbe')

def draw(_area, cr, w, h):
    cr.set_source_rgb(.95,.94,.92)
    cr.paint()
    for i, y in enumerate(range(28, h, 39)):
        if i % 3 == 2:
            cr.set_source_rgb(.15,.16,.20)
            cr.rectangle(0,y-27,w,39)
            cr.fill()
            cr.set_source_rgb(.99,.99,.99)
        else:
            cr.set_source_rgb(.08,.08,.08)
        cr.select_font_face('Sans', cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD if i % 2 else cairo.FONT_WEIGHT_NORMAL)
        cr.set_font_size((20,27,17)[i % 3])
        for x in range(12,w,440):
            cr.move_to(x,y)
            cr.show_text('Acrylic • 1234567890 • Fine text |')
    # Worst-case four-pixel sampling phase, between bands of ordinary text.
    cr.set_source_rgb(1,1,1)
    cr.rectangle(530,36,400,165)
    cr.fill()
    cr.set_source_rgb(0,0,0)
    for x in range(530,930,4):
        cr.rectangle(x,36,2,165)
    cr.fill()

def activate(app):
    win = Gtk.ApplicationWindow(application=app,title='Contrasting text behind Acrylic')
    area = Gtk.DrawingArea()
    area.set_draw_func(draw)
    win.set_child(area)
    win.set_default_size(1200,820)
    win.present()
    win.maximize()

app.connect('activate',activate)
app.run([])
'''


def change_theme(h, mode):
    data = json.loads((h.hm.RUN / 'config/win11-gnome/settings.json').read_text())
    theme = dict(data.get('theme', {}))
    theme.update(mode=mode, transparency=True)
    h.hm.write_settings({'theme': theme})


def state(h):
    return h.eval(f"""(async () => {{
        const St = (await import('gi://St')).default;
        const f = {BRIDGE};
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const entries = [];
        for (const [win, e] of f._entries) {{
            if (!e.effect) continue;
            const dim = e.refraction ? JSON.parse(e.refractionKey || '{{}}').win11_dimming?.[0] ?? 0 : 1 - e.effect.brightness;
            const texture = e.refraction?.get_texture?.();
            entries.push({{id: e.window?.get_wm_class(), kind: e.kind, radius: e.effect.radius, dim,
                focused: e.window === global.display.focus_window, held: f._blurHold.has(e.window),
                corners: e.refraction ? JSON.parse(e.refractionKey || '{{}}').win11_corner?.[0] ?? 0 : e.radius, rect:e.rect,
                texture: texture ? [texture.get_width(),texture.get_height()] : null,
                scene: e.scene ? [e.scene.width,e.scene.height] : null}});
        }}
        return {{scale, entries}};
    }})()""")


def entry(h, kind, app_id=None):
    return next((e for e in state(h)['entries'] if e['kind'] == kind and
                 (app_id is None or e['id'] == app_id)), None)


def focus(h, app_id):
    h.eval(f"""(() => {{
        const w = global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==={json.dumps(app_id)});
        if(!w) return false;
        Main.activateWindow(w,global.display.get_current_time_roundtrip());
        return true;
    }})()""")


def sampling_phases(h):
    # Deliberately disable just the minification filter in the private session
    # as a controlled comparison, then restore the normal code.
    def set_linear(enabled):
        return h.eval(f"""(async()=>{{
            const Clutter=(await import('gi://Clutter')).default, f={BRIDGE};
            const linear=Clutter.ScalingFilter.LINEAR;
            if ({str(enabled).lower()}) {{
                const original=f._setSceneContent;
                f._setSceneContent=function(e,l,c){{
                    original.call(this,e,l,c);
                    if(e.kind==='window')l.set_content_scaling_filters(linear,linear);
                }};
            }} else delete f._setSceneContent;
            for(const e of f._entries.values()) if(e.kind==='window')
                for(const layer of e.layers.values())f._setSceneContent(e,layer,layer.get_content());
            return true;
        }})()""")

    def sequence(name):
        means = []
        for phase in range(8):
            h.eval(f"""(async()=>{{
                const GLib=(await import('gi://GLib')).default;
                const d=globalThis.__acrylicDrag;
                globalThis.__acrylicPointer.notify_absolute_motion(GLib.get_monotonic_time(),d.x+315+{phase},d.y+45);
                return true;
            }})()""")
            path = h.screenshot(f'sampling-{name}-{phase}', area=(735,145,80,10), settle=.08)
            with Image.open(h.hm.RUN / 'shots' / path) as im:
                means.append(round(ImageStat.Stat(im.convert('L')).mean[0],3))
        return means

    fixed = sequence('filtered')
    set_linear(True)
    try:
        baseline = sequence('linear')
    finally:
        set_linear(False)
    filtered_spread = max(fixed)-min(fixed)
    linear_spread = max(baseline)-min(baseline)
    h.record('drag.samplingPhases', {'filtered':fixed,'linear':baseline,
                    'filteredSpread':filtered_spread,'linearSpread':linear_spread})
    h.require('Fine-pattern sampling remains stable during one-pixel dragging', filtered_spread < 2.0,
              filtered=fixed, linear=baseline)


def drag_over_text(h):
    # Use a real pointer grab instead of changing the window geometry. The text
    # source is stationary; only the glass should move across it.
    start = h.eval(f"""(async()=>{{
        const Clutter=(await import('gi://Clutter')).default;
        const GLib=(await import('gi://GLib')).default;
        const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{{r();return GLib.SOURCE_REMOVE;}}));
        const seat=global.stage.get_context().get_backend().get_default_seat();
        const p=globalThis.__acrylicPointer=seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==={json.dumps(EXPLORER)});
        const other=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==={json.dumps(SETTINGS)});
        other?.minimize();
        Main.activateWindow(w,global.display.get_current_time_roundtrip());
        await wait(450);
        w.move_frame(true,50,80);await wait(250);
        const f=w.get_frame_rect(), x=f.x+Math.round(f.width*.6), y=f.y+14;
        p.notify_absolute_motion(GLib.get_monotonic_time(),x,y);await wait(70);
        p.notify_button(GLib.get_monotonic_time(),Clutter.BUTTON_PRIMARY,Clutter.ButtonState.PRESSED);await wait(70);
        globalThis.__acrylicDrag={{x,y,frameX:f.x}};
        return globalThis.__acrylicDrag;
    }})()""")
    h.screenshot('drag-text-start', settle=.05)
    try:
        samples = []
        for group in range(3):
            part = h.eval(f"""(async()=>{{
                const GLib=(await import('gi://GLib')).default;
                const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{{r();return GLib.SOURCE_REMOVE;}}));
                const f={BRIDGE}, p=globalThis.__acrylicPointer, d=globalThis.__acrylicDrag;
                const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==={json.dumps(EXPLORER)});
                const source=global.get_window_actors().find(a=>a.meta_window.get_wm_class()==='org.winpoint.AcrylicTextProbe');
                const steps=[];
                for(let i={group*5+1};i<={group*5+5};i++){{
                    p.notify_absolute_motion(GLib.get_monotonic_time(),d.x+21*i,d.y+3*i);await wait(25);
                    const e=f._entries.get(w), layer=e?.layers?.get(source);
                    const [ax,ay]=w.get_compositor_private().get_transformed_position();
                    const [gx,gy]=e?.outer.get_transformed_position()??[null,null];
                    const [sx,sy]=source?.get_transformed_position()??[null,null];
                    const [lx,ly]=layer?.get_transformed_position()??[null,null];
                    steps.push({{x:ax,sourceAligned:lx!==null&&Math.abs(lx-sx)<=2&&Math.abs(ly-sy)<=2,
                        glassAligned:gx!==null&&Math.abs(gx-ax)<=2&&Math.abs(gy-ay)<=2,
                        radius:e?.effect?.radius??0}});
                }}
                return steps;
            }})()""")
            samples.extend(part)
            h.screenshot(f'drag-text-{group+1}', settle=.03)
        h.record('drag.samples', samples)
        sampling_phases(h)
    finally:
        h.eval("""(async()=>{const Clutter=(await import('gi://Clutter')).default;
            const GLib=(await import('gi://GLib')).default;
            globalThis.__acrylicPointer?.notify_button(GLib.get_monotonic_time(),Clutter.BUTTON_PRIMARY,Clutter.ButtonState.RELEASED);
            return true;})()""")
    h.require('Real pointer grab moved the window over the stationary text',
              samples[-1]['x']-start['frameX'] > 170, samples=samples)
    scale = state(h)['scale']
    h.require('Glass retains its full radius and follows the dragged frame',
              all(e['glassAligned'] and abs(e['radius']-40*scale)<1 for e in samples), samples=samples)
    h.require('The text is sampled in its fixed screen position throughout the drag',
              all(e['sourceAligned'] for e in samples), samples=samples)
    h.screenshot('drag-text-released')


def click_screen(h, x, y, secondary=False):
    h.eval(f"""(async()=>{{
        const Clutter=(await import('gi://Clutter')).default, GLib=(await import('gi://GLib')).default;
        const seat=global.stage.get_context().get_backend().get_default_seat();
        const p=globalThis.__acrylicPointer??=seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        const button=Clutter.BUTTON_{'SECONDARY' if secondary else 'PRIMARY'};
        p.notify_absolute_motion(GLib.get_monotonic_time(),{x},{y});
        p.notify_button(GLib.get_monotonic_time(),button,Clutter.ButtonState.PRESSED);
        p.notify_button(GLib.get_monotonic_time(),button,Clutter.ButtonState.RELEASED);
        return true;
    }})()""")


def context_menu(h):
    r=h.eval(f"""(()=>{{
        const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==={json.dumps(EXPLORER)});
        const r=w.get_frame_rect();return [r.x,r.y,r.width,r.height];
    }})()""")
    x,y,w,height=r
    click_screen(h,x+int(w*.6),y+int(height*.65),secondary=True)
    h.screenshot('explorer-context-menu')
    h.record('context.glass', h.eval(f"""(()=>{{
        const f={BRIDGE}, windows=global.get_window_actors().map(a=>a.meta_window);
        const pid=windows.find(w=>w.get_wm_class()==={json.dumps(EXPLORER)}).get_pid();
        const box=r=>[r.x,r.y,r.width,r.height];
        return windows.filter(w=>w.get_pid()===pid).map(w=>{{
            const e=f._entries.get(w);
            return {{wm:w.get_wm_class(),type:w.get_window_type(),frame:box(w.get_frame_rect()),
                buffer:box(w.get_buffer_rect()),glass:e?.rect??null,corners:e?.radius??null}};
        }});
    }})()"""))
    click_screen(h,x+int(w*.4),y+int(height*.8))


def check_rendered_blur(h):
    # The compositor can report an installed blur while a shader accidentally
    # bypasses it. Verify fine detail in the actual screen pixels as well.
    def energy(name, box):
        with Image.open(h.hm.RUN / 'shots' / f'{name}.png') as photo:
            patch = photo.convert('L').crop(box)
        w, height = patch.size
        diff = ImageChops.difference(patch.crop((0,0,w-1,height)), patch.crop((1,0,w,height)))
        return ImageStat.Stat(diff).mean[0]

    for name, box in [('drag-text-3',(735,145,815,155)), ('start-liquid-over-text',(650,145,820,160))]:
        raw = energy('text-background-before-start',box)
        glass = energy(name,box)
        h.require(f'{name}: high-frequency text and stripes are genuinely blurred',
                  raw>40 and glass<max(3,raw*.04), unblurred=raw, through_glass=glass)
    rect=entry(h,'start')['rect']
    with Image.open(h.hm.RUN / 'shots' / 'text-background-before-start.png') as before:
        background=before.convert('RGB')
    with Image.open(h.hm.RUN / 'shots' / 'start-liquid-over-text.png') as after:
        foreground=after.convert('RGB')
    stripe_mean=ImageStat.Stat(foreground.convert('L').crop((595,130,860,168))).mean[0]
    h.require('Start averages the black and white stripes instead of selecting a single phase',
              45<stripe_mean<103, luminance=round(stripe_mean,3))
    x,y,w,height=(rect[k] for k in ('x','y','w','h'))
    corners=[(x,y),(x+w-1,y),(x,y+height-1),(x+w-1,y+height-1)]
    deltas=[max(abs(a-b) for a,b in zip(background.getpixel(point),foreground.getpixel(point))) for point in corners]
    h.require('All four visible Start corners leave the background visible', max(deltas)<35, deltas=deltas)


def run(h):
    change_theme(h, 'dark')
    probe = h.spawn('acrylic-text', ['/usr/bin/python3', '-c', PROBE])
    h.until(lambda: h.eval(f"global.get_window_actors().some(a=>a.meta_window.get_pid()==={probe.pid} && a.mapped)"),
            'contrast source mapped', 10)
    h.open('explorer')
    h.open('settings')
    # Keep both app frames visible and leave actual high-contrast text behind them.
    h.eval(f"""(() => {{
        const windows = global.get_window_actors().map(a=>a.meta_window);
        const a = windows.find(w=>w.get_wm_class()==={json.dumps(EXPLORER)});
        const b = windows.find(w=>w.get_wm_class()==={json.dumps(SETTINGS)});
        a?.move_resize_frame(true,50,80,900,650);
        b?.move_resize_frame(true,480,150,900,660);
        return Boolean(a && b);
    }})()""")
    focus(h, EXPLORER)
    first = h.until(lambda: (lambda e: e if e and abs(e['dim']-.3)<.02 else None)(entry(h,'window',EXPLORER)),
                    'dark Explorer glass', 10)
    h.sleep(.5)
    h.record('dark.initial', state(h))
    h.require('Dark app glass uses the increased blur and dimming',
              abs(first['radius']-40*state(h)['scale']) < 1 and abs(first['dim']-.3) < .02, first=first)
    h.require('Normal app windows keep their 2-pixel rounded corners', first['corners']==2, entry=first)
    h.screenshot('dark-explorer-over-text')

    # Focus repeatedly, including reversing before the 380 ms fade hold expires.
    sequence = h.eval(f"""(async()=>{{
        const GLib=(await import('gi://GLib')).default;
        const f={BRIDGE};
        const St=(await import('gi://St')).default;
        const scale=St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{{r();return GLib.SOURCE_REMOVE;}}));
        const sample=label=>({{label, entries:[...f._entries.values()].filter(e=>e.kind==='window'&&e.effect)
            .map(e=>({{id:e.window.get_wm_class(), radius:e.effect.radius, held:f._blurHold.has(e.window),
                dim:e.refraction?JSON.parse(e.refractionKey||'{{}}').win11_dimming?.[0]??0:1-e.effect.brightness}}))}});
        const windows=global.get_window_actors().map(a=>a.meta_window);
        const a=windows.find(w=>w.get_wm_class()==={json.dumps(EXPLORER)});
        const b=windows.find(w=>w.get_wm_class()==={json.dumps(SETTINGS)});
        const activate=w=>Main.activateWindow(w,global.display.get_current_time_roundtrip());
        const steps=[];
        activate(b);await wait(50);steps.push(sample('focus settings 50ms'));
        await wait(90);steps.push(sample('focus settings 140ms'));
        activate(a);await wait(50);steps.push(sample('reverse explorer 50ms'));
        await wait(120);steps.push(sample('reverse explorer 170ms'));
        activate(b);await wait(50);steps.push(sample('reverse settings 50ms'));
        await wait(130);steps.push(sample('reverse settings 180ms'));
        await wait(400);steps.push(sample('settled settings'));
        return {{scale,steps}};
    }})()""")
    h.record('focus.samples', sequence)
    all_glass = [e for x in sequence['steps'] for e in x['entries']]
    h.require('All visible Acrylic layers keep one constant radius during rapid focus reversals',
              len(all_glass) >= 5 and all(abs(e['radius']-40*sequence['scale'])<1 for e in all_glass), samples=sequence)
    h.require('The outgoing app actually retains its glass during the CSS fade', any(e['held'] for e in all_glass), samples=sequence)
    last=sequence['steps'][-1]['entries']
    h.require('Settled focus leaves only the active window blurred', len(last)==1 and last[0]['id']==SETTINGS, last=last)
    h.screenshot('dark-settings-over-text')
    focus(h, EXPLORER)
    h.screenshot('dark-focus-reversal', settle=.12)
    h.sleep(.5)
    h.screenshot('dark-refocused-explorer')
    drag_over_text(h)
    context_menu(h)

    change_theme(h, 'light')
    light=h.until(lambda: (lambda e: e if e and abs(e['dim'])<.02 else None)(entry(h,'window',EXPLORER)),
                  'light glass updates in place', 10)
    h.require('Light mode preserves its original brightness and stronger blur', abs(light['radius']-40*state(h)['scale'])<1, entry=light)
    h.screenshot('light-explorer-over-text')
    change_theme(h, 'dark')
    dark=h.until(lambda: (lambda e: e if e and abs(e['dim']-.3)<.02 else None)(entry(h,'window',EXPLORER)),
                 'dark dimming updates in place', 10)
    h.require('Changing back to dark restores the darker Acrylic without radius variation', abs(dark['radius']-40*state(h)['scale'])<1, entry=dark)
    h.eval("global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==='io.github.win11shell.Explorer')?.minimize()||true")
    h.sleep(.5)
    h.screenshot('text-background-before-start')
    h.open('start')
    shell=h.until(lambda:entry(h,'start'), 'Start glass', 10)
    h.require('Start preserves the shell glass radius and color', abs(shell['radius']-32*state(h)['scale'])<1 and abs(shell['dim'])<.02, entry=shell)
    h.require('Start keeps its 8-pixel rounded corners', shell['corners']==8, entry=shell)
    h.screenshot('start-liquid-over-text')
    h.record('start.rendered',state(h))
    check_rendered_blur(h)
    h.close('start')
    h.eval("global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_wm_class()==='org.winpoint.AcrylicTextProbe')?.minimize()||true")
    h.sleep(.5)
    click_screen(h,700,400,secondary=True)
    h.screenshot('desktop-context-menu')
    h.record('desktop.context.glass', state(h))
