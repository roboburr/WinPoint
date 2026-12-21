// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/glass-sampling.mjs
// A new snapshot is shared by glass surfaces with different minification needs.
// Keep the taskbars at their original settings even if an app or Start uses mipmaps.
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
    const entry = {kind, blurRect: rect, scene: new Actor()};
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
const bars = [layer('taskbar'), layer('strip')];
assert.equal(bars[0].content.get_texture().auto, undefined, 'Taskbars alone do not allocate mipmaps');
const start = layer('start');
const first = start.content;
assert.equal(first.get_texture().auto, true, 'Start must filter text even when no app is focused');
const cards = [start, layer('window'), layer('popup'), layer('flyout')];
// Model the centre samples of a 4:1 reduction over two-pixel black/white
// stripes. The unfiltered two centre texels miss one colour at odd offsets.
function phases(actor) {
    const stripe = [0, 0, 255, 255];
    const mipmapped = actor.filters[0] === Clutter.ScalingFilter.TRILINEAR && actor.content.get_texture().auto;
    const footprint = mipmapped ? [0, 1, 2, 3] : [1, 2];
    return stripe.map((_, phase) =>
        footprint.reduce((sum, i) => sum + stripe[(phase + i) % 4], 0) / footprint.length);
}
for (const card of cards) {
    assert.deepEqual(card.filters, [2, 0]);
    assert.deepEqual(phases(card), [127.5, 127.5, 127.5, 127.5]);
}
assert.equal(glass._sourceCaptures, 1);
damage();
assert.equal(glass._sourceCaptures, 2, 'Only one capture for all consumers');
assert.notEqual(first, start.content);
assert.equal(start.content.get_texture().auto, true, 'Replacement texture gets fresh mipmaps');
for (const actor of [...bars, ...cards]) assert.equal(actor.content, start.content);
for (const bar of bars) assert.equal(bar.filters, undefined);
supported = false;
damage();
for (const card of cards) {
    assert.deepEqual(card.filters, [0, 0], 'No trilinear filtering on a texture without mipmaps');
    assert.deepEqual(phases(card), [127.5, 255, 127.5, 0]);
}
assert.equal(world.timers.size, 0);
console.log('GNOME Acrylic snapshot filtering and shared texture tests passed');
