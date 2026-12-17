// SPDX-License-Identifier: MIT
// Live window previews (Clutter.Clone) inside WinPoint's Taskbar hover cards and Task View cards.
// Each slot reports logical coordinates relative to either the panel window (taskview) or its active
// taskbar preview popup window (taskbar). Minimized or off-workspace windows are omitted from `cloned`
// so GTK displays cached snapshots or icons cleanly instead.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';

const isPopupType = wt => wt === Meta.WindowType.POPUP_MENU || wt === Meta.WindowType.DROPDOWN_MENU;

function rootWindow(window) {
    let cur = window;
    for (let i = 0; i < 6 && cur; i++) {
        const parent = cur.get_transient_for();
        if (!parent) break;
        cur = parent;
    }
    return cur;
}

export class NativeCloneBridge {
    constructor({panel, strips, windows, available, userWindows}) {
        this._panel = panel;
        this._strips = strips;
        this._windows = windows;
        this._available = available;
        this._userWindows = userWindows;
        this._enabled = true;
        this._surfaces = new Map();
        this._syncId = 0;
        this._sourceSignals = new Map();
    }

    /** windows.clones {surface: 'taskview'|'taskbar', monitor?, size?: {w, h}, slots: [{id, x, y, w, h}]} */
    setSlots(args) {
        if (!this._enabled)
            return {supported: true, cloned: []};
        const surface = args?.surface === 'taskbar' ? 'taskbar' : args?.surface === 'taskview' ? 'taskview' : null;
        if (!surface)
            return {supported: false, cloned: []};
        const raw = Array.isArray(args.slots) ? args.slots : [];
        if (raw.length === 0) {
            this.clear(surface);
            return {supported: true, cloned: []};
        }
        const slots = [];
        for (const s of raw.slice(0, 64)) {
            if (!s || s.id === undefined) continue;
            const x = Number(s.x), y = Number(s.y), w = Number(s.w), h = Number(s.h);
            if ([x, y, w, h].every(Number.isFinite) && w >= 16 && h >= 12)
                slots.push({id: String(s.id), x, y, w, h});
        }
        if (slots.length === 0) {
            this.clear(surface);
            return {supported: true, cloned: []};
        }
        const sizeW = Number(args.size?.w) || 0;
        const sizeH = Number(args.size?.h) || 0;
        let state = this._surfaces.get(surface);
        if (!state) {
            state = {container: null, target: null, targetSignals: [], entries: [], request: null};
            this._surfaces.set(surface, state);
        }
        state.request = {
            monitor: args.monitor,
            size: sizeW > 0 && sizeH > 0 ? {w: sizeW, h: sizeH} : null,
            slots,
        };
        const cloned = this._syncSurface(surface, state);
        return {supported: true, cloned};
    }

    clear(surface) {
        const state = this._surfaces.get(surface);
        if (!state) return;
        this._surfaces.delete(surface);
        this._clearState(state);
    }

    _clearState(state) {
        state.request = null;
        for (const entry of state.entries)
            entry.clip.destroy();
        state.entries = [];
        this._unwatchTarget(state);
        if (state.container) {
            state.container.destroy();
            state.container = null;
        }
        this._pruneSourceSignals();
    }

    _unwatchTarget(state) {
        if (state.target && state.targetSignals.length) {
            for (const id of state.targetSignals) {
                try { state.target.disconnect(id); } catch {}
            }
        }
        state.target = null;
        state.targetSignals = [];
    }

    _findHost(surface, req) {
        const panel = this._panel();
        if (surface === 'taskview')
            return panel ?? null;
        const stripWin = Number.isInteger(req.monitor)
            ? this._strips().find(s => s.monitor === req.monitor)?.window
            : panel;
        const hosts = new Set([stripWin, panel].filter(Boolean));
        const actors = global.get_window_actors();
        for (let i = actors.length - 1; i >= 0; i--) {
            const actor = actors[i];
            const w = actor?.meta_window;
            if (!w || !actor.mapped || !actor.visible || w.minimized) continue;
            if (!isPopupType(w.get_window_type())) continue;
            const root = rootWindow(w);
            if (!hosts.has(root)) continue;
            return w;
        }
        return null;
    }

