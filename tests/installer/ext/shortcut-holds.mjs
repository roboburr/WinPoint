// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/shortcut-holds.mjs
// shortcutBridge.js accelId and holdPlan: how WinPoint's Windows shortcuts take their accelerators from GNOME's keys
// (Super+A from "Show all apps", Super+1 from GNOME's favourite 1, Alt/Super+Tab from its switcher) and give them
// back (fake world only: no GJS or display).
import assert from 'node:assert/strict';
import './world.mjs';
import {accelId, holdPlan} from '../../../extension/shortcutBridge.js';

// Compared as GNOME compares accelerators (host shortcuts.rs parse_accel).
assert.equal(accelId('<Super>a'), accelId('<Mod4>A'));
assert.equal(accelId('<Primary><Alt>delete'), accelId('<Control><Alt>Delete'));
assert.equal(accelId('<Super>Prior'), accelId('<Super>Page_Up'), 'xkb\'s and GTK\'s name of one key');
assert.notEqual(accelId('<Shift><Super>s'), accelId('<Super>s'));
for (const bad of ['', '<Foo>a', '<Super>', '<Super', null, 7])
    assert.equal(accelId(bad), null, String(bad));

const held = new Set(['<Super>a', '<Super>Tab', '<Alt>Tab'].map(accelId));
// GNOME's default holds Super+A: taken, and the record says the user had no value of their own.
assert.deepEqual(holdPlan(['<Super>a'], null, undefined, ['<Super>a'], held),
    {write: [], reset: false, record: {user: null, owned: []}});
// Taken and unchanged since: nothing to write again.
assert.deepEqual(holdPlan([], [], {user: null, owned: []}, ['<Super>a'], held),
    {write: null, reset: false, record: {user: null, owned: []}});
// WinPoint lets go of Super+A (the user gave Quick Settings another key): GNOME's default comes back.
assert.deepEqual(holdPlan([], [], {user: null, owned: []}, ['<Super>a'], new Set()),
    {write: null, reset: true, record: null});
// A user's own value with two accelerators of which WinPoint holds one: only that one goes.
const user = ['<Super>Tab', '<Alt>Tab', '<Super>w'];
assert.deepEqual(holdPlan(user, user, undefined, [], held),
    {write: ['<Super>w'], reset: false, record: {user, owned: ['<Super>w']}});
// Task View keeps only Alt+Tab: Super+Tab goes back to the user's key, Alt+Tab stays WinPoint's.
assert.deepEqual(holdPlan(['<Super>w'], ['<Super>w'], {user, owned: ['<Super>w']}, [], new Set([accelId('<Alt>Tab')])),
    {write: ['<Super>Tab', '<Super>w'], reset: false, record: {user, owned: ['<Super>Tab', '<Super>w']}});
// Changed since (GNOME Settings, dconf): the new value is the user's, and it has nothing of WinPoint's.
assert.deepEqual(holdPlan(['<Super>q'], ['<Super>q'], {user: null, owned: []}, ['<Super>a'], held),
    {write: null, reset: false, record: null});
// A key with nothing of WinPoint's is left alone.
assert.deepEqual(holdPlan(['<Super>l'], null, undefined, ['<Super>l'], held),
    {write: null, reset: false, record: null});

console.log('shortcut-holds: ok');
