// Run with: node --import ./tests/installer/ext/register.mjs tests/installer/ext/titlebars.mjs
import assert from 'node:assert/strict';
import './world.mjs';
import Meta from 'gi://Meta';
import {TitlebarOverlay, titlebarModeOf, titlebarPolicyOf} from '../../../extension/titlebarBridge.js';

const preferences = titlebarPolicyOf({windows: {
    forceTitlebar: ['Pinta.desktop', 'Example.desktop', 'Legacy.desktop'],
    hideTitlebarHyprland: ['pinta'],
    titlebarOverrides: {
        'example': 'auto',
        'pinta.desktop': 'never',
        'Chrome.desktop': 'always',
    },
}});

assert.equal(titlebarModeOf(preferences, 'Pinta'), 'never');
assert.equal(titlebarModeOf(preferences, 'Example.desktop'), 'auto');
assert.equal(titlebarModeOf(preferences, 'Legacy'), 'always');
assert.equal(titlebarModeOf(preferences, 'chrome'), 'always');
assert.equal(titlebarModeOf(preferences, 'Unlisted'), 'auto');
assert.equal(titlebarModeOf(titlebarPolicyOf({windows: {forceTitlebar: ['Legacy'], hideTitlebarHyprland: ['LEGACY.desktop']}}), 'legacy'), 'never');

const overlay = new TitlebarOverlay();
overlay._policy = preferences;
overlay._windowApp = window => ({get_id: () => `${window.get_wm_class()}.desktop`});
const window = id => ({
    get_window_type: () => Meta.WindowType.NORMAL,
    get_client_type: () => Meta.WindowClientType.WAYLAND,
    is_override_redirect: () => false,
    get_gtk_application_id: () => id,
    get_wm_class: () => id,
});
assert.equal(overlay._qualifies(window('Pinta')), false);
assert.equal(overlay._qualifies(window('Example')), false);
assert.equal(overlay._qualifies(window('Chrome')), true);
assert.equal(overlay._qualifies(window('Legacy')), true);
assert.equal(overlay._qualifies(window('gliff')), true, 'Gliff disables its own caption buttons');
overlay._policy = titlebarPolicyOf({windows: {titlebarOverrides: {'io.github.win11shell.Settings': 'always'}}});
assert.equal(overlay._qualifies(window('io.github.win11shell.Settings')), false, 'native WinPoint apps already draw window controls');
console.log('Title bar policy regressions passed');
