// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/focus-glass.mjs
// Exercise the real GNOME focus/hold logic and shader parameters without a desktop session.
import assert from 'node:assert/strict';
import {Actor, world, runTimers} from './world.mjs';
const {Clutter, GLib, GObject, Meta, Shell, St} = globalThis.__ge1c.gi;

GObject.registerClass = type => type;
Clutter.ShaderEffect = class {
    static new_with_snippet() {}
    uniforms = {};
    set_uniform_float(name, size, values) {
        assert.equal(size, values.length);
        this.uniforms[name] = values;
    }
};
Shell.BlurEffect = class {
    constructor(params) { Object.assign(this, params); }
};
Clutter.Timeline = class {
    constructor() { assert.fail('Only GTK animates focus transitions'); }
};
GLib.Source = {remove: id => world.timers.delete(id)};
GLib.get_monotonic_time = () => world.now;
const parent = {};
Object.assign(Actor.prototype, {
    get_parent: () => parent, connectObject() {}, set_style() {}, add_effect_with_name() {}, ease() {},
});
const {NativeFrostedBridge} = await import('../../../extension/frostedBridge.js');
const makeWindow = (pid, name) => {
    const rect = {x: 0, y: 0, width: 1440, height: 900};
    const actor = new Actor({
        mapped: true, opacity: 255, scale_x: 1, scale_y: 1, translation_x: 0, translation_y: 0,
        translation_z: 0, rotation_angle_z: 0, get_transformed_size: () => [rect.width, rect.height],
    });
    return {
        get_pid: () => pid, get_wm_class: () => 'io.github.win11shell.' + name,
        get_gtk_application_id: () => null, get_window_type: () => Meta.WindowType.NORMAL,
        get_compositor_private: () => actor, is_fullscreen: () => false, is_maximized: () => false,
        showing_on_its_workspace: () => true, get_frame_rect: () => rect, get_buffer_rect: () => rect,
    };
};
const explorer = makeWindow(1, 'Explorer'), settings = makeWindow(2, 'Settings');
const panel = makeWindow(3, 'Panel'), start = makeWindow(3, 'Start');
const clients = [explorer, settings, panel, start];
const glass = new NativeFrostedBridge({
    registeredOnly: true, available: () => true, windows: () => clients, panel: () => panel,
    geometry: () => ({available: true, x: 0, y: 0, w: 1440, h: 900, barHeight: 48}),
});
glass._below = glass._scene = () => true;
glass._place = (entry, item) => { entry.rect = entry.blurRect = item.rect; };
const register = (w, kind, dark) => glass.register({pid: w.get_pid(), kind, dark, transparency: true});
const focus = w => { global.display.focus_window = w; glass.sync(); };
const entry = w => glass._entries.get(w);
const visible = w => glass.capabilities().windows.find(v => v.pid === w.get_pid()).blur;
const checkGlass = (w, radius, dimming) => {
    const {effect, refraction} = entry(w);
    assert.equal(effect.radius, radius);
    assert.equal(effect.brightness, 1, 'Do not dim twice');
    assert.deepEqual(refraction.uniforms.win11_dimming, [dimming]);
    assert.notDeepEqual(refraction.uniforms.win11_strength, [0, 0]);
};
glass.configure({enabled: true});
register(explorer, 'explorer', true);
register(settings, 'settings', false);
register(panel, 'panel', true);
register(start, 'start', true);
focus(explorer);
const effect = entry(explorer).effect;
checkGlass(explorer, 40, 0.3);
assert.equal(visible(explorer), true);
focus(settings);
assert.equal(visible(explorer), false, 'Signal GTK to fade its tint immediately');
checkGlass(settings, 40, 0);
world.now += 110000;
glass.sync();
checkGlass(explorer, 40, 0.3);
focus(explorer);
assert.equal(entry(explorer).effect, effect, 'Rapid reversal reuses full-strength glass');
assert.equal(visible(explorer), true);
world.now += 400000;
runTimers();
assert.equal(entry(explorer).effect, effect);
assert.equal(entry(settings).effect, null);
register(explorer, 'explorer', false);
checkGlass(explorer, 40, 0);
register(explorer, 'explorer', true);
assert.equal(entry(explorer).effect, effect, 'Switching theme updates the live shader');
St.ThemeContext.get_for_stage(global.stage).scale_factor = 2;
glass.sync();
checkGlass(explorer, 80, 0.3);
checkGlass(panel, 64, 0);

// Opening Start must also allow the losing application's 340 ms GTK transition to finish.
glass.start({pid: 3, phase: 'open', motion: false});
focus(start);
glass.flyout({pid: 3, name: 'quick', size: {w: 1440, h: 900}, rects: [{x: 800, y: 400, w: 320, h: 400}]});
checkGlass(start, 64, 0);
checkGlass('flyout:quick:0', 64, 0);
assert.equal(visible(explorer), false);
world.now += 340000;
glass.sync();
checkGlass(explorer, 80, 0.3);
world.now += 60000;
runTimers();
assert.equal(entry(explorer).effect, null, 'Remove glass once the tint is opaque');
assert.equal(world.timers.size, 0);

// A menu is a separate surface, even if it shares the dark window's PID.
Meta.WindowType.POPUP_MENU = 42;
const menu = makeWindow(1, 'Explorer');
menu.get_window_type = () => Meta.WindowType.POPUP_MENU;
menu.get_transient_for = () => explorer;
explorer.get_transient_for = () => null;
clients.push(menu);
glass.sync();
checkGlass(menu, 64, 0);
clients.pop();
clients.shift();
glass.forget(1);
assert.equal(glass._darkHosts.has(1), false, 'Do not reuse another app’s theme after PID reuse');
glass.disable();
assert.equal(glass._darkHosts.size, 0);
console.log('GNOME fixed-strength glass, focus reversal and theme tests passed');
