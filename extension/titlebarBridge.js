// SPDX-License-Identifier: MIT
// WinPoint overlay title bar for apps that need window controls, with shared per-app preferences.
// Mutter already provides its own decorations where applicable. Never reparents Meta.WindowActor.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Graphene from 'gi://Graphene';
import Meta from 'gi://Meta';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const BAR_HEIGHT = 32;
const RESIZE_EDGE = 4;
const RESIZE_CORNER = 10;
const ANIM_TRANSITIONS = ['scale-x', 'scale-y', 'translation-x', 'translation-y', 'translation-z', 'rotation-angle-z', 'opacity', 'x', 'y'];

// i18n: pairs (tools/i18n/check_pairs.py).
const TEXT = {
    minimize: {nl: 'Minimaliseren', en: 'Minimise'},
    maximize: {nl: 'Maximaliseren', en: 'Maximise'},
    restore: {nl: 'Vorig formaat', en: 'Restore'},
    close: {nl: 'Sluiten', en: 'Close'},
};

const stripDesktop = id => id.replace(/\.desktop$/i, '');
const normalizedAppId = id => typeof id === 'string' ? stripDesktop(id.trim().toLowerCase()) : '';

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
    for (const candidate of [appId, gtkAppId, wmClass]) {
        const key = normalizedAppId(candidate);
        if (!key) continue;
        if (wanted.has(key) || wanted.has(`${key}.desktop`)) return true;
    }
    return false;
}

/** Shared policy with Hyprland. An explicit Auto choice also overrides an older force/hide entry. */
export function titlebarPolicyOf(settings) {
    const windows = settings?.windows;
    const overrides = new Map();
    const raw = windows?.titlebarOverrides;
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
        for (const [id, mode] of Object.entries(raw)) {
            const key = normalizedAppId(id);
            if (key && ['auto', 'always', 'never'].includes(mode)) overrides.set(key, mode);
        }
    }
    const normalizeList = list => new Set(Array.isArray(list) ? list.map(normalizedAppId).filter(Boolean) : []);
    return {
        overrides,
        wanted: new Set([...forceTitlebarOf(settings)].map(normalizedAppId)),
        hidden: normalizeList(windows?.hideTitlebarHyprland),
    };
}

export function titlebarModeOf(policy, ...ids) {
    const keys = ids.map(normalizedAppId).filter(Boolean);
    for (const key of keys) {
        const mode = policy.overrides.get(key);
        if (mode) return mode;
    }
    if (titlebarMatches(policy.hidden, ...ids)) return 'never';
    if (titlebarMatches(policy.wanted, ...ids)) return 'always';
    return 'auto';
}

/** Stage geometry for an overlay title bar attached to `rect`. Sits above the window whenever `above` is true
 * (normal and pseudo-maximized windows), and overlays the top edge only as a fallback when Mutter keeps a window
 * maximized or vertically maximized. */
export function titlebarGeometry(rect, workArea, barHeight, flat, above = !flat) {
    const height = Math.max(1, Math.round(barHeight));
    const width = Math.max(0, Math.round(rect.width));
    if (above) {
        return {x: Math.round(rect.x), y: Math.round(rect.y - height), width, height: height + 1, flat};
    }
    return {x: Math.round(rect.x), y: Math.round(Math.max(rect.y, workArea.y)), width, height, flat: true};
}

/** Target frame rect for a window with an external overlay bar of `barHeight` filling `workArea` (full or vertical). */
export function pseudoMaxRect(rect, workArea, barHeight, mode) {
    const h = Math.max(1, Math.round(barHeight));
    const y = Math.round(workArea.y + h);
    const height = Math.max(1, Math.round(workArea.height - h));
    if (mode === 'vertical') {
        return {x: Math.round(rect.x), y, width: Math.max(1, Math.round(rect.width)), height};
    }
    return {x: Math.round(workArea.x), y, width: Math.max(1, Math.round(workArea.width)), height};
}

/** Whether two frame rects match within 4 px on every edge. */
export function rectsClose(a, b) {
    if (!a || !b) return false;
    return Math.abs(a.x - b.x) <= 4 && Math.abs(a.y - b.y) <= 4 &&
        Math.abs(a.width - b.width) <= 4 && Math.abs(a.height - b.height) <= 4;
}

/** Clamp a saved normal frame rect into `workArea` below `barHeight` (or fall back to a centered 65% x 70% rect). */
export function restoreRectFor(saved, workArea, barHeight) {
    const h = Math.max(1, Math.round(barHeight));
    if (!workArea) return saved ? {...saved} : null;
    const isNearlyFull = saved && saved.width >= workArea.width - 24 && saved.height >= workArea.height - h - 24;
    if (!saved || saved.width <= 0 || saved.height <= 0 || isNearlyFull) {
        const width = Math.max(400, Math.round(workArea.width * 0.65));
        const height = Math.max(300, Math.round((workArea.height - h) * 0.7));
        return {
            x: Math.round(workArea.x + (workArea.width - width) / 2),
            y: Math.round(workArea.y + h + Math.max(0, (workArea.height - h - height) / 2)),
            width,
            height,
        };
    }
    const width = Math.min(saved.width, workArea.width);
    const height = Math.min(saved.height, Math.max(1, workArea.height - h));
    const x = Math.min(Math.max(saved.x, workArea.x), workArea.x + workArea.width - width);
    const y = Math.min(Math.max(saved.y, workArea.y + h),
        workArea.y + Math.max(h, workArea.height - height));
    return {x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height)};
}

