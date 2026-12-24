// SPDX-License-Identifier: MIT
// The Windows key and WinPoint's Windows shortcuts: Task View (Alt+Tab, Win+Tab), Task Manager (Ctrl+Alt+Delete,
// Ctrl+Shift+Esc), Win+E, Win+I, Win+S, Win+R, Win+A, Win+N, Win+X, Win+D, Win+Shift+S, Win+1…9 and the virtual
// desktops (Ctrl+Win+D, Ctrl+Win+Left/Right, Ctrl+Win+F4).
//
// * The Windows key (mutter's overlay-key signal; GNOME's own handler is blocked) opens WinPoint's Start, unless
//   Sticky Keys is on or WinPoint's setting start.windowsKey is false (Geavanceerde toetsenbordinstellingen ›
//   "Windows-toets opent Start", notes/claude/settings-parity.md amendment 58), read from Win11's settings.json at
//   each press. GNOME's overlay-key itself is a separate GNOME-only row on that page.
// * Every shortcut is a key of the extension's schema (editable on Sneltoetsen, amendment 13; the defaults are
//   Windows 11's) and holds its accelerators one by one: while a WinPoint key has an accelerator, that accelerator is
//   taken from every GNOME keybinding key that has it too (GNOME_KEYS), so GNOME's Super+A (all apps), Super+S (its
//   quick settings), Super+1…9 (its favourites) and Alt/Super+Tab (its switcher) do not race WinPoint's: mutter keeps
//   only one binding per accelerator. The user's values are kept in held-restore ({"schema/key": {user, owned}}) and
//   go back when no WinPoint key has the accelerator any more, or when the extension is disabled. The records of
//   WinPoint 1.0.11 and earlier (task-view-restore, logout-restore) are given back first.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const TASK_MANAGER = 'io.github.win11shell.TaskManager.desktop';
const MODES = Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW;
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const strings = value => Array.isArray(value) && value.length <= 100 &&
    value.every(item => typeof item === 'string' && item.length <= 2048);
// i18n: pairs (tools/i18n/check_pairs.py): texts in Win11's language (contracts C1, C3).
const TEXT = {
    product: {nl: 'Win11 voor GNOME', en: 'Win11 for GNOME'},
    taskManagerMissing: {nl: 'Taakbeheer is nog niet geïnstalleerd.', en: 'Task Manager isn’t installed yet.'},
};
// The GNOME schemas whose keybindings WinPoint's accelerators are taken from (GNOME Settings' keyboard shortcuts).
const GNOME_KEYS = [
    'org.gnome.desktop.wm.keybindings',
    'org.gnome.shell.keybindings',
    'org.gnome.mutter.keybindings',
    'org.gnome.mutter.wayland.keybindings',
    'org.gnome.settings-daemon.plugins.media-keys',
];
// The Windows shortcuts the panel (panelBridge.js windowsShortcut) or this file carry out: (schema key, action).
const WINDOWS = [
    ['open-explorer', 'explorer'],
    ['open-settings', 'settings'],
    ['open-search', 'search'],
    ['open-run', 'run'],
    ['quick-settings', 'quick'],
    ['notifications', 'notifications'],
    ['quick-link', 'winx'],
    ['toggle-desktop', 'desktop'],
    ['snip', 'snip'],
    ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map(n => [`taskbar-${n}`, `app-${n}`]),
];
const DESKTOPS = [['desktop-new', 'new'], ['desktop-prev', 'prev'], ['desktop-next', 'next'],
    ['desktop-close', 'close']];
const MODIFIERS = {
    shift: 'shift', control: 'control', ctrl: 'control', primary: 'control', alt: 'alt', mod1: 'alt',
    super: 'super', mod4: 'super', hyper: 'hyper', meta: 'meta',
};

/**
 * An accelerator as GNOME compares them (host shortcuts.rs parse_accel): its modifiers in any spelling (<Primary> =
 * <Control>, <Mod1> = <Alt>, <Mod4> = <Super>) and its key in any case. null for anything else.
 */
export function accelId(value) {
    if (typeof value !== 'string' || !value || value.length > 128) return null;
    const mods = new Set();
    let rest = value;
    while (rest.startsWith('<')) {
        const end = rest.indexOf('>');
        const mod = end > 0 ? MODIFIERS[rest.slice(1, end).toLowerCase()] : undefined;
        if (!mod) return null;
        mods.add(mod);
        rest = rest.slice(end + 1);
    }
    if (!rest || rest.includes('<') || rest.includes('>')) return null;
    const key = rest.toLowerCase();
    // the two spellings of the same keysym (xkb's Prior, GTK's Page_Up), as the host compares them
    const alias = {prior: 'page_up', next: 'page_down', kp_prior: 'kp_page_up', kp_next: 'kp_page_down'};
    return `${[...mods].sort().join('+')}|${alias[key] ?? key}`;
}

