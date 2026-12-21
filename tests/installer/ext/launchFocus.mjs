// node --import ./tests/installer/ext/register.mjs tests/installer/ext/launchFocus.mjs
// Real bridge, independent explicit window/input model. No GJS, bus, display or user settings.
import assert from 'node:assert/strict';
import {world, Main, runTimers} from './world.mjs';

class Signals {
    constructor() { this.handlers = new Map(); this.next = 1; }
    connect(name, fn) { const id = this.next++; this.handlers.set(id, [name, fn]); return id; }
    disconnect(id) { this.handlers.delete(id); }
    emit(name) { for (const [signal, fn] of [...this.handlers.values()]) if (name === signal) fn(this); }
}
const {Clutter, Gio, Shell} = globalThis.__ge1c.gi;
Object.assign(Clutter.EventType, {KEY_PRESS: 1, BUTTON_PRESS: 2, TOUCH_BEGIN: 3, SCROLL: 4,
    KEY_RELEASE: 5, BUTTON_RELEASE: 6, MOTION: 7});
let rawInput = null, removedFilter = false, userTime = 0xfffffffe, tokenId = 0;
Clutter.event_add_filter = (_actor, fn) => { rawInput = fn; return 73; };
Clutter.event_remove_filter = id => { assert.equal(id, 73); removedFilter = true; };
global.display.get_last_user_time = () => userTime;
global.create_app_launch_context = () => ({get_startup_notify_id: () => `token-${++tokenId}`});
const infos = new Map();
Gio.DesktopAppInfo.new = id => infos.get(id) ?? null;
function info(id, startup = null, flatpak = null) {
    infos.set(id, {get_id: () => id, get_startup_wm_class: () => startup,
        get_string: key => key === 'X-Flatpak' ? flatpak : null});
}
info('org.example.One.desktop');
info('org.example.Two.desktop');
info('wrapper.desktop', 'exact-runtime');
info('flatpak-wrapper.desktop', null, 'org.example.Flatpak');
const tracker = Object.assign(new Signals(), {get_window_app: w => w.trackerId ? {get_id: () => w.trackerId} : null});
Shell.WindowTracker.get_default = () => tracker;
let activations = [], insideLifecycle = false, acceptFocus = true, activeWorkspace = 0, advanceFocusTime = false;
Main.activateWindow = window => {
    assert.equal(insideLifecycle, false, 'activation must be deferred past lifecycle signal emission');
    assert.equal(window.dead, false, 'a dead Meta.Window must never reach Mutter');
    assert.ok(window.actor.mapped || window.mappedOnce,
        'activation requires a mapped actor or a previously displayed mature window');
    assert.ok(window.workspace, 'activation requires a real workspace');
    activations.push(window);
    if (acceptFocus) {
        window.minimized = false;
        activeWorkspace = window.workspace.index;
        window.actor.mapped = true;
        window.actor.emit('notify::mapped');
        if (advanceFocusTime) userTime = ((userTime + 100) >>> 0) || 1;
        global.display.focus_window = window;
        global.display.emit('notify::focus-window');
    }
};
const {NativePanelBridge} = await import('../../../extension/panelBridge.js');
const bridge = new NativePanelBridge();
bridge.enable();
// Non-launch rendering is irrelevant; retain the production watcher and focus/input callbacks.
for (const name of ['_considerPanel', '_considerStrip', '_considerStart', '_considerPicker',
    '_watchActor', '_queueWindows', '_queueGeometry', '_syncStartFocus', '_syncVisibility']) bridge[name] = () => {};