/** Position a restored frame rect directly under the cursor when dragging away from maximized / snapped state. */
export function pullRestoreRect(saved, workArea, barHeight, curX, curY, ratio, grabOffY) {
    const base = restoreRectFor(saved, workArea, barHeight);
    if (!base) return null;
    const h = Math.max(1, Math.round(barHeight));
    const clampedRatio = Math.min(0.85, Math.max(0.15, ratio));
    const maxOffset = Math.max(40, base.width - 160);
    const offsetX = Math.min(maxOffset, Math.round(clampedRatio * base.width));
    const x = Math.round(curX - offsetX);
    const offY = Math.min(h, Math.max(0, grabOffY));
    const y = Math.round(Math.max(workArea ? workArea.y + h : curY + h - offY, curY + h - offY));
    return {x, y, width: base.width, height: base.height};
}

/** Edge snap target when a manual title bar drag is released at a monitor work area edge. */
export function edgeSnapMode(cx, cy, workArea) {
    if (!workArea) return null;
    if (cy <= workArea.y + 4) return 'both';
    if (cx <= workArea.x + 4) return 'left';
    if (cx >= workArea.x + workArea.width - 4) return 'right';
    return null;
}

/** Whether a settled frame rect is a slightly client-rounded version of a pseudo-max target rect. */
export function pseudoMaxRoundedMatch(rect, target) {
    if (!rect || !target) return false;
    return Math.abs(rect.x - target.x) <= 4 && Math.abs(rect.y - target.y) <= 4 &&
        rect.width >= target.width - 24 && rect.width <= target.width + 4 &&
        rect.height >= target.height - 24 && rect.height <= target.height + 4;
}

/** Edge/corner resize hit test in local coordinates of a non-maximized title bar (`width x height`).
 * Keeps `min`/`max` (`buttonsStartX .. width - corner`) fully clickable by skipping the top resize band over them. */
export function resizeHitTest(localX, localY, width, height, edge, corner, buttonsStartX = width) {
    if (width <= 0 || height <= 0 || localX < 0 || localY < 0 || localX > width || localY > height) return null;
    const top = localY < edge;
    const left = localX < edge;
    const right = localX >= width - edge;
    const overWinButtons = localX >= buttonsStartX && localX < width - edge;
    if (localX < corner && localY < corner && (top || left)) return 'nw';
    if (localX >= width - corner && localY < corner && ((top && localY < Math.min(3, edge)) || right)) return 'ne';
    if (top && !overWinButtons) return 'n';
    if (left) return 'w';
    if (right) return 'e';
    return null;
}

/** Geometry for an overlay title bar following an animating window actor. Scales any buffer shadow margin
 * proportionally and clamps top to `workArea.y` so snapping/maximizing glides flush into place. */
export function animatedBarGeometry(ax, ay, aw, ah, frameRect, bufRect, workArea, barHeight, flat) {
    const h = Math.max(1, Math.round(barHeight));
    const sx = bufRect && bufRect.width > 0 ? aw / bufRect.width : 1;
    const sy = bufRect && bufRect.height > 0 ? ah / bufRect.height : 1;
    const hasMargin = Boolean(bufRect && bufRect.width > 0 && bufRect.height > 0 &&
        frameRect && frameRect.width > 0 && frameRect.height > 0 &&
        (Math.abs(bufRect.width - frameRect.width) > 2 || Math.abs(bufRect.height - frameRect.height) > 2));
    const x = hasMargin ? ax + (frameRect.x - bufRect.x) * sx : ax;
    const y = hasMargin ? ay + (frameRect.y - bufRect.y) * sy : ay;
    const width = Math.max(0, Math.round(hasMargin ? frameRect.width * sx : aw));
    const rawY = Math.round(y - h);
    const barY = workArea ? Math.max(Math.round(workArea.y), rawY) : rawY;
    return {x: Math.round(x), y: barY, width, height: h + 1, flat};
}

const RESIZE_MAP = {
    nw: {grabOp: Meta.GrabOp.RESIZING_NW, cursor: Clutter.CursorType.NW_RESIZE},
    ne: {grabOp: Meta.GrabOp.RESIZING_NE, cursor: Clutter.CursorType.NE_RESIZE},
    n: {grabOp: Meta.GrabOp.RESIZING_N, cursor: Clutter.CursorType.N_RESIZE},
    w: {grabOp: Meta.GrabOp.RESIZING_W, cursor: Clutter.CursorType.W_RESIZE},
    e: {grabOp: Meta.GrabOp.RESIZING_E, cursor: Clutter.CursorType.E_RESIZE},
};

/** True when no Mutter window effect is scaling, translating, rotating, fading, or transitioning the actor. */
export function actorIsStable(actor) {
    if (actor.opacity !== 255 ||
        Math.abs(actor.scale_x - 1) > 0.001 ||
        Math.abs(actor.scale_y - 1) > 0.001 ||
        Math.abs(actor.translation_x) > 0.1 ||
        Math.abs(actor.translation_y) > 0.1 ||
        Math.abs(actor.translation_z) > 0.1 ||
        Math.abs(actor.rotation_angle_z) > 0.1) {
        return false;
    }
    if (typeof actor.get_transition === 'function') {
        for (const prop of ANIM_TRANSITIONS) {
            if (actor.get_transition(prop)) return false;
        }
    }
    return true;
}