    _watchTarget(surface, state, window, actor) {
        if (state.target === actor) return;
        this._unwatchTarget(state);
        state.target = actor;
        const bump = () => this.queueSync();
        state.targetSignals = [
            actor.connect('notify::x', bump),
            actor.connect('notify::y', bump),
            actor.connect('notify::width', bump),
            actor.connect('notify::height', bump),
            actor.connect('notify::mapped', bump),
            actor.connect('notify::visible', bump),
            actor.connect('destroy', () => {
                if (state.target === actor) {
                    state.target = null;
                    state.targetSignals = [];
                }
                this.clear(surface);
            }),
            window.connect('unmanaged', () => this.clear(surface)),
        ];
    }

    _watchSource(srcWindow, srcActor) {
        if (this._sourceSignals.has(srcWindow)) return;
        const bump = () => this.queueSync();
        const sigs = {
            window: srcWindow,
            actor: srcActor,
            wIds: [
                srcWindow.connect('notify::minimized', bump),
                srcWindow.connect('workspace-changed', bump),
                srcWindow.connect('unmanaged', () => {
                    this._dropSourceSignals(srcWindow);
                    this.queueSync();
                }),
            ],
            aIds: [
                srcActor.connect('notify::width', bump),
                srcActor.connect('notify::height', bump),
                srcActor.connect('notify::mapped', bump),
                srcActor.connect('notify::visible', bump),
                srcActor.connect('destroy', () => {
                    this._dropSourceSignals(srcWindow);
                    this.queueSync();
                }),
            ],
        };
        this._sourceSignals.set(srcWindow, sigs);
    }

    _dropSourceSignals(srcWindow) {
        const rec = this._sourceSignals.get(srcWindow);
        if (!rec) return;
        this._sourceSignals.delete(srcWindow);
        for (const id of rec.wIds) try { rec.window.disconnect(id); } catch {}
        for (const id of rec.aIds) try { rec.actor.disconnect(id); } catch {}
    }

    _pruneSourceSignals() {
        const activeWindows = new Set();
        for (const state of this._surfaces.values()) {
            for (const entry of state.entries)
                activeWindows.add(entry.win);
        }
        for (const win of [...this._sourceSignals.keys()]) {
            if (!activeWindows.has(win))
                this._dropSourceSignals(win);
        }
    }

    _hostGeometry(surface, window, actor, reqSize) {
        const buf = window.get_buffer_rect();
        const frame = window.get_frame_rect();
        const [ax, ay] = actor.get_transformed_position();
        const [aw, ah] = actor.get_transformed_size();
        if (surface === 'taskview') {
            if (buf.width <= 0 || buf.height <= 0 || aw <= 0 || ah <= 0) return null;
            const lw = reqSize?.w || buf.width;
            const lh = reqSize?.h || buf.height;
            return {x: ax, y: ay, sx: aw / lw, sy: ah / lh};
        }
        const fw = frame.width > 0 ? frame.width : buf.width;
        const fh = frame.height > 0 ? frame.height : buf.height;
        if (fw <= 0 || fh <= 0) return null;
        const lw = reqSize?.w || fw;
        const lh = reqSize?.h || fh;
        return {
            x: ax + (frame.x - buf.x),
            y: ay + (frame.y - buf.y),
            sx: fw / lw,
            sy: fh / lh,
        };
    }