bridge._frostedBridge = {damage() {}, forget() {}, disable() {}, isMoving() { return false; }, suspend() {}};
world.timers.clear();
const flush = () => runTimers({maxMs: 0, rounds: 20});
const advance = ms => { world.now += ms * 1000; };
function event(type, key = 0) {
    assert.equal(rawInput({type: () => type, get_key_symbol: () => key}), Clutter.EVENT_PROPAGATE,
        'the input guard must never eat client input');
}
function launch(id = 'org.example.One.desktop') { return bridge._activationToken({desktopId: id}).token; }
function signal(window, name) {
    insideLifecycle = true;
    try { window.emit(name); } finally { insideLifecycle = false; }
}
function windowFor({id = 'org.example.One', trackerId = `${id}.desktop`, mapped = true,
    startup = '', minimized = false, workspace = 0, type = 0, skip = false, demands = false} = {}) {
    const window = Object.assign(new Signals(), {
        id, trackerId, startup, minimized, dead: false, mappedOnce: mapped, demands_attention: demands,
        actor: Object.assign(new Signals(), {mapped}),
        workspace: workspace === null ? null : {index: workspace}, workspaceReads: 0,
        get_window_type: () => type, is_skip_taskbar: () => skip,
        get_wm_class() { return this.id; }, get_gtk_application_id() { return this.id; },
        get_startup_id() { return this.startup; }, get_compositor_private() { return this.actor; },
        get_pid: () => 101, get_title: () => 'Fixture', get_transient_for: () => null,
        get_workspace() { assert.equal(this.dead, false, 'never query a dead window workspace'); this.workspaceReads++; return this.workspace; },
        has_focus() { return global.display.focus_window === this; },
        unminimize() { if (this.minimized) { this.minimized = false; signal(this, 'notify::minimized'); } },
        unset_demands_attention() {
            this.demands_attention = false;
            signal(this, 'notify::demands-attention');
        },
    });
    const emitActor = window.actor.emit.bind(window.actor);
    window.actor.emit = name => {
        if (window.actor.mapped) window.mappedOnce = true;
        emitActor(name);
    };
    world.actors.push({meta_window: window});
    bridge._watchWindow(window);
    return window;
}
function reset() {
    bridge._clearLaunchGrant();
    for (const window of [...bridge._windows.keys()]) bridge._unwatchWindow(window);
    world.actors = [];
    world.timers.clear();
    global.display.focus_window = null;
    acceptFocus = true;
    advanceFocusTime = false;
    activations = [];
    bridge._dragFilter = 73;
    Main.sessionMode.isLocked = false;
    userTime = 0xfffffffe;
}
let cases = 0;
function test(name, fn) {
    reset(); fn(); cases++;
    console.log(`PASS ${name}`);
}