/** True when the actor's transformed bounds match the window's frame rect or buffer rect (within 4 px). */
export function actorMatchesBounds(ax, ay, aw, ah, frameRect, bufRect, checkPosition = true) {
    const near = (a, b) => Math.abs(a - b) <= 4;
    const matches = rect => Boolean(rect && rect.width > 0 && rect.height > 0 &&
        near(aw, rect.width) && near(ah, rect.height) &&
        (!checkPosition || (near(ax, rect.x) && near(ay, rect.y))));
    return matches(frameRect) || matches(bufRect);
}

function isLightTheme(settings) {
    return settings?.theme?.mode === 'light';
}

export class TitlebarOverlay {
    constructor(getLanguage = () => 'nl') {
        this._getLanguage = getLanguage;
        this._enabled = false;
        this._policy = titlebarPolicyOf(null);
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
        this._policy = titlebarPolicyOf(settings);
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
        for (const sig of ['minimize', 'unminimize', 'map', 'size-change']) {
            on(global.window_manager, sig, (_wm, actor) => this._onActorEvent(actor, true));
        }
        for (const sig of ['size-changed', 'kill-window-effects']) {
            on(global.window_manager, sig, (_wm, actor) => this._onActorEvent(actor, false));
        }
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
        this._policy = titlebarPolicyOf(settings);
        this._light = isLightTheme(settings);
        this._syncAll();
    }

    relabel() {
        if (!this._enabled) return;
        for (const [window, entry] of this._windows) {
            if (!entry.bar) continue;
            entry.minBtn.accessible_name = this._t('minimize');
            entry.closeBtn.accessible_name = this._t('close');
            entry.maxBtn.accessible_name = this._isMaximized(window, entry) ? this._t('restore') : this._t('maximize');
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
        if (!window) return false;
        if (window.get_window_type() !== Meta.WindowType.NORMAL || window.is_override_redirect()) return false;
        const app = this._windowApp(window);
        const appId = app?.get_id?.() ?? null;
        const gtkAppId = typeof window.get_gtk_application_id === 'function' ? window.get_gtk_application_id() : null;
        const wmClass = window.get_wm_class();
        const ids = [appId, gtkAppId, wmClass];
        if (ids.some(id => normalizedAppId(id).startsWith('io.github.win11shell.'))) return false;
        const mode = titlebarModeOf(this._policy, ...ids);
        if (mode !== 'auto') return mode === 'always';
        // Mutter provides server-side decorations itself. For Wayland clients there is no reliable
        // indication that a client-rendered surface lacks caption buttons. Gliff explicitly disables
        // them in its own header and expects the window manager to provide the controls.
        return window.get_client_type?.() === Meta.WindowClientType.WAYLAND &&
            ids.some(id => normalizedAppId(id) === 'gliff');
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
            cursorActor: null,
            clamping: false,
            lastClampedFromY: null,
            recheckId: 0,
            recheckCount: 0,
            pseudoMax: null,
            pseudoMaxTarget: null,
            pseudoMaxId: 0,
            pseudoMaxRetryId: 0,
            pseudoMaxUntil: 0,
            pseudoMaxAttempts: 0,
            pseudoMaxBlocked: false,
            lastNormalRect: null,
            pull: null,
            animating: false,
            animUntil: 0,
            buttons: null,
        };
        this._windows.set(window, entry);
        const on = (sig, fn) => entry.signals.push(window.connect(sig, fn));
        on('notify::title', () => this._syncTitle(window, entry));
        on('notify::wm-class', () => this._sync(window));
        on('notify::gtk-application-id', () => this._sync(window));
        on('notify::minimized', () => this._sync(window));
        on('notify::fullscreen', () => this._sync(window));
        on('notify::maximized-horizontally', () => this._onMaximizeChanged(window, entry));
        on('notify::maximized-vertically', () => this._onMaximizeChanged(window, entry));
        on('position-changed', () => this._syncGeometry(window, entry));
        on('size-changed', () => this._syncGeometry(window, entry));
        on('workspace-changed', () => this._sync(window));
        on('shown', () => this._sync(window));
        on('unmanaged', () => this._unwatch(window));
        this._sync(window);
    }

    _attachActor(window, entry, actor) {
        if (entry.actor === actor) return;
        this._detachActor(entry, window);
        if (!actor) return;
        entry.actor = actor;
        entry.actorSignals.push(actor.connect('notify::mapped', () => this._sync(window)));
        entry.actorSignals.push(actor.connect('notify::visible', () => this._sync(window)));
        for (const sig of [
            'notify::scale-x', 'notify::scale-y',
            'notify::translation-x', 'notify::translation-y', 'notify::translation-z',
            'notify::rotation-angle-z', 'notify::opacity',
            'notify::width', 'notify::height',
            'transitions-completed', 'effects-completed',
        ]) {
            entry.actorSignals.push(actor.connect(sig, () => {
                if (sig === 'transitions-completed' || sig === 'effects-completed') entry.animating = false;
                this._syncGeometry(window, entry);
            }));
        }
        entry.actorSignals.push(actor.connect('destroy', () => {
            this._detachActor(entry, window);
            this._destroyBar(entry);
        }));
    }

    _clearRecheck(entry) {
        if (entry.recheckId) {
            GLib.Source.remove(entry.recheckId);
            entry.recheckId = 0;
        }
    }