    _syncSurface(surface, state) {
        const req = state.request;
        if (!this._enabled || !this._available() || !req) {
            this._clearState(state);
            return [];
        }
        const hostWin = this._findHost(surface, req);
        const hostActor = hostWin?.get_compositor_private();
        const parent = hostActor?.get_parent();
        if (!hostWin || !hostActor?.mapped || !hostActor.visible || !parent) {
            for (const entry of state.entries) entry.clip.destroy();
            state.entries = [];
            if (state.container) state.container.hide();
            return [];
        }
        this._watchTarget(surface, state, hostWin, hostActor);
        const geom = this._hostGeometry(surface, hostWin, hostActor, req.size);
        if (!geom) return [];

        if (!state.container) {
            state.container = new St.Widget({
                reactive: false,
                can_focus: false,
                name: `win11-live-clones-${surface}`,
            });
            parent.insert_child_above(state.container, hostActor);
        } else {
            if (state.container.get_parent() !== parent) {
                state.container.get_parent()?.remove_child(state.container);
                parent.insert_child_above(state.container, hostActor);
            } else if (hostActor.get_next_sibling() !== state.container) {
                parent.set_child_above_sibling(state.container, hostActor);
            }
            state.container.show();
        }
        state.container.set_position(0, 0);

        const userWins = new Map(this._userWindows().map(w => [String(w.get_id()), w]));
        const cloned = [];
        const oldEntries = state.entries;
        state.entries = [];

        for (const entry of oldEntries)
            entry.clip.destroy();

        const [ox, oy] = (() => {
            const [ok, px, py] = parent.transform_stage_point(0, 0);
            return ok ? [px, py] : [0, 0];
        })();

        for (const slot of req.slots) {
            const win = userWins.get(slot.id);
            const srcActor = win?.get_compositor_private();
            if (!win || win.minimized || !win.showing_on_its_workspace() || !srcActor?.mapped || !srcActor.visible)
                continue;
            const frame = win.get_frame_rect();
            const buf = win.get_buffer_rect();
            if (frame.width <= 0 || frame.height <= 0 || buf.width <= 0 || buf.height <= 0)
                continue;

            this._watchSource(win, srcActor);
            const rx = geom.x + slot.x * geom.sx;
            const ry = geom.y + slot.y * geom.sy;
            const rw = slot.w * geom.sx;
            const rh = slot.h * geom.sy;

            const fit = Math.min(rw / frame.width, rh / frame.height);
            const dw = Math.max(1, Math.round(frame.width * fit));
            const dh = Math.max(1, Math.round(frame.height * fit));
            const dx = Math.round(rx + (rw - dw) / 2);
            const dy = Math.round(ry + (rh - dh) / 2);

            const clip = new St.Widget({
                reactive: false,
                can_focus: false,
                clip_to_allocation: true,
            });
            clip.set_position(dx + ox, dy + oy);
            clip.set_size(dw, dh);

            const clone = new Clutter.Clone({
                source: srcActor,
                reactive: false,
            });
            clone.set_size(Math.max(1, Math.round(buf.width * fit)), Math.max(1, Math.round(buf.height * fit)));
            clone.set_position(
                Math.round(-(frame.x - buf.x) * fit),
                Math.round(-(frame.y - buf.y) * fit),
            );
            clip.add_child(clone);
            state.container.add_child(clip);
            state.entries.push({id: slot.id, win, actor: srcActor, clip, clone});
            cloned.push(slot.id);
        }
        this._pruneSourceSignals();
        return cloned;
    }

    queueSync() {
        if (!this._enabled || this._syncId || this._surfaces.size === 0) return;
        this._syncId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._syncId = 0;
            this.sync();
            return GLib.SOURCE_REMOVE;
        });
    }

    sync() {
        if (!this._enabled) return;
        for (const [surface, state] of [...this._surfaces])
            this._syncSurface(surface, state);
    }

    restack() {
        if (!this._enabled) return;
        for (const [surface, state] of this._surfaces) {
            if (!state.container || !state.target) continue;
            const parent = state.target.get_parent();
            if (!parent || state.container.get_parent() !== parent) continue;
            if (state.target.get_next_sibling() !== state.container)
                parent.set_child_above_sibling(state.container, state.target);
        }
    }

    disable() {
        this._enabled = false;
        if (this._syncId) {
            GLib.Source.remove(this._syncId);
            this._syncId = 0;
        }
        for (const state of this._surfaces.values())
            this._clearState(state);
        this._surfaces.clear();
        for (const win of [...this._sourceSignals.keys()])
            this._dropSourceSignals(win);
    }
}