test('quiet map waits for readiness and activates only after the signal returns', () => {
    launch();
    const window = windowFor({mapped: false});
    signal(window, 'shown');
    assert.equal(activations.length, 0);
    flush();
    assert.equal(activations.length, 0);
    assert.equal(window.workspaceReads, 0, 'unmapped window must not have its workspace queried');
    assert.equal(bridge._launchGrants.size, 1);
    window.actor.mapped = true;
    window.actor.emit('notify::mapped');
    assert.equal(activations.length, 0);
    flush();
    assert.deepEqual(activations, [window]);
    assert.equal(bridge._launchGrants.size, 0);
});
test('late WindowTracker identity is retried', () => {
    launch();
    const window = windowFor({id: 'unknown-runtime', trackerId: null});
    flush(); assert.equal(activations.length, 0);
    window.trackerId = 'org.example.One.desktop';
    tracker.emit('tracked-windows-changed'); flush();
    assert.deepEqual(activations, [window]);
});
test('explicit StartupWMClass and Flatpak aliases work without tracker identity', () => {
    launch('wrapper.desktop');
    const window = windowFor({id: 'exact-runtime', trackerId: 'other.desktop'});
    flush(); assert.deepEqual(activations, [window]);
    reset(); launch('flatpak-wrapper.desktop');
    const flatpak = windowFor({id: 'org.example.Flatpak', trackerId: null});
    flush(); assert.deepEqual(activations, [flatpak]);
});
test('exact startup token works even before desktop/app-id tracking', () => {
    const token = launch();
    const window = windowFor({id: 'unknown-runtime', trackerId: null, startup: token});
    flush(); assert.deepEqual(activations, [window]);
});
test('unrelated app, wrong token, skip-taskbar and dialogs never take the grant', () => {
    launch();
    for (const props of [{id: 'other'}, {id: 'other', startup: 'wrong-token'}, {skip: true}, {type: 3}])
        windowFor(props);
    flush(); assert.equal(activations.length, 0); assert.equal(bridge._launchGrants.size, 1);
});
test('an app without an explicit launch never receives special focus', () => {
    const window = windowFor(); signal(window, 'shown');
    assert.equal(bridge._grantFocus(window), false);
    flush(); assert.equal(activations.length, 0);
});
test('a pre-existing app regaining focus does not consume a later new-window request', () => {
    const old = windowFor({demands: true}); flush(); launch();
    assert.equal(old.demands_attention, false);
    global.display.focus_window = old;
    global.display.emit('notify::focus-window'); flush();
    assert.equal(bridge._launchGrants.size, 1); assert.equal(activations.length, 0);
    advance(800);
    const next = windowFor(); flush();
    assert.deepEqual(activations, [next]); assert.equal(bridge._launchGrants.size, 0);
});
test('a launch acknowledges only matching stale attention; only a fresh present edge grants focus', () => {
    const target = windowFor({demands: true});
    const unrelated = windowFor({id: 'org.example.Two', demands: true}); flush();
    launch();
    assert.equal(target.demands_attention, false);
    assert.equal(unrelated.demands_attention, true);
    assert.equal(bridge._launchGrants.values().next().value.requested.size, 0);
    flush(); assert.equal(activations.length, 0);
    // Independent Mutter model: an already set flag produces no repeated attention edge.
    if (!target.demands_attention) {
        target.demands_attention = true;
        bridge._grantFocus(target);
    }
    flush(); assert.deepEqual(activations, [target]);
});
test('warm attention restores a minimized window on its workspace, once', () => {
    const window = windowFor({minimized: true, workspace: 2}); flush(); launch();
    assert.equal(bridge._grantFocus(window), true);
    assert.equal(activations.length, 0); flush();
    assert.deepEqual(activations, [window]); assert.equal(window.minimized, false); assert.equal(activeWorkspace, 2);
    global.display.focus_window = null;
    assert.equal(bridge._grantFocus(window), false); flush(); assert.equal(activations.length, 1);
});
test('warm shown and explicit unminimize count as activation evidence', () => {
    const window = windowFor({mapped: false}); flush(); launch();
    window.actor.mapped = true; signal(window, 'shown'); flush();
    assert.deepEqual(activations, [window]);
    reset(); const minimized = windowFor({minimized: true}); flush(); launch();
    minimized.minimized = false; signal(minimized, 'notify::minimized'); flush();
    assert.deepEqual(activations, [minimized]);
});
test('warm attention restores an unmapped minimized actor, then waits for asynchronous remap', () => {
    const window = windowFor({mapped: false, minimized: true, workspace: 3}); flush();
    let restores = 0;
    window.unminimize = () => {
        if (!window.minimized) return;
        restores++;
        window.minimized = false;
        signal(window, 'notify::minimized');
    };
    launch(); tracker.emit('tracked-windows-changed'); flush();
    assert.equal(restores, 0, 'a matching existing minimized window alone is not activation evidence');
    assert.equal(bridge._grantFocus(window), true); flush();
    assert.equal(restores, 1);
    assert.equal(activations.length, 0, 'unminimize is not permission to activate an unmapped actor');
    assert.equal(window.workspaceReads, 0, 'workspace access must still wait for a mapped actor');
    assert.equal(bridge._launchGrants.size, 1);
    advance(300);
    window.actor.mapped = true; window.actor.emit('notify::mapped');
    assert.equal(activations.length, 0); flush();
    assert.deepEqual(activations, [window]); assert.equal(activeWorkspace, 3);
    assert.equal(restores, 1); assert.equal(bridge._launchGrants.size, 0);
});
test('a previously mapped requested window may be activated while hidden on another workspace', () => {
    const window = windowFor({workspace: 2}); flush();
    window.actor.mapped = false; window.actor.emit('notify::mapped');
    launch(); tracker.emit('tracked-windows-changed'); flush();
    assert.equal(activations.length, 0, 'old hidden window alone must not receive the grant');
    assert.equal(bridge._grantFocus(window), true); flush();
    assert.deepEqual(activations, [window]); assert.equal(activeWorkspace, 2);
    assert.equal(window.actor.mapped, true); assert.equal(bridge._launchGrants.size, 0);
});
test('an unsuccessful activation keeps its grant until focus is confirmed', () => {
    launch(); acceptFocus = false;
    const window = windowFor(); flush();
    assert.deepEqual(activations, [window]); assert.equal(bridge._launchGrants.size, 1);
    acceptFocus = true; tracker.emit('tracked-windows-changed'); flush();
    assert.deepEqual(activations, [window, window]); assert.equal(bridge._launchGrants.size, 0);
});
test('newer explicit launch supersedes an already queued older app', () => {
    launch(); windowFor();
    launch('org.example.Two.desktop');
    const newer = windowFor({id: 'org.example.Two'}); flush();
    assert.deepEqual(activations, [newer]);
});
test('slow map after ten seconds works, but never after the monotonic minute', () => {
    launch(); advance(25000); const slow = windowFor(); flush(); assert.deepEqual(activations, [slow]);
    reset(); launch(); advance(60001); windowFor(); flush();
    assert.equal(activations.length, 0); assert.equal(bridge._launchGrants.size, 0);
});
test('every newer press/scroll cancels, while motion and releases do not', () => {
    for (const type of [1, 2, 3, 4]) {
        reset(); launch(); event(type); windowFor(); flush();
        assert.equal(activations.length, 0); assert.equal(bridge._launchGrants.size, 0);
    }
    reset(); launch(); for (const type of [5, 6, 7]) event(type);
    const window = windowFor(); flush(); assert.deepEqual(activations, [window]);
});
test('user choosing another app prevents a delayed map stealing focus', () => {
    launch(); const delayed = windowFor({mapped: false}); flush();
    event(Clutter.EventType.BUTTON_PRESS);
    const chosen = windowFor({id: 'org.example.Two'}); global.display.focus_window = chosen;
    delayed.actor.mapped = true; delayed.actor.emit('notify::mapped'); flush();
    assert.equal(global.display.focus_window, chosen); assert.equal(activations.length, 0);
});
test('without raw input guard the fallback is short and checks exact last-user-time', () => {
    bridge._dragFilter = 0; launch(); advance(9000); const window = windowFor(); flush();
    assert.deepEqual(activations, [window]);
    reset(); bridge._dragFilter = 0; launch(); advance(10001); windowFor(); flush();
    assert.equal(activations.length, 0);
    reset(); bridge._dragFilter = 0; userTime = 0xffffffff; launch(); userTime = 1; windowFor(); flush();
    assert.equal(activations.length, 0, 'wrap is a changed timestamp, never a negative age');
    reset(); bridge._dragFilter = 0; userTime = 0; assert.ok(launch());
    assert.equal(bridge._launchGrants.size, 0, 'unknown user-time permits no fallback grant');
});
test('a native client input missed by the raw filter still cancels through display user-time', () => {
    launch(); assert.equal(bridge._dragFilter, 73);
    userTime = 1; // Real input across the 32-bit timestamp wrap; deliberately no raw filter call.
    windowFor(); flush();
    assert.equal(activations.length, 0); assert.equal(bridge._launchGrants.size, 0);
});
test('our successful focus may advance display user-time and still completes its grant', () => {
    launch(); advanceFocusTime = true;
    const window = windowFor(); flush();
    assert.deepEqual(activations, [window]); assert.equal(global.display.focus_window, window);
    assert.equal(bridge._launchGrants.size, 0); assert.equal(userTime, 98);
    reset(); launch(); const focused = windowFor();
    global.display.focus_window = focused; userTime = 1;
    const current = bridge._currentLaunchGrant;
    bridge._currentLaunchGrant = () => { throw new Error('confirmed focus must retire before the counter cancellation check'); };
    try { bridge._completeLaunchFocus(focused); } finally { bridge._currentLaunchGrant = current; }
    assert.equal(bridge._launchGrants.size, 0);
});
test('unmanaging before idle is never sent back into Mutter', () => {
    launch(); const window = windowFor(); signal(window, 'unmanaging'); window.dead = true;
    flush(); assert.equal(activations.length, 0); assert.equal(window.workspaceReads, 0);
});
test('missing workspace is retried safely after it becomes valid', () => {
    launch(); const window = windowFor({workspace: null}); flush(); assert.equal(activations.length, 0);
    window.workspace = {index: 0}; signal(window, 'workspace-changed'); flush();
    assert.deepEqual(activations, [window]);
});
test('a locked session cannot consume a queued launch', () => {
    launch(); windowFor(); Main.sessionMode.isLocked = true; flush();
    assert.equal(activations.length, 0); assert.equal(bridge._launchGrants.size, 0);
});
test('the existing raw DnD Escape observer still records cancellation', () => {
    bridge._dndSourcePid = 17; bridge._tabDrags.set(17, 1); bridge._dndEscaped = false;
    launch(); event(Clutter.EventType.KEY_PRESS, Clutter.KEY_Escape);
    assert.equal(bridge._dndEscaped, true); assert.equal(bridge._launchGrants.size, 0);
});
reset(); launch(); const last = windowFor({mapped: false});
assert.ok(bridge._launchActors.has(last));
bridge.disable();
assert.equal(bridge._launchGrants.size, 0); assert.equal(bridge._launchActors.size, 0);
assert.equal(bridge._launchIdleId, 0); assert.equal(bridge._launchExpiryId, 0);
assert.equal(removedFilter, true); assert.equal(world.timers.size, 0);
console.log(`launch focus: ${cases} independent cases and disable cleanup passed`);
