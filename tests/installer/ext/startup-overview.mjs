// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/startup-overview.mjs
// Win11Taskbar._suppressStartupOverview against a model of GNOME 50's startup (fake world only: no GJS or display).
// GNOME 50 hangs when the overview is hidden while its startup animation runs: OverviewControls.runStartupAnimation
// then awaits an allocation that never comes, LayoutManager never emits startup-complete, and its cover pane and
// actionMode NONE take every click and key (Ubuntu 26.04, 2026-12-24). The model's hide() fails the test instead.
import assert from 'node:assert/strict';
import {Main, Actor} from './world.mjs';
import Win11Taskbar from '../../../extension/extension.js';

const STARTUP_STYLE = 'transition-duration: 0ms;';

function shell({startingUp, overviewVisible}) {
    const lm = Main.layoutManager;
    for (const object of [lm, Main.overview]) object._handlers = new Map();
    delete lm._winpointStartupOverviewHandled;
    Object.assign(lm, {_startingUp: startingUp, _startInOverview: true, overviewGroup: new Actor({opacity: 255})});
    Main.panel.style = overviewVisible && startingUp ? STARTUP_STYLE : null;
    const overview = Main.overview;
    Object.assign(overview, {visible: overviewVisible, hides: 0});
    overview.hide = () => {
        assert.equal(lm._startingUp, false, 'the overview is never hidden during GNOME\'s startup animation');
        overview.hides++;
    };
    return {
        lm, overview,
        completeStartup() { lm._startingUp = false; lm.emit('startup-complete'); },
        hideDone() { overview.visible = false; overview.emit('hidden'); },
    };
}

function extension() {
    const ext = Object.create(Win11Taskbar.prototype);
    Object.assign(ext, {_signals: [], _destroyed: false});
    return ext;
}

// The race lost (this module enabled after GNOME chose the overview path): the animation plays out unseen and the
// overview goes once startup is complete; its group gets its opacity back when it is hidden.
{
    const s = shell({startingUp: true, overviewVisible: true});
    const ext = extension();
    ext._suppressStartupOverview();
    assert.equal(s.lm._startInOverview, false);
    assert.equal(s.overview.hides, 0, 'nothing is hidden while starting up');
    assert.equal(s.lm.overviewGroup.opacity, 0, 'a running startup overview is not seen');
    s.overview.emit('showing');
    assert.equal(s.overview.hides, 0);
    s.completeStartup();
    assert.equal(s.overview.hides, 1, 'the overview goes once startup is complete');
    assert.equal(Main.panel.style, null, 'the startup transition style is undone');
    assert.equal(s.lm.overviewGroup.opacity, 0, 'still unseen while it animates out');
    s.hideDone();
    assert.equal(s.lm.overviewGroup.opacity, 255, 'the overview is visible again for later use');
    assert.equal(ext._overviewOpacity, undefined);
}

// The race won (enabled before GNOME's choice): no overview, nothing hidden or made transparent.
{
    const s = shell({startingUp: true, overviewVisible: false});
    const ext = extension();
    ext._suppressStartupOverview();
    assert.equal(s.lm._startInOverview, false, 'GNOME takes the plain zoom-in path');
    assert.equal(s.lm.overviewGroup.opacity, 255);
    s.completeStartup();
    assert.equal(s.overview.hides, 0);
    assert.equal(s.lm.overviewGroup.opacity, 255);
}

// An overview that starts showing during startup after enable() is also left to finish, unseen.
{
    const s = shell({startingUp: true, overviewVisible: false});
    extension()._suppressStartupOverview();
    s.overview.visible = true;
    s.overview.emit('showing');
    assert.equal(s.overview.hides, 0);
    assert.equal(s.lm.overviewGroup.opacity, 0);
    s.completeStartup();
    assert.equal(s.overview.hides, 1);
    s.hideDone();
    assert.equal(s.lm.overviewGroup.opacity, 255);
}

// After startup (enable() when the session is long running): an open overview goes at once, as before.
{
    const s = shell({startingUp: false, overviewVisible: true});
    extension()._suppressStartupOverview();
    assert.equal(s.overview.hides, 1);
    assert.equal(s.lm.overviewGroup.opacity, 255, 'only a startup overview is made transparent');
}

// Once per GNOME Shell run: a re-enable (after the lock screen) leaves an overview the user opened alone.
{
    const s = shell({startingUp: false, overviewVisible: false});
    extension()._suppressStartupOverview();
    s.overview.visible = true;
    extension()._suppressStartupOverview();
    assert.equal(s.overview.hides, 0);
}

// disable() during the startup overview gives the overview its opacity back (disable calls _unmaskOverview).
{
    const s = shell({startingUp: true, overviewVisible: true});
    const ext = extension();
    ext._suppressStartupOverview();
    assert.equal(s.lm.overviewGroup.opacity, 0);
    ext._unmaskOverview();
    assert.equal(s.lm.overviewGroup.opacity, 255);
    ext._unmaskOverview();
    assert.equal(s.lm.overviewGroup.opacity, 255, 'a second call changes nothing');
}

console.log('startup-overview: ok');
