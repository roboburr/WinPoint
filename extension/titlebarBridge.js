// SPDX-License-Identifier: MIT
// Opt-in WinPoint overlay title bar for apps listed in settings.json ("windows.forceTitlebar"), e.g. Wayland GPUI/winit
// clients that expect server-side decorations Mutter does not provide. Never reparents Meta.WindowActor.
import Clutter from 'gi://Clutter';
import Graphene from 'gi://Graphene';
import Meta from 'gi://Meta';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const BAR_HEIGHT = 32;

// i18n: pairs (tools/i18n/check_pairs.py).
const TEXT = {
    minimize: {nl: 'Minimaliseren', en: 'Minimise'},
    maximize: {nl: 'Maximaliseren', en: 'Maximise'},
    restore: {nl: 'Vorig formaat', en: 'Restore'},
    close: {nl: 'Sluiten', en: 'Close'},
};

const stripDesktop = id => id.replace(/\.desktop$/i, '');

/** Normalized lowercase app IDs from settings.windows.forceTitlebar. */
export function forceTitlebarOf(settings) {
    const raw = settings?.windows?.forceTitlebar;
    const out = new Set();
    if (!Array.isArray(raw)) return out;
    for (const item of raw) {
        if (typeof item !== 'string') continue;
        const trimmed = item.trim().toLowerCase();
        if (trimmed) out.add(trimmed);
    }
    return out;
}

/** Whether a window matches any desktop ID in `wanted` (case-insensitive exact match, or bare ID for wmClass/gtkAppId). */
export function titlebarMatches(wanted, appId, gtkAppId, wmClass) {
    if (!wanted || wanted.size === 0) return false;
    if (typeof appId === 'string') {
        const key = appId.trim().toLowerCase();
        if (key && wanted.has(key)) return true;
    }
    for (const candidate of [gtkAppId, wmClass]) {
        if (typeof candidate !== 'string') continue;
        const key = candidate.trim().toLowerCase();
        if (!key) continue;
        if (wanted.has(key) || wanted.has(`${stripDesktop(key)}.desktop`)) return true;
    }
    return false;
}

/** Stage geometry for an overlay title bar attached to `rect`. Sits above non-maximized windows so it never covers
 * client content, and flush at the top edge when maximized or vertically maximized. */
export function titlebarGeometry(rect, workArea, barHeight, flushTop) {
    const height = Math.max(1, Math.round(barHeight));
    const width = Math.max(0, Math.round(rect.width));
    if (!flushTop) {
        return {x: Math.round(rect.x), y: Math.round(rect.y - height), width, height: height + 1, flat: false};
    }
    return {x: Math.round(rect.x), y: Math.round(Math.max(rect.y, workArea.y)), width, height, flat: true};
}

function isLightTheme(settings) {
    return settings?.theme?.mode === 'light';
}

export class TitlebarOverlay {
    constructor(getLanguage = () => 'nl') {
        this._getLanguage = getLanguage;
        this._enabled = false;
        this._wanted = new Set();
        this._light = false;
        this._windows = new Map();
        this._grabbing = new Set();
        this._signals = [];
        this._tracker = null;
    }

    _t(key) {
        const lang = this._getLanguage() === 'en' ? 'en' : 'nl';
        return TEXT[key][lang];
    }

    enable(settings) {
        if (this._enabled) return;
        this._enabled = true;
        this._wanted = forceTitlebarOf(settings);
        this._light = isLightTheme(settings);
        this._tracker = Shell.WindowTracker.get_default();
        const on = (obj, sig, fn) => this._signals.push([obj, obj.connect(sig, fn)]);
        on(global.display, 'window-created', (_display, window) => this._watch(window));
        on(global.display, 'restacked', () => this._restackAll());
        on(global.display, 'notify::focus-window', () => this._syncFocus());
        on(global.display, 'in-fullscreen-changed', () => this._syncAll());
        on(global.display, 'grab-op-begin', (_display, window) => {
            if (!window) return;
            this._grabbing.add(window);
            const entry = this._windows.get(window);
            if (entry) entry.lastClampedFromY = null;
        });
        on(global.display, 'grab-op-end', (_display, window) => {
            if (!window) return;
            this._grabbing.delete(window);
            this._sync(window);
        });
        on(global.workspace_manager, 'active-workspace-changed', () => this._syncAll());
        on(Main.layoutManager, 'monitors-changed', () => this._syncAll());
        on(Main.overview, 'showing', () => this._syncAll());
        on(Main.overview, 'hidden', () => this._syncAll());
        on(St.ThemeContext.get_for_stage(global.stage), 'notify::scale-factor', () => this._syncAll());
        on(this._tracker, 'tracked-windows-changed', () => this._syncAll());
        for (const window of global.display.list_all_windows()) this._watch(window);
    }