/**
 * What one GNOME key should have while WinPoint holds `held` (a Set of accelIds). `current` is the key's value,
 * `user` its user value (null: the default), `record` the key's held-restore entry ({user, owned}) if any and
 * `fallback` the key's default. Returns {write, reset, record}: the value to write (null: none), whether to reset the
 * key instead, and the entry to keep (null: none).
 */
export function holdPlan(current, user, record, fallback, held) {
    // Taken before and unchanged since: start again from the user's value (or the default), so an accelerator that
    // WinPoint no longer holds goes back. Changed since (GNOME Settings, dconf): the new value is the user's.
    const taken = Boolean(record) && same(current, record.owned);
    const base = taken ? (record.user ?? fallback) : current;
    const owned = base.filter(value => !held.has(accelId(value)));
    if (same(owned, base)) {
        if (!taken) return {write: null, reset: false, record: null};
        return {write: record.user === null ? null : record.user, reset: record.user === null, record: null};
    }
    return {
        write: same(owned, current) ? null : owned,
        reset: false,
        record: {user: taken ? record.user : user, owned},
    };
}

/** start.windowsKey from the text of Win11's settings.json: only an explicit false turns the Windows key off. */
export function windowsKeyOpensStart(text) {
    try {
        return JSON.parse(text)?.start?.windowsKey !== false;
    } catch {
        return true;
    }
}

function readWindowsKey() {
    try {
        const path = GLib.build_filenamev([GLib.get_user_config_dir(), 'winp-gnome', 'settings.json']);
        const [ok, bytes] = Gio.File.new_for_path(path).load_contents(null);
        return ok ? windowsKeyOpensStart(new TextDecoder().decode(bytes)) : true;
    } catch {
        return true;
    }
}

export class ShortcutBridge {
    constructor(extension, toggleStart, openTaskView = () => {}, language = () => 'nl', onWorkspace = () => {},
        windowsShortcut = () => {}) {
        this._settings = extension.getSettings('org.gnome.shell.extensions.win11-gnome');
        this._language = language;
        this._toggleStart = toggleStart;
        this._openTaskView = openTaskView;
        this._onWorkspace = onWorkspace;
        this._windowsShortcut = windowsShortcut;
        this._bound = [];
        this._gnome = new Map();
        for (const id of GNOME_KEYS) {
            const schema = Gio.SettingsSchemaSource.get_default()?.lookup(id, true);
            if (schema) this._gnome.set(id, {settings: new Gio.Settings({settings_schema: schema}), schema, id: 0});
        }
        this._settingsId = 0;
        this._holding = false;
        this._enabled = false;
        this._overlayId = this._originalOverlayId = this._startupId = this._overviewHiddenId = 0;
        this._taskViewHiddenId = 0;
        this._pendingStart = false;
        this._a11y = new Gio.Settings({schema_id: 'org.gnome.desktop.a11y.keyboard'});
    }

    enable() {
        this._enabled = true;
        if (Main.layoutManager._startingUp) {
            this._startupId = Main.layoutManager.connect('startup-complete', () => {
                Main.layoutManager.disconnect(this._startupId);
                this._startupId = 0;
                this._bindOverlay();
            });
        } else {
            this._bindOverlay();
        }
        this._restoreOldRecords();
        const bind = (key, handler) => {
            try {
                if (Main.wm.addKeybinding(key, this._settings, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT, MODES,
                    handler) !== Meta.KeyBindingAction.NONE) {
                    this._bound.push(key);
                    return;
                }
            } catch { /* Schema compiled without the key (tests, a partial update): GNOME keeps its own. */ }
            console.warn(`Win11 shortcut ${key} could not be registered.`);
        };
        bind('task-manager', () => this._openTaskManager());
        bind('task-view', () => this._requestTaskView());
        for (const [key, action] of DESKTOPS)
            bind(key, () => { if (this._isUserSession()) this._onWorkspace(action); });
        for (const [key, action] of WINDOWS)
            bind(key, () => this._runWindows(action));
        for (const [id, entry] of this._gnome)
            entry.id = entry.settings.connect('changed', (_settings, key) => this._hold(id, key));
        this._settingsId = this._settings.connect('changed', (_settings, key) => {
            if (this._bound.includes(key)) this._holdAll();
        });
        this._holdAll();
    }

