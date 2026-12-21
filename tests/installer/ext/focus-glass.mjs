// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/focus-glass.mjs
// Exercise the real GNOME focus/hold logic and shader parameters without a desktop session.
import assert from 'node:assert/strict';
import {Actor, world, runTimers} from './world.mjs';
const {Clutter, GLib, GObject, Meta, Shell, St} = globalThis.__ge1c.gi;

GObject.registerClass = type => type;
Clutter.Actor = Actor;
Clutter.BindConstraint = class { constructor(params) { Object.assign(this, params); } };
Clutter.BindCoordinate = {SIZE: 1};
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
    get_parent: () => parent, connectObject() {}, set_style(style) { this.style = style; }, ease() {},
    add_effect_with_name(name, effect) { (this.effects ??= new Map()).set(effect, name); },
    remove_effect(effect) { this.effects.delete(effect); },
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
        get_gtk_application_id: () => null, get_window_type: () => Meta.WindowType.NORMAL, get_transient_for: () => null,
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
const checkGlass = (w, radius, dimming, corner = 2) => {
    const {effect, refraction} = entry(w);
    assert.equal(effect.radius, radius);
    assert.equal(effect.brightness, 1, 'Do not dim twice');
    assert.deepEqual(refraction.uniforms.win11_dimming, [dimming]);
    const e = entry(w);
    const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
    assert.equal(e.radius, corner);
    assert.ok(e.outer.style.includes(`border-radius: ${corner}px;`));
    assert.deepEqual(refraction.uniforms.win11_corner, [corner, scale]);
    assert.deepEqual(JSON.parse(e.refractionKey).win11_corner, [corner, scale]);
    if (w === panel) {
        assert.deepEqual([...e.backdrop.effects.values()], ['win11-frosted-backdrop', 'win11-edge-refraction']);
    } else {
        assert.deepEqual(e.backdrop.get_children(), [e.scene]);
        assert.equal(e.scene.clip_to_allocation, true);
        assert.deepEqual([...e.scene.effects.values()], ['win11-frosted-backdrop']);
        assert.deepEqual([...e.backdrop.effects.values()], ['win11-edge-refraction'],
            'Clutter must apply the corner mask to the final blurred image');
    }
    if (w === 'flyout:taskview:0') assert.deepEqual(refraction.uniforms.win11_strength, [0, 0]);
    else assert.notDeepEqual(refraction.uniforms.win11_strength, [0, 0]);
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
for (const state of ['maximized_vertically', 'maximized_horizontally', 'is_maximized']) {
    explorer[state] = state === 'is_maximized' ? () => true : true;
    glass.sync();
    checkGlass(explorer, 40, 0.3, 0);
    assert.equal(entry(explorer).shadowOption, false);
    explorer[state] = state === 'is_maximized' ? () => false : false;
    glass.sync();
    checkGlass(explorer, 40, 0.3);
    assert.equal(entry(explorer).shadowOption, true);
}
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
checkGlass(panel, 64, 0, 0);

// Opening Start must also allow the losing application's 340 ms GTK transition to finish.
glass.start({pid: 3, phase: 'open', motion: false});
focus(start);
checkGlass(start, 64, 0, 8);
for (const [name, corner] of Object.entries({
    quick: 2, notifications: 2, toasts: 2, context: 8, jumplist: 8, winx: 8, tray: 8, taskview: 0,
})) {
    glass.flyout({pid: 3, name, size: {w: 1440, h: 900}, rects: [{x: 800, y: 400, w: 320, h: 400}]});
    checkGlass(`flyout:${name}:0`, 64, 0, corner);
}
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
clients.push(menu);
glass.sync();
checkGlass(menu, 64, 0, 8);
// Exclude GTK's external shadow by using the reported content frame.
menu.get_frame_rect = () => ({x: 28, y: 20, width: 1384, height: 844});
glass.sync();
assert.deepEqual(entry(menu).rect, {x: 28, y: 20, w: 1384, h: 844});
for (const [owner, corner] of [['SecondaryDesktop.Monitor1', 2], ['SecondaryTaskbar.Monitor1', 8]]) {
    const secondary = makeWindow(3, owner);
    menu.get_pid = () => 3;
    menu.get_transient_for = () => secondary;
    glass.sync();
    checkGlass(menu, 64, 0, corner);
    menu.get_pid = () => 1;
    glass.sync();
    assert.equal(entry(menu), undefined, 'Never borrow a different process’s Panel registration');
    menu.get_pid = secondary.get_pid = () => 4;
    glass.sync();
    assert.equal(entry(menu), undefined, 'Unregistered shell identity');
}
clients.pop();
clients.shift();
glass.forget(1);
assert.equal(glass._darkHosts.has(1), false, 'Do not reuse another app’s theme after PID reuse');
glass.disable();
assert.equal(glass._darkHosts.size, 0);
console.log('GNOME fixed-strength glass, focus reversal and theme tests passed');