    set(settings) {
        if (!this._enabled) return;
        this._wanted = forceTitlebarOf(settings);
        this._light = isLightTheme(settings);
        this._syncAll();
    }

    relabel() {
        if (!this._enabled) return;
        for (const [window, entry] of this._windows) {
            if (!entry.bar) continue;
            entry.minBtn.accessible_name = this._t('minimize');
            entry.closeBtn.accessible_name = this._t('close');
            entry.maxBtn.accessible_name = window.is_maximized() ? this._t('restore') : this._t('maximize');
        }
    }

    _windowApp(window) {
        try {
            return this._tracker?.get_window_app(window) ?? null;
        } catch {
            return null;
        }
    }

    _qualifies(window) {
        if (!window || this._wanted.size === 0) return false;
        if (window.get_window_type() !== Meta.WindowType.NORMAL || window.is_override_redirect()) return false;
        const app = this._windowApp(window);
        const appId = app?.get_id?.() ?? null;
        const gtkAppId = typeof window.get_gtk_application_id === 'function' ? window.get_gtk_application_id() : null;
        const wmClass = window.get_wm_class();
        return titlebarMatches(this._wanted, appId, gtkAppId, wmClass);
    }

    _watch(window) {
        if (!window || !this._enabled || this._windows.has(window)) return;
        const entry = {
            signals: [],
            actor: null,
            actorSignals: [],
            bar: null,
            iconBin: null,
            titleLabel: null,
            minBtn: null,
            maxBtn: null,
            maxIcon: null,
            closeBtn: null,
            appId: null,
            clamping: false,
            lastClampedFromY: null,
        };
        this._windows.set(window, entry);
        const on = (sig, fn) => entry.signals.push(window.connect(sig, fn));
        on('notify::title', () => this._syncTitle(window, entry));
        on('notify::wm-class', () => this._sync(window));
        on('notify::gtk-application-id', () => this._sync(window));
        on('notify::minimized', () => this._sync(window));
        on('notify::fullscreen', () => this._sync(window));
        on('notify::maximized-horizontally', () => this._sync(window));
        on('notify::maximized-vertically', () => this._sync(window));
        on('position-changed', () => this._syncGeometry(window, entry));
        on('size-changed', () => this._syncGeometry(window, entry));
        on('workspace-changed', () => this._sync(window));
        on('shown', () => this._sync(window));
        on('unmanaged', () => this._unwatch(window));
        this._sync(window);
    }

    _attachActor(window, entry, actor) {
        if (entry.actor === actor) return;
        this._detachActor(entry);
        if (!actor) return;
        entry.actor = actor;
        entry.actorSignals.push(actor.connect('notify::mapped', () => this._sync(window)));
        entry.actorSignals.push(actor.connect('notify::visible', () => this._sync(window)));
        entry.actorSignals.push(actor.connect('destroy', () => {
            this._detachActor(entry);
            this._destroyBar(entry);
        }));
    }

    _detachActor(entry) {
        if (entry.actor) {
            for (const id of entry.actorSignals) {
                try { entry.actor.disconnect(id); } catch { /* actor may already be disposed */ }
            }
        }
        entry.actor = null;
        entry.actorSignals = [];
    }