    /** Every accelerator of the registered WinPoint keys, as accelIds. */
    _held() {
        const held = new Set();
        for (const key of this._bound)
            for (const value of this._settings.get_strv(key)) held.add(accelId(value));
        held.delete(null);
        return held;
    }

    _savedHeld() {
        try {
            const value = JSON.parse(this._settings.get_string('held-restore'));
            if (value && typeof value === 'object' && !Array.isArray(value))
                return Object.fromEntries(Object.entries(value).filter(([key, entry]) =>
                    this._gnomeKey(key) && entry && strings(entry.owned) &&
                    (entry.user === null || strings(entry.user))));
        } catch { /* Nothing held yet. */ }
        return {};
    }

    _saveHeld(value) {
        if (!Object.keys(value).length) { this._settings.reset('held-restore'); return true; }
        return this._settings.set_string('held-restore', JSON.stringify(value));
    }

    /** "schema/key" of a GNOME keybinding (a string list) WinPoint may take from: [settings, key], else null. */
    _gnomeKey(name) {
        const at = name.lastIndexOf('/');
        const entry = this._gnome.get(name.slice(0, at));
        const key = name.slice(at + 1);
        if (!entry || !entry.schema.has_key(key) ||
            entry.schema.get_key(key).get_value_type().dup_string() !== 'as') return null;
        return [entry.settings, key];
    }

    _holdAll() {
        if (!this._enabled) return;
        const held = this._held();
        for (const [id, entry] of this._gnome)
            for (const key of entry.schema.list_keys()) this._hold(id, key, held);
    }

    /** Take WinPoint's accelerators from one GNOME key, or give them back (holdPlan). */
    _hold(id, key, held = this._held()) {
        if (!this._enabled || this._holding) return;
        const name = `${id}/${key}`;
        const target = this._gnomeKey(name);
        if (!target) return;
        const [settings] = target;
        const saved = this._savedHeld();
        const plan = holdPlan(settings.get_strv(key), settings.get_user_value(key)?.deep_unpack() ?? null,
            saved[name], settings.get_default_value(key)?.deep_unpack() ?? [], held);
        this._holding = true;
        try {
            if (plan.record) {
                if (!same(saved[name], plan.record)) {
                    saved[name] = plan.record;
                    if (!this._saveHeld(saved)) return;
                    // Keep the recovery record on disk before the GNOME key changes.
                    Gio.Settings.sync();
                }
            } else if (saved[name]) {
                delete saved[name];
                this._saveHeld(saved);
            }
            if (plan.reset) settings.reset(key);
            else if (plan.write && !settings.set_strv(key, plan.write) && plan.record) {
                delete saved[name];
                this._saveHeld(saved);
            }
        } finally {
            this._holding = false;
        }
    }

    /** Give every GNOME key its value back, where it still has what WinPoint left it (uninstall.py does the same). */
    _releaseAll() {
        this._holding = true;
        try {
            for (const [name, record] of Object.entries(this._savedHeld())) {
                const [settings, key] = this._gnomeKey(name);
                if (!same(settings.get_strv(key), record.owned)) continue;
                if (record.user === null) settings.reset(key);
                else settings.set_strv(key, record.user);
            }
            this._settings.reset('held-restore');
        } finally {
            this._holding = false;
        }
    }

    /** WinPoint 1.0.11 and earlier kept Alt+Tab's and Ctrl+Alt+Delete's keys apart: give those back once. */
    _restoreOldRecords() {
        const put = (settings, key, record) => {
            if (!record || !strings(record.owned) || !(record.user === null || strings(record.user))) return;
            if (!same(settings.get_strv(key), record.owned)) return;
            if (record.user === null) settings.reset(key);
            else settings.set_strv(key, record.user);
        };
        const read = key => {
            try { return JSON.parse(this._settings.get_string(key)); } catch { return null; }
        };
        const wm = this._gnome.get('org.gnome.desktop.wm.keybindings');
        const taskView = read('task-view-restore');
        if (wm && taskView && typeof taskView === 'object' && !Array.isArray(taskView)) {
            for (const [key, record] of Object.entries(taskView))
                if (this._gnomeKey(`org.gnome.desktop.wm.keybindings/${key}`)) put(wm.settings, key, record);
        }
        const media = this._gnome.get('org.gnome.settings-daemon.plugins.media-keys');
        if (media) put(media.settings, 'logout', read('logout-restore'));
        this._settings.reset('task-view-restore');
        this._settings.reset('logout-restore');
    }

