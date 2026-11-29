// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/autohide.mjs
// Existing fake GNOME world only: no GJS, display, D-Bus or user settings are opened.
import assert from 'node:assert/strict';
import {world, Main} from './world.mjs';
import {NativePanelBridge} from '../../../extension/panelBridge.js';

const monitors = [
    {index: 0, x: 0, y: 0, width: 800, height: 600},
    {index: 1, x: 800, y: 0, width: 800, height: 600},
];
Main.layoutManager.monitors = monitors;
Main.layoutManager.primaryMonitor = monitors[0];
Main.layoutManager.primaryIndex = 0;
let pointer = [400, 300, 0];
global.get_pointer = () => pointer;
const panel = () => ({
    hidden: false, changes: 0,
    get_pid: () => 42,
    get_wm_class: () => 'io.github.win11shell.Panel',
    get_window_type: () => 0, is_above: () => false, is_on_all_workspaces: () => false,
    set_type() {}, hide_from_window_list() {}, stick() {}, make_above() {},
    get_frame_rect: () => ({x: 0, y: 0, width: 800, height: 600}),
    get_compositor_private: () => ({mapped: false, visible: false}),
    stage_to_protocol_rect: rect => rect,
    inhibit_mapped() { this.hidden = true; this.changes++; },
    uninhibit_mapped() { this.hidden = false; this.changes++; },
    unminimize() { assert.equal(this.hidden, false, 'unhide before requesting keyboard focus'); },
    focus() { assert.equal(this.hidden, false); },
});
const main = panel(), second = panel();
const b = new NativePanelBridge({autoHide: true});
b.enable();
b._notificationsBridge.sync = () => {};
b._frostedBridge.sync = () => {};
b._queueFrosted = () => {};
b._queueWindows = () => {};
b._considerPanel(main);
assert.equal(b._panelPresent, true, 'first-map inhibition still announces the adopted panel');
b._strips.set(second, {monitor: 1, inhibited: false, strut: null});
b._syncVisibility();
assert.equal(main.hidden, true, 'primary hides on an ordinary desktop');
assert.equal(second.hidden, true, 'secondary hides independently');
assert.equal(b._strut, null, 'hidden primary reserves no space');
assert.equal(b._strips.get(second).strut, null, 'hidden secondary reserves no space');

pointer = [400, 570, 0];
b._pollAutoHide();
assert.equal(main.hidden, true, 'invisible 48px strip must not intercept/reveal above the edge');
pointer = [400, 599, 0];
b._pollAutoHide();
assert.equal(main.hidden, false, 'bottom pixel reveals primary');
assert.equal(second.hidden, true);
assert.equal(b._strut, null, 'revealing never resizes maximised windows');
const changes = main.changes;
pointer = [400, 570, 0];
for (let i = 0; i < 10; i++) b._pollAutoHide();
assert.equal(main.hidden, false, 'moving within revealed strip keeps it open');
assert.equal(main.changes, changes, 'pointer polling does not repeatedly map/unmap');
pointer = [400, 300, 0];
world.now += 300000;
b._pollAutoHide();
assert.equal(main.hidden, false, 'short leave grace permits reaching a menu');
world.now += 600000;
b._pollAutoHide();
assert.equal(main.hidden, true, 'primary hides after leaving');

pointer = [1000, 599, 0];
b._pollAutoHide();
assert.equal(second.hidden, false, 'secondary edge reveals its own taskbar');
assert.equal(main.hidden, true);
b._setTaskbarPopover({monitor: 1, pid: 42, token: '1', open: true});
b._setTaskbarPopover({monitor: 1, pid: 42, token: '2', open: true});
pointer = [1000, 400, 0];
world.now += 600000;
b._pollAutoHide();
assert.equal(second.hidden, false, 'popover above secondary strip remains usable');
b._setTaskbarPopover({monitor: 1, pid: 42, token: '1', open: false});
assert.equal(second.hidden, false, 'closing an older popover cannot release a newer one');
b._setTaskbarPopover({monitor: 1, pid: 42, token: '2', open: false});
assert.equal(second.hidden, true);
assert.throws(() => b._setTaskbarPopover({monitor: 1, pid: 99, token: '3', open: true}));

b._setPanelKeyboard({exclusive: true});
assert.equal(main.hidden, false, 'keyboard flyouts remain open away from the edge');
b._panelExclusive = false;
b._startOpen = () => true;
b._syncVisibility();
assert.equal(main.hidden, false, 'Start keeps its taskbar visible');
b._startOpen = () => false;
b._requestReveal();
assert.equal(main.hidden, false, 'keyboard shortcut reveals before Start maps');
b._revealUntil = 0;
b._inOverview = true;
b._syncVisibility();
assert.equal(main.hidden, true, 'overview overrides hover/keyboard holds');
b._inOverview = false;
b.setAutoHide(false);
assert.equal(main.hidden, false);
assert.equal(second.hidden, false);
assert.ok(b._strut, 'turning auto-hide off restores reserved primary space');
assert.ok(b._strips.get(second).strut, 'turning auto-hide off restores secondary space');
assert.equal(b._autoHideId, 0, 'no pointer timer when disabled');
b.setAutoHide(true);
assert.ok(b._autoHideId);
const timer = b._autoHideId;
b._removeStrut();
b._removeStripStrut(b._strips.get(second));
b._panel = null;
b._strips.clear();
b.disable();
assert.equal(world.timers.has(timer), false, 'disable removes the pointer timer');
assert.equal(b._autoHideUntil.size, 0);
assert.equal(b._popoverHolds.size, 0);
console.log('auto-hide: edge, grace, secondary monitors, popovers, keyboard, work areas and cleanup passed');