    _createBar(window, entry) {
        const bar = new St.BoxLayout({
            style_class: 'win11-titlebar',
            reactive: true,
            orientation: Clutter.Orientation.HORIZONTAL,
            visible: false,
        });
        const drag = new St.BoxLayout({
            style_class: 'win11-titlebar-drag',
            reactive: true,
            x_expand: true,
            y_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const iconBin = new St.Bin({
            style_class: 'win11-titlebar-icon',
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const titleLabel = new St.Label({
            style_class: 'win11-titlebar-title',
            reactive: false,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        titleLabel.clutter_text.set_ellipsize(Pango.EllipsizeMode.END);
        drag.add_child(iconBin);
        drag.add_child(titleLabel);
        let lastClickTime = 0, lastClickX = 0, lastClickY = 0;
        drag.connect('button-press-event', (_actor, event) => {
            if (event.get_button() !== 1) return Clutter.EVENT_PROPAGATE;
            const time = event.get_time();
            const [x, y] = event.get_coords();
            window.activate(time);
            const isDouble = lastClickTime > 0 && time - lastClickTime >= 0 && time - lastClickTime <= 400 &&
                Math.hypot(x - lastClickX, y - lastClickY) <= 6;
            if (isDouble && window.can_maximize()) {
                lastClickTime = 0;
                if (window.is_maximized()) window.unmaximize();
                else window.maximize();
                return Clutter.EVENT_STOP;
            }
            lastClickTime = time;
            lastClickX = x;
            lastClickY = y;
            if (Main.modalCount > 0 || !window.allows_move()) return Clutter.EVENT_PROPAGATE;
            const backend = global.stage.get_context().get_backend();
            const sprite = backend.get_sprite(global.stage, event);
            if (!sprite) return Clutter.EVENT_PROPAGATE;
            window.begin_grab_op(Meta.GrabOp.MOVING, sprite, time, new Graphene.Point({x, y}));
            return Clutter.EVENT_STOP;
        });

        const buttons = new St.BoxLayout({
            style_class: 'win11-titlebar-buttons',
            reactive: false,
            x_expand: false,
            y_expand: true,
        });
        const makeButton = (iconName, extraClass, labelKey, onClick) => {
            const icon = new St.Icon({icon_name: iconName, icon_size: 12});
            const btn = new St.Button({
                style_class: extraClass ? `win11-titlebar-btn ${extraClass}` : 'win11-titlebar-btn',
                reactive: true,
                can_focus: false,
                accessible_name: this._t(labelKey),
                y_expand: true,
                child: icon,
            });
            btn.connect('clicked', onClick);
            buttons.add_child(btn);
            return [btn, icon];
        };
        const [minBtn] = makeButton('window-minimize-symbolic', '', 'minimize', () => {
            if (window.can_minimize()) window.minimize();
        });
        const [maxBtn, maxIcon] = makeButton('window-maximize-symbolic', '', 'maximize', () => {
            if (!window.can_maximize()) return;
            if (window.is_maximized()) window.unmaximize();
            else window.maximize();
        });
        const [closeBtn] = makeButton('window-close-symbolic', 'close', 'close', () => {
            if (window.can_close()) window.delete(global.get_current_time());
        });

        bar.add_child(drag);
        bar.add_child(buttons);
        entry.bar = bar;
        entry.iconBin = iconBin;
        entry.titleLabel = titleLabel;
        entry.minBtn = minBtn;
        entry.maxBtn = maxBtn;
        entry.maxIcon = maxIcon;
        entry.closeBtn = closeBtn;
        entry.appId = null;
    }

    _destroyBar(entry) {
        if (!entry.bar) return;
        const bar = entry.bar;
        entry.bar = entry.iconBin = entry.titleLabel = null;
        entry.minBtn = entry.maxBtn = entry.maxIcon = entry.closeBtn = null;
        entry.appId = null;
        const parent = bar.get_parent();
        if (parent) parent.remove_child(bar);
        bar.destroy();
    }

    _syncTheme(window, entry) {
        if (!entry.bar) return;
        if (this._light) entry.bar.add_style_class_name('light');
        else entry.bar.remove_style_class_name('light');
        if (global.display.focus_window === window) entry.bar.remove_style_class_name('unfocused');
        else entry.bar.add_style_class_name('unfocused');
    }

    _syncTitle(window, entry) {
        if (!entry.bar) return;
        const app = this._windowApp(window);
        const appId = app?.get_id?.() ?? '';
        if (entry.appId !== appId) {
            entry.appId = appId;
            const icon = app?.create_icon_texture?.(16) ?? null;
            entry.iconBin.set_child(icon);
            entry.iconBin.visible = Boolean(icon);
        }
        entry.titleLabel.text = window.get_title() || app?.get_name?.() || '';
    }

    _syncButtons(window, entry) {
        if (!entry.bar) return;
        entry.minBtn.visible = window.can_minimize();
        entry.maxBtn.visible = window.can_maximize();
        entry.closeBtn.visible = window.can_close();
        const max = window.is_maximized();
        entry.maxIcon.icon_name = max ? 'window-restore-symbolic' : 'window-maximize-symbolic';
        entry.maxBtn.accessible_name = this._t(max ? 'restore' : 'maximize');
    }

    _restack(entry) {
        if (!entry.bar || !entry.actor) return;
        const parent = entry.actor.get_parent();
        if (!parent) {
            entry.bar.hide();
            return;
        }
        if (entry.bar.get_parent() !== parent) {
            entry.bar.get_parent()?.remove_child(entry.bar);
            parent.add_child(entry.bar);
        }
        if (entry.bar.get_previous_sibling() !== entry.actor) {
            parent.set_child_above_sibling(entry.bar, entry.actor);
        }
    }

    _shouldShow(window, entry) {
        if (!entry.bar || !entry.actor) return false;
        if (Main.overview.visible || window.minimized || window.is_fullscreen()) return false;
        if (!entry.actor.mapped || !entry.actor.visible) return false;
        const activeWs = global.workspace_manager.get_active_workspace();
        return window.located_on_workspace(activeWs);
    }

    _syncGeometry(window, entry) {
        if (!entry.bar) return;
        if (!this._shouldShow(window, entry)) {
            entry.bar.hide();
            return;
        }
        const monitor = window.get_monitor();
        if (monitor < 0) {
            entry.bar.hide();
            return;
        }
        let rect = window.get_frame_rect();
        if (rect.width <= 0 || rect.height <= 0) {
            entry.bar.hide();
            return;
        }
        const workArea = Main.layoutManager.getWorkAreaForMonitor(monitor);
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const barHeight = Math.max(1, Math.round(BAR_HEIGHT * scale));
        const flushTop = window.is_maximized() || Boolean(window.maximized_vertically);
        if (!flushTop && rect.y >= workArea.y + barHeight - 0.5) {
            entry.lastClampedFromY = null;
        } else if (!flushTop && !this._grabbing.has(window) && !entry.clamping &&
            entry.lastClampedFromY !== Math.round(rect.y) && window.allows_move()) {
            const targetY = Math.round(workArea.y + barHeight);
            const maxClientHeight = Math.round(workArea.height - barHeight);
            entry.clamping = true;
            entry.lastClampedFromY = Math.round(rect.y);
            try {
                if (maxClientHeight > 0 && rect.height > maxClientHeight && window.allows_resize()) {
                    window.move_resize_frame(true, Math.round(rect.x), targetY, Math.round(rect.width), maxClientHeight);
                } else {
                    window.move_frame(true, Math.round(rect.x), targetY);
                }
            } finally {
                entry.clamping = false;
            }
            const updated = window.get_frame_rect();
            if (updated.width > 0 && updated.height > 0) rect = updated;
        }
        const geo = titlebarGeometry(rect, workArea, barHeight, flushTop);
        if (geo.flat) entry.bar.add_style_class_name('flat');
        else entry.bar.remove_style_class_name('flat');
        entry.bar.set_position(geo.x, geo.y);
        entry.bar.set_size(geo.width, geo.height);
        this._restack(entry);
        entry.bar.show();
    }

    _sync(window) {
        const entry = this._windows.get(window);
        if (!entry || !this._enabled) return;
        if (!this._qualifies(window)) {
            this._detachActor(entry);
            this._destroyBar(entry);
            return;
        }
        const actor = window.get_compositor_private();
        if (!actor) {
            this._detachActor(entry);
            this._destroyBar(entry);
            return;
        }
        this._attachActor(window, entry, actor);
        if (!entry.bar) this._createBar(window, entry);
        this._syncTheme(window, entry);
        this._syncTitle(window, entry);
        this._syncButtons(window, entry);
        this._syncGeometry(window, entry);
    }

    _syncAll() {
        for (const window of [...this._windows.keys()]) this._sync(window);
    }

    _syncFocus() {
        for (const [window, entry] of this._windows) this._syncTheme(window, entry);
    }

    _restackAll() {
        for (const [window, entry] of this._windows) {
            if (entry.bar && this._shouldShow(window, entry)) this._restack(entry);
        }
    }

    _unwatch(window) {
        const entry = this._windows.get(window);
        if (!entry) return;
        for (const id of entry.signals) {
            try { window.disconnect(id); } catch { /* window may already be disposed */ }
        }
        this._detachActor(entry);
        this._destroyBar(entry);
        this._grabbing.delete(window);
        this._windows.delete(window);
    }

    disable() {
        if (!this._enabled) return;
        this._enabled = false;
        this._grabbing.clear();
        for (const window of [...this._windows.keys()]) this._unwatch(window);
        for (const [obj, id] of this._signals) {
            try { obj.disconnect(id); } catch { /* source may already be disposed */ }
        }
        this._signals = [];
        this._tracker = null;
        this._wanted = new Set();
    }
}