    _requestTaskView() {
        if (!this._isUserSession()) return;
        if (!Main.overview.visible) { this._openTaskView(); return; }
        if (!this._taskViewHiddenId) {
            this._taskViewHiddenId = Main.overview.connect('hidden', () => {
                Main.overview.disconnect(this._taskViewHiddenId);
                this._taskViewHiddenId = 0;
                if (this._isUserSession()) this._openTaskView();
            });
        }
        Main.overview.hide();
    }

    /** Win+Shift+S: GNOME's screenshot UI (an area, as the Snipping Tool); the rest in the panel or panelBridge. */
    _runWindows(action) {
        if (!this._isUserSession()) return;
        if (Main.overview.visible) Main.overview.hide();
        if (action !== 'snip') {
            this._windowsShortcut(action);
            return;
        }
        try {
            Promise.resolve(Main.screenshotUI?.open()).catch(error => console.warn(`Win11 snip: ${error.message}`));
        } catch (error) {
            console.warn(`Win11 snip: ${error.message}`);
        }
    }

    _isUserSession() {
        return this._enabled && Main.sessionMode.hasWindows &&
            !Main.sessionMode.isLocked && !Main.sessionMode.isGreeter && (Main.actionMode & MODES);
    }

    _bindOverlay() {
        if (!this._enabled || this._overlayId) return;
        // GNOME connects this in OverviewControls, which is created during startup.
        // Block only that existing connection and release exactly our block later.
        this._originalOverlayId = GObject.signal_handler_find(global.display, {signalId: 'overlay-key'});
        if (this._originalOverlayId)
            GObject.signal_handler_block(global.display, this._originalOverlayId);
        this._overlayId = global.display.connect('overlay-key', () => {
            if (!this._isUserSession() || this._a11y.get_boolean('stickykeys-enable') || !readWindowsKey()) return;
            if (!Main.overview.visible) {
                this._toggleStart();
                return;
            }
            // Wait until the GNOME overview releases keyboard focus, including when
            // Super is pressed immediately after login. Repeated presses cancel.
            this._pendingStart = !this._pendingStart;
            if (!this._overviewHiddenId) {
                this._overviewHiddenId = Main.overview.connect('hidden', () => {
                    Main.overview.disconnect(this._overviewHiddenId);
                    this._overviewHiddenId = 0;
                    const pending = this._pendingStart;
                    this._pendingStart = false;
                    if (pending && this._isUserSession()) this._toggleStart();
                });
            }
            Main.overview.hide();
        });
    }

    _openTaskManager() {
        if (!this._isUserSession()) return;
        Main.overview.hide();
        const app = Shell.AppSystem.get_default().lookup_app(TASK_MANAGER);
        if (app) app.activate();
        else Main.notify(this._t('product'), this._t('taskManagerMissing'));
    }

    _t(key) {
        const pair = TEXT[key];
        return pair[this._language?.()] ?? pair.nl;
    }

    disable() {
        this._enabled = false;
        if (this._startupId) Main.layoutManager.disconnect(this._startupId);
        if (this._overviewHiddenId) Main.overview.disconnect(this._overviewHiddenId);
        this._startupId = this._overviewHiddenId = 0;
        this._pendingStart = false;
        if (this._taskViewHiddenId) Main.overview.disconnect(this._taskViewHiddenId);
        this._taskViewHiddenId = 0;
        if (this._overlayId) global.display.disconnect(this._overlayId);
        if (this._originalOverlayId && GObject.signal_handler_is_connected(global.display, this._originalOverlayId))
            GObject.signal_handler_unblock(global.display, this._originalOverlayId);
        this._overlayId = this._originalOverlayId = 0;
        for (const key of this._bound) Main.wm.removeKeybinding(key);
        this._bound = [];
        for (const entry of this._gnome.values()) {
            if (entry.id) entry.settings.disconnect(entry.id);
            entry.id = 0;
        }
        if (this._settingsId) this._settings.disconnect(this._settingsId);
        this._settingsId = 0;
        this._releaseAll();
        this._gnome.clear();
        this._settings = this._a11y = this._toggleStart = this._openTaskView = this._onWorkspace = null;
        this._windowsShortcut = this._language = null;
    }
}