    _scheduleRecheck(window, entry, delayMs = 16, resetCount = false) {
        if (resetCount) entry.recheckCount = 0;
        if (entry.recheckId || entry.recheckCount >= 60) return;
        entry.recheckCount += 1;
        const run = () => {
            entry.recheckId = 0;
            this._syncGeometry(window, entry);
            return GLib.SOURCE_REMOVE;
        };
        entry.recheckId = delayMs <= 0
            ? GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, run)
            : GLib.timeout_add(GLib.PRIORITY_DEFAULT, delayMs, run);
    }

    _clearPseudoMaxTimers(entry) {
        if (entry.pseudoMaxId) {
            GLib.Source.remove(entry.pseudoMaxId);
            entry.pseudoMaxId = 0;
        }
        if (entry.pseudoMaxRetryId) {
            GLib.Source.remove(entry.pseudoMaxRetryId);
            entry.pseudoMaxRetryId = 0;
        }
    }

    _clearPull(entry, window = null) {
        if (!entry.pull) return;
        const {timerId, grabbing} = entry.pull;
        entry.pull = null;
        if (timerId) GLib.Source.remove(timerId);
        if (grabbing && window) this._grabbing.delete(window);
    }

    _clearPseudoMax(entry) {
        if (!entry.pull?.active) this._clearPull(entry);
        this._clearPseudoMaxTimers(entry);
        entry.pseudoMax = null;
        entry.pseudoMaxTarget = null;
        entry.pseudoMaxUntil = 0;
    }

    _snapToHalf(window, entry, side, monitor) {
        if (!this._enabled || !entry.bar || monitor < 0 || !window.allows_resize()) return;
        const workArea = Main.layoutManager.getWorkAreaForMonitor(monitor);
        const barHeight = this._barHeight();
        const halfWidth = Math.floor(workArea.width / 2);
        const target = side === 'left'
            ? {x: Math.round(workArea.x), y: Math.round(workArea.y + barHeight), width: halfWidth, height: Math.max(1, Math.round(workArea.height - barHeight))}
            : {x: Math.round(workArea.x + halfWidth), y: Math.round(workArea.y + barHeight), width: Math.max(1, workArea.width - halfWidth), height: Math.max(1, Math.round(workArea.height - barHeight))};
        entry.pseudoMax = 'vertical';
        entry.pseudoMaxTarget = target;
        entry.pseudoMaxUntil = GLib.get_monotonic_time() + 600000;
        entry.clamping = true;
        try {
            window.move_resize_frame(false, target.x, target.y, target.width, target.height);
        } finally {
            entry.clamping = false;
        }
        if (entry.pseudoMaxRetryId) GLib.Source.remove(entry.pseudoMaxRetryId);
        entry.pseudoMaxRetryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
            entry.pseudoMaxRetryId = 0;
            if (!this._enabled || entry.pseudoMax !== 'vertical' || !entry.pseudoMaxTarget) return GLib.SOURCE_REMOVE;
            const now = window.get_frame_rect();
            if (!rectsClose(now, target) && !pseudoMaxRoundedMatch(now, target) &&
                window.allows_move() && window.allows_resize()) {
                entry.clamping = true;
                try {
                    window.move_resize_frame(false, target.x, target.y, target.width, target.height);
                } finally {
                    entry.clamping = false;
                }
            }
            this._sync(window);
            return GLib.SOURCE_REMOVE;
        });
        this._sync(window);
    }

    _isMaximized(window, entry) {
        return window.is_maximized() || entry.pseudoMax === 'both';
    }

    _barHeight() {
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        return Math.max(1, Math.round(BAR_HEIGHT * scale));
    }

    _applyPseudoMax(window, entry, mode, fromMutter) {
        if (!this._enabled || !entry.bar || !entry.actor?.mapped || !entry.actor?.visible ||
            window.is_fullscreen() || window.minimized) return;
        const monitor = window.get_monitor();
        if (monitor < 0) return;
        const workArea = Main.layoutManager.getWorkAreaForMonitor(monitor);
        const barHeight = this._barHeight();
        const cur = window.get_frame_rect();
        if (!fromMutter && !entry.pseudoMax && !window.is_maximized() && !window.maximized_vertically &&
            cur.width > 0 && cur.height > 0) {
            entry.lastNormalRect = {x: cur.x, y: cur.y, width: cur.width, height: cur.height};
        }
        const target = pseudoMaxRect(cur, workArea, barHeight, mode);
        if (fromMutter) {
            if (entry.pseudoMaxAttempts >= 2) {
                entry.pseudoMaxBlocked = true;
                this._clearPseudoMax(entry);
                this._sync(window);
                return;
            }
            entry.pseudoMaxAttempts += 1;
        }
        entry.pseudoMax = mode;
        entry.pseudoMaxTarget = target;
        entry.pseudoMaxUntil = GLib.get_monotonic_time() + 600000;
        let applied = false;
        entry.clamping = true;
        try {
            if (fromMutter && (window.is_maximized() || window.maximized_vertically)) window.unmaximize();
            if (window.allows_move() && window.allows_resize()) {
                window.move_resize_frame(false, target.x, target.y, target.width, target.height);
                applied = true;
            }
        } finally {
            entry.clamping = false;
        }
        if (!applied) {
            if (fromMutter && entry.pseudoMaxAttempts < 2) {
                if (entry.pseudoMaxRetryId) GLib.Source.remove(entry.pseudoMaxRetryId);
                entry.pseudoMaxRetryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
                    entry.pseudoMaxRetryId = 0;
                    if (!this._enabled || !entry.bar) return GLib.SOURCE_REMOVE;
                    this._applyPseudoMax(window, entry, mode, true);
                    return GLib.SOURCE_REMOVE;
                });
                return;
            }
            entry.pseudoMaxBlocked = true;
            this._clearPseudoMax(entry);
            this._sync(window);
            return;
        }
        if (entry.pseudoMaxRetryId) GLib.Source.remove(entry.pseudoMaxRetryId);
        entry.pseudoMaxRetryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
            entry.pseudoMaxRetryId = 0;
            if (!this._enabled || entry.pseudoMax !== mode || !entry.pseudoMaxTarget) return GLib.SOURCE_REMOVE;
            if (window.is_maximized() || window.maximized_vertically) {
                if (fromMutter) this._applyPseudoMax(window, entry, mode, true);
                return GLib.SOURCE_REMOVE;
            }
            const now = window.get_frame_rect();
            if (!rectsClose(now, entry.pseudoMaxTarget) && !pseudoMaxRoundedMatch(now, entry.pseudoMaxTarget) &&
                window.allows_move() && window.allows_resize()) {
                entry.clamping = true;
                try {
                    window.move_resize_frame(false, target.x, target.y, target.width, target.height);
                } finally {
                    entry.clamping = false;
                }
            }
            this._sync(window);
            return GLib.SOURCE_REMOVE;
        });
        this._sync(window);
    }

    _onMaximizeChanged(window, entry) {
        if (entry.clamping || this._grabbing.has(window)) return;
        if (!this._qualifies(window) || window.is_fullscreen() || window.minimized) {
            this._clearPseudoMax(entry);
            entry.pseudoMaxAttempts = 0;
            entry.pseudoMaxBlocked = false;
            this._sync(window);
            return;
        }
        const mode = window.is_maximized() ? 'both' : (window.maximized_vertically ? 'vertical' : null);
        if (!mode) {
            entry.pseudoMaxAttempts = 0;
            entry.pseudoMaxBlocked = false;
            this._sync(window);
            return;
        }
        if (entry.pseudoMaxBlocked) {
            this._sync(window);
            return;
        }
        entry.animating = true;
        entry.animUntil = GLib.get_monotonic_time() + 450000;
        this._clearPseudoMaxTimers(entry);
        entry.pseudoMaxId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            entry.pseudoMaxId = 0;
            if (!this._enabled || !entry.bar || window.is_fullscreen() || window.minimized) return GLib.SOURCE_REMOVE;
            const curMode = window.is_maximized() ? 'both' : (window.maximized_vertically ? 'vertical' : null);
            if (curMode) this._applyPseudoMax(window, entry, curMode, true);
            else this._sync(window);
            return GLib.SOURCE_REMOVE;
        });
    }

    _restoreFromPseudoMax(window, entry) {
        const monitor = window.get_monitor();
        const workArea = monitor >= 0 ? Main.layoutManager.getWorkAreaForMonitor(monitor) : null;
        const barHeight = this._barHeight();
        const saved = entry.lastNormalRect;
        this._clearPseudoMax(entry);
        if (!window.allows_move() || !window.allows_resize()) {
            this._sync(window);
            return;
        }
        let target = restoreRectFor(saved, workArea, barHeight);
        if (target) {
            entry.clamping = true;
            try {
                window.move_resize_frame(false, target.x, target.y, target.width, target.height);
            } finally {
                entry.clamping = false;
            }
        }
        this._sync(window);
    }

    _toggleMaximize(window, entry) {
        if (!window.can_maximize()) return;
        entry.pseudoMaxAttempts = 0;
        entry.pseudoMaxBlocked = false;
        if (window.is_maximized()) {
            this._clearPseudoMax(entry);
            window.unmaximize();
            return;
        }
        if (entry.pseudoMax === 'both') {
            this._restoreFromPseudoMax(window, entry);
            return;
        }
        if (!window.allows_move() || !window.allows_resize()) {
            window.maximize();
            return;
        }
        this._applyPseudoMax(window, entry, 'both', false);
    }

    _resetCursor(entry) {
        if (entry.cursorActor) {
            try { entry.cursorActor.set_cursor_type(Clutter.CursorType.DEFAULT); } catch { /* actor may be disposed */ }
            entry.cursorActor = null;
        }
    }

    _hideBar(entry) {
        this._resetCursor(entry);
        entry.bar?.hide();
    }

    _onActorEvent(actor, isStart) {
        const window = actor?.get_meta_window?.();
        if (!window) return;
        const entry = this._windows.get(window);
        if (!entry) return;
        if (isStart) {
            entry.animating = true;
            entry.animUntil = GLib.get_monotonic_time() + 450000;
            this._clearRecheck(entry);
            this._syncGeometry(window, entry);
            this._scheduleRecheck(window, entry, 16, true);
            return;
        }
        entry.animating = false;
        entry.recheckCount = 0;
        this._syncGeometry(window, entry);
    }

    _detachActor(entry, window = null) {
        this._clearPull(entry, window);
        this._clearRecheck(entry);
        this._clearPseudoMaxTimers(entry);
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
            clip_to_allocation: true,
            orientation: Clutter.Orientation.HORIZONTAL,
            visible: false,
        });
        const drag = new St.BoxLayout({
            style_class: 'win11-titlebar-drag',
            reactive: true,
            clip_to_allocation: true,
            x_expand: true,
            y_expand: true,
            y_align: Clutter.ActorAlign.FILL,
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
            this._toggleMaximize(window, entry);
        });
        const [closeBtn] = makeButton('window-close-symbolic', 'close', 'close', () => {
            if (window.can_close()) window.delete(global.get_current_time());
        });

        const resizeAt = event => {
            if (Main.modalCount > 0 || entry.pseudoMax || window.is_maximized() || window.maximized_vertically) return null;
            if (!window.allows_resize()) return null;
            const [ex, ey] = event.get_coords();
            const [bx, by] = bar.get_transformed_position();
            const [bw, bh] = bar.get_transformed_size();
            const [btnX] = buttons.get_transformed_position();
            const buttonsStartX = btnX >= bx ? btnX - bx : bw;
            const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
            const key = resizeHitTest(ex - bx, ey - by, bw, bh, Math.round(RESIZE_EDGE * scale), Math.round(RESIZE_CORNER * scale), buttonsStartX);
            return key ? RESIZE_MAP[key] : null;
        };
        bar.connect('captured-event', (_actor, event) => {
            const type = event.type();
            if (type === Clutter.EventType.LEAVE) {
                this._resetCursor(entry);
                return Clutter.EVENT_PROPAGATE;
            }
            if (type === Clutter.EventType.MOTION) {
                const hit = resizeAt(event);
                const target = hit ? (event.get_source() || bar) : null;
                if (entry.cursorActor && entry.cursorActor !== target) this._resetCursor(entry);
                if (hit && target) {
                    try { target.set_cursor_type(hit.cursor); } catch { /* actor may not support cursor */ }
                    entry.cursorActor = target;
                }
                return Clutter.EVENT_PROPAGATE;
            }
            if (type === Clutter.EventType.BUTTON_PRESS && event.get_button() === 1) {
                const hit = resizeAt(event);
                if (!hit) return Clutter.EVENT_PROPAGATE;
                const time = event.get_time();
                const [x, y] = event.get_coords();
                window.activate(time);
                const backend = global.stage.get_context().get_backend();
                const sprite = backend.get_sprite(global.stage, event);
                if (!sprite) return Clutter.EVENT_PROPAGATE;
                this._resetCursor(entry);
                window.begin_grab_op(hit.grabOp, sprite, time, new Graphene.Point({x, y}));
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });

        let lastClickTime = 0, lastClickX = 0, lastClickY = 0, lastPressId = '';
        const isButtonSource = src => {
            for (let cur = src; cur; cur = cur.get_parent?.() ?? null) {
                if (cur === buttons || cur === minBtn || cur === maxBtn || cur === closeBtn) return true;
                if (cur === bar) return false;
            }
            return false;
        };
        const handleBarPress = event => {
            if (event.get_button() !== 1) return Clutter.EVENT_PROPAGATE;
            const time = event.get_time();
            const [x, y] = event.get_coords();
            const pressId = typeof event.get_time_us === 'function' ? `u:${event.get_time_us()}` : `t:${time}:${x}:${y}`;
            if (pressId === lastPressId) return Clutter.EVENT_PROPAGATE;
            lastPressId = pressId;
            window.activate(time);
            const isDouble = lastClickTime > 0 && time - lastClickTime >= 0 && time - lastClickTime <= 400 &&
                Math.hypot(x - lastClickX, y - lastClickY) <= 6;
            if (isDouble && window.can_maximize()) {
                lastClickTime = 0;
                this._toggleMaximize(window, entry);
                return Clutter.EVENT_STOP;
            }
            lastClickTime = time;
            lastClickX = x;
            lastClickY = y;
            if (Main.modalCount > 0 || !window.allows_move()) return Clutter.EVENT_PROPAGATE;
            this._clearPull(entry, window);
            const [bx, by] = bar.get_transformed_position();
            const [bw] = bar.get_transformed_size();
            const rectNow = window.get_frame_rect();
            const isMaxStart = Boolean(entry.pseudoMax);
            const dragState = {
                active: !isMaxStart,
                pendingPull: isMaxStart,
                moved: false,
                grabbing: !isMaxStart,
                startX: x,
                startY: y,
                lastTargetX: rectNow.x,
                lastTargetY: rectNow.y,
                ratio: bw > 0 ? (x - bx) / bw : 0.5,
                grabOffY: y - by,
                startRect: {x: rectNow.x, y: rectNow.y, width: rectNow.width, height: rectNow.height},
                timerId: 0,
            };
            if (dragState.grabbing) this._grabbing.add(window);
            dragState.timerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 8, () => {
                if (!this._enabled || !entry.bar || Main.modalCount > 0) {
                    this._clearPull(entry, window);
                    return GLib.SOURCE_REMOVE;
                }
                const [cx, cy, mods] = global.get_pointer();
                if ((mods & Clutter.ModifierType.BUTTON1_MASK) === 0) {
                    const wasMoved = dragState.moved;
                    const wasActive = dragState.active;
                    this._clearPull(entry, window);
                    if (wasActive && wasMoved) {
                        const monitors = Main.layoutManager.monitors || [];
                        let mon = monitors.find(m => cx >= m.x && cx < m.x + m.width && cy >= m.y && cy < m.y + m.height)?.index ?? -1;
                        if (mon < 0) mon = window.get_monitor();
                        const wa = mon >= 0 ? Main.layoutManager.getWorkAreaForMonitor(mon) : null;
                        const snap = edgeSnapMode(cx, cy, wa);
                        if (snap === 'both' && window.can_maximize()) {
                            this._toggleMaximize(window, entry);
                        } else if ((snap === 'left' || snap === 'right') && window.allows_resize()) {
                            this._snapToHalf(window, entry, snap, mon);
                        } else {
                            this._sync(window);
                        }
                    } else {
                        this._sync(window);
                    }
                    return GLib.SOURCE_REMOVE;
                }
                const dist = Math.hypot(cx - dragState.startX, cy - dragState.startY);
                if (dragState.pendingPull) {
                    if (dist <= 6) return GLib.SOURCE_CONTINUE;
                    if (!entry.pseudoMax) {
                        this._clearPull(entry, window);
                        return GLib.SOURCE_REMOVE;
                    }
                    const monitor = window.get_monitor();
                    const wa = monitor >= 0 ? Main.layoutManager.getWorkAreaForMonitor(monitor) : null;
                    const barHeight = this._barHeight();
                    const saved = entry.lastNormalRect;
                    const target = pullRestoreRect(saved, wa, barHeight, cx, cy, dragState.ratio, dragState.grabOffY);
                    dragState.pendingPull = false;
                    dragState.active = true;
                    dragState.moved = true;
                    dragState.grabbing = true;
                    this._grabbing.add(window);
                    this._clearPseudoMax(entry);
                    if (target && window.allows_move() && window.allows_resize()) {
                        entry.clamping = true;
                        try {
                            window.move_resize_frame(false, target.x, target.y, target.width, target.height);
                        } finally {
                            entry.clamping = false;
                        }
                        dragState.startRect = {...target};
                    } else {
                        const r = window.get_frame_rect();
                        dragState.startRect = {x: r.x, y: r.y, width: r.width, height: r.height};
                    }
                    dragState.startX = cx;
                    dragState.startY = cy;
                    dragState.lastTargetX = dragState.startRect.x;
                    dragState.lastTargetY = dragState.startRect.y;
                    this._syncButtons(window, entry);
                    this._syncGeometry(window, entry);
                    return GLib.SOURCE_CONTINUE;
                }
                if (!dragState.active) return GLib.SOURCE_REMOVE;
                if (dist > 3) dragState.moved = true;
                if (!dragState.moved) return GLib.SOURCE_CONTINUE;
                if (!window.allows_move()) {
                    this._clearPull(entry, window);
                    return GLib.SOURCE_REMOVE;
                }
                const targetX = Math.round(dragState.startRect.x + (cx - dragState.startX));
                const targetY = Math.round(dragState.startRect.y + (cy - dragState.startY));
                if (targetX !== dragState.lastTargetX || targetY !== dragState.lastTargetY) {
                    dragState.lastTargetX = targetX;
                    dragState.lastTargetY = targetY;
                    entry.clamping = true;
                    try {
                        window.move_frame(true, targetX, targetY);
                    } finally {
                        entry.clamping = false;
                    }
                    const cur = window.get_frame_rect();
                    const bh = this._barHeight();
                    entry.bar.set_position(Math.round(cur.x), Math.round(cur.y - bh));
                }
                return GLib.SOURCE_CONTINUE;
            });
            entry.pull = dragState;
            return Clutter.EVENT_STOP;
        };
        drag.connect('button-press-event', (_actor, event) => handleBarPress(event));
        bar.connect('button-press-event', (_actor, event) => {
            const [ex] = event.get_coords();
            const [bx] = bar.get_transformed_position();
            const [btnX] = buttons.get_transformed_position();
            if ((btnX > bx && ex >= btnX) || isButtonSource(event.get_source())) return Clutter.EVENT_PROPAGATE;
            return handleBarPress(event);
        });

        bar.add_child(drag);
        bar.add_child(buttons);
        entry.bar = bar;
        entry.buttons = buttons;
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
        this._clearPull(entry);
        this._resetCursor(entry);
        const bar = entry.bar;
        entry.bar = entry.buttons = entry.iconBin = entry.titleLabel = null;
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
        const max = this._isMaximized(window, entry);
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
        if (Main.overview.visible || window.is_fullscreen()) return false;
        if (!entry.actor.mapped || !entry.actor.visible) return false;
        if (window.minimized && !entry.animating && actorIsStable(entry.actor)) return false;
        const activeWs = global.workspace_manager.get_active_workspace();
        return window.located_on_workspace(activeWs);
    }

    _syncGeometry(window, entry) {
        if (!entry.bar) return;
        if (!this._shouldShow(window, entry)) {
            this._clearRecheck(entry);
            this._hideBar(entry);
            return;
        }
        const monitor = window.get_monitor();
        if (monitor < 0) {
            this._clearRecheck(entry);
            this._hideBar(entry);
            return;
        }
        let rect = window.get_frame_rect();
        if (rect.width <= 0 || rect.height <= 0) {
            this._clearRecheck(entry);
            this._hideBar(entry);
            return;
        }
        const workArea = Main.layoutManager.getWorkAreaForMonitor(monitor);
        const barHeight = this._barHeight();
        const [ax, ay] = entry.actor.get_transformed_position();
        const [aw, ah] = entry.actor.get_transformed_size();
        const bufRect = typeof window.get_buffer_rect === 'function' ? window.get_buffer_rect() : null;
        const nowUs = GLib.get_monotonic_time();
        const stable = actorIsStable(entry.actor);
        if (stable && nowUs >= entry.animUntil) entry.animating = false;
        const sizeOk = actorMatchesBounds(ax, ay, aw, ah, rect, bufRect, false);
        const mutterMax = window.is_maximized() || Boolean(window.maximized_vertically);
        const settling = Boolean(entry.pseudoMax && nowUs < entry.pseudoMaxUntil && !rectsClose(rect, entry.pseudoMaxTarget));
        if (!stable || !sizeOk || entry.animating || settling || (mutterMax && !entry.pseudoMaxBlocked)) {
            if (mutterMax && !entry.pseudoMaxBlocked && !entry.pseudoMaxId && !entry.pseudoMaxRetryId) {
                this._onMaximizeChanged(window, entry);
            }
            if (entry.actor.opacity <= 5 || aw < 40 || ah < 20) {
                this._hideBar(entry);
                this._scheduleRecheck(window, entry, 16);
                return;
            }
            const flat = Boolean(entry.pseudoMax || mutterMax);
            const geo = animatedBarGeometry(ax, ay, aw, ah, rect, bufRect, workArea, barHeight, flat);
            if (geo.flat) entry.bar.add_style_class_name('flat');
            else entry.bar.remove_style_class_name('flat');
            entry.bar.opacity = entry.actor.opacity;
            entry.bar.set_position(geo.x, geo.y);
            entry.bar.set_size(geo.width, geo.height);
            this._restack(entry);
            entry.bar.show();
            this._scheduleRecheck(window, entry, 16);
            return;
        }
        entry.bar.opacity = 255;
        if (!mutterMax && !entry.pseudoMax) {
            entry.pseudoMaxAttempts = 0;
            entry.pseudoMaxBlocked = false;
        }
        if (entry.pseudoMax) {
            const expected = pseudoMaxRect(entry.pseudoMaxTarget ?? rect, workArea, barHeight, entry.pseudoMax);
            if (!rectsClose(rect, entry.pseudoMaxTarget)) {
                if (!this._grabbing.has(window) && pseudoMaxRoundedMatch(rect, entry.pseudoMaxTarget)) {
                    entry.pseudoMaxTarget = {x: rect.x, y: rect.y, width: rect.width, height: rect.height};
                } else {
                    this._clearPseudoMax(entry);
                    this._syncButtons(window, entry);
                }
            } else if (!rectsClose(expected, entry.pseudoMaxTarget) && !entry.clamping &&
                window.allows_move() && window.allows_resize()) {
                entry.pseudoMaxTarget = expected;
                entry.clamping = true;
                try {
                    window.move_resize_frame(false, expected.x, expected.y, expected.width, expected.height);
                } finally {
                    entry.clamping = false;
                }
                const updated = window.get_frame_rect();
                if (updated.width > 0 && updated.height > 0) rect = updated;
            }
        }
        const isPseudoMax = Boolean(entry.pseudoMax);
        const flushTop = mutterMax;
        if (!flushTop && !isPseudoMax && !entry.clamping &&
            !(rect.width >= workArea.width - 24 && rect.height >= workArea.height - barHeight - 24)) {
            entry.lastNormalRect = {x: rect.x, y: rect.y, width: rect.width, height: rect.height};
        }
        const minY = Math.round(workArea.y + barHeight);
        const maxY = Math.max(minY, Math.round(workArea.y + workArea.height - Math.round(barHeight / 2)));
        const tooHigh = rect.y < workArea.y + barHeight - 0.5;
        const buried = rect.y >= maxY;
        if (!flushTop && !isPseudoMax && !tooHigh && !buried) {
            entry.lastClampedFromY = null;
        } else if (!flushTop && !isPseudoMax && !this._grabbing.has(window) && !entry.clamping &&
            entry.lastClampedFromY !== Math.round(rect.y) && window.allows_move()) {
            const targetY = tooHigh ? minY : Math.max(minY, Math.round(workArea.y + workArea.height - barHeight));
            const maxClientHeight = Math.round(workArea.height - barHeight);
            entry.clamping = true;
            entry.lastClampedFromY = Math.round(rect.y);
            try {
                if (tooHigh && maxClientHeight > 0 && rect.height > maxClientHeight && window.allows_resize()) {
                    window.move_resize_frame(false, Math.round(rect.x), targetY, Math.round(rect.width), maxClientHeight);
                } else {
                    window.move_frame(false, Math.round(rect.x), targetY);
                }
            } finally {
                entry.clamping = false;
            }
            const updated = window.get_frame_rect();
            if (updated.width > 0 && updated.height > 0) rect = updated;
        }
        const geo = titlebarGeometry(rect, workArea, barHeight, isPseudoMax || flushTop, !flushTop);
        if (geo.flat) entry.bar.add_style_class_name('flat');
        else entry.bar.remove_style_class_name('flat');
        entry.bar.set_position(geo.x, geo.y);
        entry.bar.set_size(geo.width, geo.height);
        this._restack(entry);
        this._clearRecheck(entry);
        entry.recheckCount = 0;
        entry.bar.show();
    }

    _sync(window) {
        const entry = this._windows.get(window);
        if (!entry || !this._enabled) return;
        if (!this._qualifies(window)) {
            this._detachActor(entry, window);
            this._destroyBar(entry);
            return;
        }
        const actor = window.get_compositor_private();
        if (!actor) {
            this._detachActor(entry, window);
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
        this._clearPseudoMax(entry);
        this._detachActor(entry, window);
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
        this._policy = titlebarPolicyOf(null);
    }
}
