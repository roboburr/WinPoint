// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/window-reachability.mjs
import assert from 'node:assert/strict';
import './world.mjs';
import Meta from 'gi://Meta';
import {NativePanelBridge, reachableWindowRect} from '../../../extension/panelBridge.js';

const work = {x: 0, y: 0, width: 1280, height: 720};
const large = {x: 50, y: -30, width: 1180, height: 780};
assert.deepEqual(reachableWindowRect(large, work, true), {x: 50, y: 0, width: 1180, height: 720});
assert.deepEqual(reachableWindowRect(large, work, false), {x: 50, y: 0, width: 1180, height: 780});
assert.deepEqual(reachableWindowRect({x: -50, y: 640, width: 480, height: 400}, work, true), {x: 0, y: 320, width: 480, height: 400});
const second = {x: -1920, y: 100, width: 1920, height: 1000};
assert.deepEqual(reachableWindowRect({x: -2100, y: -20, width: 2100, height: 1150}, second, false),
    {x: -2100, y: 100, width: 2100, height: 1150});
assert.equal(reachableWindowRect(large, {x: 0, y: 0, width: 0, height: 0}, true), null);

const bridge = new NativePanelBridge();
bridge._enabled = true;
bridge._unmanagingWindows = new WeakSet();
let changes = [];
const fakeWindow = ({frame = large, resizable = true, maximized = false, fullscreen = false} = {}) => ({
    get_window_type: () => Meta.WindowType.NORMAL,
    get_wm_class: () => 'io.github.win11shell.Calendar',
    get_gtk_application_id: () => 'io.github.win11shell.Calendar',
    get_monitor: () => 0,
    get_frame_rect: () => frame,
    get_work_area_for_monitor: () => work,
    is_fullscreen: () => fullscreen,
    is_maximized: () => maximized,
    is_override_redirect: () => false,
    allows_resize: () => resizable,
    allows_move: () => true,
    move_resize_frame: (...args) => changes.push(['resize', ...args]),
    move_frame: (...args) => changes.push(['move', ...args]),
});
bridge._keepWindowReachable(fakeWindow());
assert.deepEqual(changes, [['resize', true, 50, 0, 1180, 720]]);
changes = [];
bridge._keepWindowReachable(fakeWindow({resizable: false}));
assert.deepEqual(changes, [['move', true, 50, 0]]);
changes = [];
bridge._keepWindowReachable(fakeWindow({maximized: true}));
bridge._keepWindowReachable(fakeWindow({fullscreen: true}));
bridge._keepWindowReachable(fakeWindow({frame: {x: 50, y: 10, width: 1180, height: 650}}), false);
assert.deepEqual(changes, []);
console.log('Window reachability regressions passed');
