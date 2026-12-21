// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/glass-sampling.mjs
// Each paint_to_content() returns a new texture. The actor requesting minification
// may share that snapshot with Start or the taskbar, both of which keep their filters.
import assert from 'node:assert/strict';
import {Actor, world, runTimers} from './world.mjs';
const {Clutter} = globalThis.__ge1c.gi;
Clutter.ScalingFilter = {LINEAR: 0, TRILINEAR: 2};
Clutter.Actor = class extends Actor {
    set_content(content) { this.content = content; }
    set_content_scaling_filters(min, mag) { this.filters = [min, mag]; }
};
const {NativeFrostedBridge} = await import('../../../extension/frostedBridge.js');
const desktop = new Actor({mapped: true, width: 1440, height: 900});
desktop.get_transformed_size = () => [desktop.width, desktop.height];
const window = {
    get_wm_class: () => 'io.github.win11shell.Desktop', get_gtk_application_id: () => null,
    get_monitor: () => 0, get_compositor_private: () => desktop,
};
let supported = true;
desktop.paint_to_content = () => {
    const texture = supported ? {set_auto_mipmap(on) { this.auto = on; }} : {};
    return {get_texture: () => texture};
};
const glass = new NativeFrostedBridge({windows: () => [window]});
const rect = {x: 0, y: 0, w: 900, h: 650};
function layer(kind) {
    const entry = {kind, blurRect: rect, backdrop: new Actor()};
    const actor = {};
    glass._entries.set(kind, entry);
    assert.ok(glass._scene(entry, {window, actor, kind, rect}, {get_children: () => [actor]}));
    return entry.layers.get(desktop);
}
function damage() {
    desktop.emit('damaged');
    desktop.emit('damaged');
    runTimers({maxMs: 33});
}
const bar = layer('taskbar');
const start = layer('start');
assert.equal(bar.content.get_texture().auto, undefined, 'Shell alone does not allocate mipmaps');
const app = layer('window');
const first = app.content;
assert.equal(first.get_texture().auto, true);
assert.deepEqual(app.filters, [2, 0]);
assert.equal(glass._sourceCaptures, 1);
damage();
assert.equal(glass._sourceCaptures, 2, 'Only one capture for all consumers');
assert.notEqual(first, app.content);
assert.equal(app.content.get_texture().auto, true, 'Replacement texture gets fresh mipmaps');
for (const shell of [bar, start]) {
    assert.equal(shell.content, app.content);
    assert.equal(shell.filters, undefined);
}
supported = false;
damage();
assert.deepEqual(app.filters, [0, 0], 'No trilinear filtering on a texture without mipmaps');
assert.equal(world.timers.size, 0);
console.log('GNOME Acrylic snapshot filtering and shared texture tests passed');
