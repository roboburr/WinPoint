// SPDX-License-Identifier: MIT
// Native compositor backdrops: the taskbar strip, the focused own app window and the open Start window
// (D-G59; before that app blur was an experiment and Start had none). A move grab keeps its window's glass active.
// Actor-mode blur composes only window snapshots below the glass, never the live screen framebuffer.
// D-G60: Start's registration survives its hidden window; an app window's backdrop is bound to its actor.
// D-G63: a pid holds a set of identities; the native shell (winp-shell) registers its taskbar and Start under one pid.
// The open flyout of the panel can put its cards on glass as well (nativeBackdrop.flyout: Quick Settings), and the
// scene behind any glass follows the windows it copies in the layout pass that moves them (SceneLayer).
import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import Shell from 'gi://Shell';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import St from 'gi://St';

// The taskbars of the other monitors (winp-shell's io.github.win11shell.SecondaryTaskbar.Monitor<N> windows): one
// identity for all of them, a surface of the native shell like the panel.
const STRIP = 'io.github.win11shell.SecondaryTaskbar';
const DESKTOP = 'io.github.win11shell.Desktop';
const STRIP_ID = /^io\.github\.win11shell\.SecondaryTaskbar\.Monitor\d{1,2}$/;
// The file picker: File Explorer in picker mode (winp-gtk-explorer --picker-stdio, native/apps/explorer/src/picker.rs),
// its own process with this Wayland app id. It registers as the Explorer it is and gets the Explorer's Acrylic
// Liquid Glass, shadow and drag behaviour (registrationFor()).
const FILE_PICKER = 'io.github.win11shell.FilePicker';
const EXPLORER = 'io.github.win11shell.Explorer';
// A picker window has its own Wayland protocol role; prefer it to whatever GTK application id it carries.
const windowIdentity = window => {
    const protocol = window.get_wm_class() || '';
    const gtk = window.get_gtk_application_id() || '';
    if (protocol === FILE_PICKER || gtk === FILE_PICKER)
        return FILE_PICKER;
    if (STRIP_ID.test(protocol))
        return STRIP;
    // the desktop windows of the other monitors are the desktop's (desktopBridge.js)
    if (/^io\.github\.win11shell\.SecondaryDesktop\.Monitor\d{1,2}$/.test(protocol))
        return DESKTOP;
    return protocol || gtk;
};
// i18n: pairs (tools/i18n/check_pairs.py): texts in Win11's language (contracts C1, C3).
const TEXT = {
    badIdentity: { nl: 'Ongeldige identiteit voor de vensterachtergrond.', en: 'Invalid identity for the window backdrop.' },
    identityMismatch: { nl: 'De identiteit van de achtergrond past niet bij het venster.', en: 'The backdrop identity doesn’t match the window.' },
    badGlassArea: { nl: 'Ongeldig glasvlak voor de flyout.', en: 'Invalid glass area for the flyout.' },
};
const OWN_APPS = new Set([
    EXPLORER, FILE_PICKER, 'io.github.win11shell.Settings',
    'io.github.win11shell.TaskManager', 'io.github.win11shell.Search',
    'io.github.win11shell.Disks', 'io.github.win11shell.DefaultApps', 'io.github.win11shell.Installer',
    'io.github.win11shell.Calendar', 'io.github.win11shell.DesktopDialog',
]);
// The registration a window of this identity belongs to: a picker's is its Explorer's (the picker process registers
// with kind "explorer", kit backdrop.rs).
const registrationFor = id => id === FILE_PICKER ? EXPLORER : id;
const START = 'io.github.win11shell.Start';
const PANEL = 'io.github.win11shell.Panel';
const DESKTOP_DIALOG = 'io.github.win11shell.DesktopDialog';
// The surfaces one native shell process draws (D-G63): each may share the pid of the others.
const SHELL_SURFACES = new Set([PANEL, START, DESKTOP, STRIP, DESKTOP_DIALOG]);
const isPopupType = wt => wt === Meta.WindowType.POPUP_MENU || wt === Meta.WindowType.DROPDOWN_MENU ||
    wt === Meta.WindowType.MENU;
const rootWindow = window => {
    let cur = window, depth = 0;
    while (cur && depth++ < 6) {
        const parent = cur.get_transient_for();
        if (!parent) break;
        cur = parent;
    }
    return cur;
};
const START_PHASES = ['open', 'closing', 'hidden'];
// Start's own entrance (core/flyouts.js, START_ADAPTER): Start rests 12 px above the taskbar, so rising
// 12 px keeps its rounded bottom intact without clipping or touching the taskbar; on close it drops 12 px and fades.
const START_RISE = 12, START_RISE_MS = 220;
const START_DROP = 12, START_DROP_MS = 167;
// A new Start window stays invisible until its host has painted it (nativeBackdrop.start "open"), at most this long.
const START_REVEAL_MS = 900;
// GTK fades the window tint to opaque over 340 ms. Keep its backdrop fully blurred until then,
// with a small allowance for the focus event to reach the client. A second fade would expose sharp pixels.
const FOCUS_BLUR_HOLD_MS = 380;
// Flyouts whose cards may lie on glass (nativeBackdrop.flyout), how many cards one shows at most, and how long they
// rise into place (quick.css q-slide-in: 250 ms, cubic-bezier(0, 0, 0, 1)).
// toasts: the notifications that arrive while the centre is closed, beside any open flyout (Robin, 17-12).
// taskview & context: Task View full-screen backdrop and right-click context menus.
const GLASS_FLYOUTS = new Set(['quick', 'notifications', 'jumplist', 'tray', 'winx', 'toasts', 'taskview', 'context']);
const ROUND_FLYOUTS = new Set(['context', 'jumplist', 'winx', 'tray']);
const GLASS_AREAS = 4;
const FLYOUT_RISE_MS = 250;
// q-slide-in's timing function, cubic-bezier(0, 0, 0, 1): x = s³ and y = 3s² - 2s³, so at time p the card has risen
// 3p^(2/3) - 2p of the way. The glass follows that curve itself (it keeps its full blur, Robin 22-12: only the card
// fades), so it must stay exactly under the card.
const flyoutRise = p => p <= 0 ? 0 : p >= 1 ? 1 : 3 * Math.cbrt(p * p) - 2 * p;
const REFRACTION = 'win11-edge-refraction';

// Bend the already blurred scene inward near the glass's edges and finish every blurred glass surface with
// subtle Windows-style Acrylic luminosity enrichment and fine pixel grain. Uniforms that were never set are
// zero: no edge, no bending.
const REFRACTION_DECLARATIONS = `
uniform vec2 win11_size;
uniform vec4 win11_edges;
uniform vec2 win11_bevel;
uniform vec2 win11_strength;
uniform vec2 win11_corner;
uniform float win11_dimming;
`;
// ClutterOffscreenEffect expands an integer allocation by 2 logical pixels at the
// top/left and 1 at the bottom/right (_clutter_actor_box_enlarge_for_effects).
// Its texture coordinates cover the whole padded target at any resource scale.
// Anchor the glass in that texture, independent of transformed vertex positions.
const MODERN_LOOKUP_GLSL = `
    vec2 size = max(win11_size, vec2(1.0));
    vec2 uv = cogl_tex_coord.st;
    vec2 px = uv * (size + vec2(3.0)) - vec2(2.0);
    vec2 dpxX = dFdx(px);
    vec2 dpxY = dFdy(px);
    vec2 duvX = dFdx(uv);
    vec2 duvY = dFdy(uv);
    float det = dpxX.x * dpxY.y - dpxX.y * dpxY.x;
    vec4 sum;
    vec4 toEdge = vec4(px, size - px);
    vec4 bevel = win11_edges * (1.0 - smoothstep(vec4(0.0), max(win11_bevel.xyxy, vec4(1.0)), toEdge));
    if (abs(det) > 0.0001) {
        vec2 uvPerPxX = ( duvX * dpxY.y - duvY * dpxX.y) / det;
        vec2 uvPerPxY = (-duvX * dpxY.x + duvY * dpxX.x) / det;
        vec2 uvCorner0 = uv - px.x * uvPerPxX - px.y * uvPerPxY;
        vec2 uvCorner1 = uvCorner0 + size.x * uvPerPxX + size.y * uvPerPxY;
        vec2 halfTexel = 0.5 * (abs(uvPerPxX) + abs(uvPerPxY));
        vec2 lo = max(min(uvCorner0, uvCorner1) + halfTexel, vec2(0.0005));
        vec2 hi = min(max(uvCorner0, uvCorner1) - halfTexel, vec2(0.9995));
        vec2 mid = clamp(uv, vec2(0.0005), vec2(0.9995));
        vec2 uvMin = min(lo, mid);
        vec2 uvMax = max(hi, mid);
        vec2 shift = vec2(bevel.x * bevel.x - bevel.z * bevel.z, bevel.y * bevel.y - bevel.w * bevel.w) * win11_strength;
        vec2 baseUv = clamp(uv + shift.x * uvPerPxX + shift.y * uvPerPxY, uvMin, uvMax);
        vec2 o1 = 5.5 * uvPerPxX + 5.5 * uvPerPxY;
        vec2 o2 = 5.5 * uvPerPxX - 5.5 * uvPerPxY;
        vec2 ox = 12.5 * uvPerPxX;
        vec2 oy = 12.5 * uvPerPxY;
        sum = texture2D(cogl_sampler, baseUv) * 0.24;
        sum += texture2D(cogl_sampler, clamp(baseUv - o1, uvMin, uvMax)) * 0.11;
        sum += texture2D(cogl_sampler, clamp(baseUv + o2, uvMin, uvMax)) * 0.11;
        sum += texture2D(cogl_sampler, clamp(baseUv - o2, uvMin, uvMax)) * 0.11;
        sum += texture2D(cogl_sampler, clamp(baseUv + o1, uvMin, uvMax)) * 0.11;
        sum += texture2D(cogl_sampler, clamp(baseUv - ox, uvMin, uvMax)) * 0.08;
        sum += texture2D(cogl_sampler, clamp(baseUv + ox, uvMin, uvMax)) * 0.08;
        sum += texture2D(cogl_sampler, clamp(baseUv - oy, uvMin, uvMax)) * 0.08;
        sum += texture2D(cogl_sampler, clamp(baseUv + oy, uvMin, uvMax)) * 0.08;
    } else {
        sum = texture2D(cogl_sampler, uv);
    }
    float a = sum.a;
    vec3 rgb = (a > 0.001) ? (sum.rgb / a) : vec3(0.0);
    float rim = max(max(bevel.x, bevel.y), max(bevel.z, bevel.w));
    float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    rgb = clamp(mix(vec3(luma), rgb, 1.28) + rim * 0.025, 0.0, 1.0);
    vec3 p3 = fract(vec3(floor(px * max(win11_corner.y, 1.0)).xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    float grain = fract((p3.x + p3.y) * p3.z) - 0.5;
    rgb = clamp(rgb + grain * 0.038, 0.0, 1.0);
    vec4 outTexel = vec4(rgb * (1.0 - win11_dimming) * a, a);
    if (win11_corner.x > 0.0) {
        vec2 halfSize = size * 0.5;
        vec2 q = abs(px - halfSize) - halfSize + vec2(win11_corner.x);
        float dist = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - win11_corner.x;
        float mask = 1.0 - smoothstep(-0.75, 0.75, dist);
        outTexel *= mask;
    }
    cogl_texel = outTexel;
`;
const REFRACTION_GLSL = `
    vec2 uv = cogl_tex_coord0_in.st;
    vec2 size = max(win11_size, vec2(1.0));
    vec2 px = uv * (size + vec2(3.0)) - vec2(2.0);
    vec4 toEdge = vec4(px, size - px);
    vec4 bevel = win11_edges * (1.0 - smoothstep(vec4(0.0), max(win11_bevel.xyxy, vec4(1.0)), toEdge));
    vec2 offset = vec2(bevel.x * bevel.x - bevel.z * bevel.z, bevel.y * bevel.y - bevel.w * bevel.w) * win11_strength / size;
    vec2 baseUv = clamp(uv + offset, vec2(0.0005), vec2(0.9995));
    vec2 d1 = vec2(5.5) / size;
    vec2 d2 = vec2(12.5) / size;
    vec4 center = texture2D(cogl_sampler0, baseUv);
    vec4 sum = center * 0.24;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2(-d1.x, -d1.y), vec2(0.0005), vec2(0.9995))) * 0.11;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2( d1.x, -d1.y), vec2(0.0005), vec2(0.9995))) * 0.11;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2(-d1.x,  d1.y), vec2(0.0005), vec2(0.9995))) * 0.11;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2( d1.x,  d1.y), vec2(0.0005), vec2(0.9995))) * 0.11;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2(-d2.x,  0.0 ), vec2(0.0005), vec2(0.9995))) * 0.08;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2( d2.x,  0.0 ), vec2(0.0005), vec2(0.9995))) * 0.08;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2( 0.0 , -d2.y), vec2(0.0005), vec2(0.9995))) * 0.08;
    sum += texture2D(cogl_sampler0, clamp(baseUv + vec2( 0.0 ,  d2.y), vec2(0.0005), vec2(0.9995))) * 0.08;
    vec3 smoothRgb = (sum.a > 0.001) ? (sum.rgb / sum.a) : (cogl_color_out.rgb / max(cogl_color_out.a, 0.001));
    float luma = dot(smoothRgb, vec3(0.2126, 0.7152, 0.0722));
    smoothRgb = clamp(mix(vec3(luma), smoothRgb, 1.28), 0.0, 1.0);
    vec3 p3 = fract(vec3(floor(px * max(win11_corner.y, 1.0)).xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    float grain = fract((p3.x + p3.y) * p3.z) - 0.5;
    smoothRgb = clamp(smoothRgb + grain * 0.038, 0.0, 1.0);
    cogl_color_out.rgb = smoothRgb * (1.0 - win11_dimming) * cogl_color_out.a;
    if (win11_corner.x > 0.0) {
        vec2 halfSize = size * 0.5;
        vec2 q = abs(px - halfSize) - halfSize + vec2(win11_corner.x);
        float dist = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - win11_corner.x;
        float mask = 1.0 - smoothstep(-0.75, 0.75, dist);
        cogl_color_out *= mask;
    }
`;
const modernRefraction = typeof Clutter.ShaderEffect?.new_with_snippet === 'function';
const MODERN_LOOKUP_SNIPPET = (() => {
    if (!modernRefraction) return null;
    const snippet = Cogl.Snippet.new(Cogl.SnippetHook.TEXTURE_LOOKUP, REFRACTION_DECLARATIONS, null);
    snippet.set_replace(MODERN_LOOKUP_GLSL);
    return snippet;
})();
const MODERN_FRAGMENT_SNIPPET = modernRefraction
    ? Cogl.Snippet.new(Cogl.SnippetHook.FRAGMENT, null, '')
    : null;
const ModernRefraction = modernRefraction
    ? GObject.registerClass(class Win11EdgeRefractionModern extends Clutter.ShaderEffect {
        _init() {
            super._init();
            this._pipeline = null;
        }
        vfunc_get_static_snippet() {
            return MODERN_FRAGMENT_SNIPPET;
        }
        vfunc_paint_target(paintNode, paintContext) {
            const pipeline = this.get_pipeline();
            if (pipeline && this._pipeline !== pipeline) {
                this._pipeline = pipeline;
                pipeline.add_layer_snippet(0, MODERN_LOOKUP_SNIPPET);
            }
            super.vfunc_paint_target(paintNode, paintContext);
        }
    }) : null;
const LegacyRefraction = !modernRefraction && typeof Shell.GLSLEffect?.prototype.add_glsl_snippet === 'function'
    ? GObject.registerClass(class Win11EdgeRefraction extends Shell.GLSLEffect {
        vfunc_build_pipeline() {
            this.add_glsl_snippet(Cogl.SnippetHook.FRAGMENT, REFRACTION_DECLARATIONS, REFRACTION_GLSL, false);
        }
    }) : null;

function edgeRefraction() {
    if (ModernRefraction)
        return new ModernRefraction();
    return LegacyRefraction ? new LegacyRefraction() : null;
}

function setUniform(effect, name, values) {
    if (modernRefraction) effect.set_uniform_float(name, values.length, values);
    else effect.set_uniform_float(effect.get_uniform_location(name), values.length, values);
}

/** The refraction of an entry's glass, for its size (logical stage px): Start, the flyout cards and the apps' windows
 *  bend light at all four edges, as wide as 4.5 % and as strong as 2 % of the glass, clamped to 34 px / 15 px; a
 *  taskbar only at its top edge within 14 px by up to 5 px. win11_corner packs [logicalRadius, scale]. */
function refractionFor(kind, w, h, scale, square = false, cornerRadius = 0) {
    if (square)
        return { win11_size: [w, h], win11_edges: [0, 0, 0, 0], win11_bevel: [1, 1], win11_strength: [0, 0], win11_corner: [0, scale] };
    if (kind === 'taskbar' || kind === 'strip')
        return { win11_size: [w, h], win11_edges: [0, 1, 0, 0], win11_bevel: [1, 14], win11_strength: [0, 5], win11_corner: [0, scale] };
    const bevel = size => Math.min(size * 0.045, 34), strength = size => Math.min(size * 0.02, 15);
    return {
        win11_size: [w, h], win11_edges: [1, 1, 1, 1], win11_bevel: [bevel(w), bevel(h)],
        win11_strength: [strength(w), strength(h)], win11_corner: [cornerRadius, scale]
    };
}

/** Keeps a layer of the scene behind glass where its window is, measured from the glass, in the very layout pass
 *  that moves either of them. Before, sync() placed the layers from an idle after the frame, so a dragged window, or
 *  a glass window being dragged, showed the blurred copy behind it a frame off (Robin, 17-12: "de background
 *  beweegt een beetje mee"). sync() still decides which windows a glass shows, their order, size and opacity;
 *  a window that Mutter is scaling keeps the place sync() gave it. */
const SceneLayer = GObject.registerClass(class Win11SceneLayer extends Clutter.Constraint {
    _init(entry, source) {
        super._init();
        this._entry = entry;
        this.source = source;
        // The desktop: how far its picture reaches beyond the glass ([x, y], px); it stays under the glass there.
        this.span = null;
    }

    vfunc_update_allocation(_actor, box) {
        const source = this.source;
        const origin = source ? this._entry.origin() : null;
        if (!origin || source.get_parent() !== origin.parent ||
            Math.abs(source.scale_x - 1) > 0.001 || Math.abs(source.scale_y - 1) > 0.001) return;
        const [sx, sy] = source.get_position();
        let x = sx + source.translation_x - origin.x, y = sy + source.translation_y - origin.y;
        if (this.span) {
            x = -Math.max(0, Math.min(-x, this.span[0]));
            y = -Math.max(0, Math.min(-y, this.span[1]));
        }
        box.set_origin(x, y);
    }
});


/** An actor's current stage rectangle, rounded (status() of a bound backdrop). */
const live = actor => {
    const [x, y] = actor.get_transformed_position();
    const [w, h] = actor.get_transformed_size();
    return { x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) };
};

export class NativeFrostedBridge {
    constructor({ panel = () => null, geometry = () => null,
        windows = () => [], available = () => false, startReady = () => true, taskbarAutoHide = () => false,
        onChanged = () => { }, registeredOnly = false, language = () => 'nl', strips = () => [] } = {}) {
        this._panel = panel;
        // The shown taskbars of the other monitors: [{window, monitor}]. Their glass follows the panel's
        // registration (same pid, the panel's options); none means every path below is as it was.
        this._strips = strips;
        this._language = language;
        this._geometry = geometry;
        this._windows = windows;
        this._startReady = startReady;
        this._available = available;
        this._taskbarAutoHide = taskbarAutoHide;
        this._enabled = false;
        this._onChanged = onChanged;
        this._registeredOnly = registeredOnly;
        // pid -> Set of registered identities (D-G63).
        this._hosts = new Map();
        // GTK resolves explicit, system and per-process theme choices before registering.
        this._darkHosts = new Set();
        this._userTransparency = true;
        this._userHighContrast = false;
        this._userAutoHide = false;
        this._generation = String(GLib.get_monotonic_time());
        this._serial = 0;
        this._lastState = '';
        this._options = { blur: true, windowBlur: true, shadows: true, taskbarAutoHide: false, radius: 32 };
        this._entries = new Map();
        this._sources = new Map();
        this._sourceCaptures = 0;
        // Start's window stays mapped while its glass slides out; the host reports when the menu opens and
        // starts closing (nativeBackdrop.start), so the blur exists only while the menu is really open.
        this._startPhase = new Map();
        // Start window -> its own motion (startShown, _moveStart): {phase: 'waiting' | 'rising' | 'dropping', ...}.
        // While it lasts the window and its glass move together on the compositor's clock.
        this._startMotion = new Map();
        // pid of the Start host -> whether its last phase asked the compositor to move Start (nativeBackdrop.start
        // motion); absent: an older host that moves its menu itself.
        this._startMoves = new Map();
        // Start windows that have been shown (never hidden again by startShown), and that their host painted.
        this._startRevealed = new WeakSet();
        // pid of the panel -> the cards of its open flyout on glass: {name, size: {w, h}, rects, rise}.
        this._flyouts = new Map();
        // Unfocused app windows holding their blur for FOCUS_BLUR_HOLD_MS while CSS fades opaque: window -> monotonic deadline (us).
        this._blurHold = new Map();
        this._blurHoldTimer = 0;
        // Windows currently being moved by the user (drag keeps blur active instead of suspending).
        this._moving = new Set();
    }

    configure({ enabled = false, blur = true, windowBlur = true, shadows = true, taskbarAutoHide = false, radius = 32 } = {}) {
        this._enabled = enabled === true;
        this._options = {
            blur: blur === true, windowBlur: windowBlur === true, shadows: shadows === true,
            taskbarAutoHide: taskbarAutoHide === true,
            radius: Math.max(1, Math.min(96, Math.round(radius) || 32))
        };
        this.sync();
        return this.status();
    }

    register(args) {
        const identities = {
            panel: 'io.github.win11shell.Panel', start: START, explorer: EXPLORER,
            settings: 'io.github.win11shell.Settings', taskmgr: 'io.github.win11shell.TaskManager',
            alles: 'io.github.win11shell.Search', disks: 'io.github.win11shell.Disks',
            defaultapps: 'io.github.win11shell.DefaultApps', installer: 'io.github.win11shell.Installer',
            calendar: 'io.github.win11shell.Calendar', desktopdialog: DESKTOP_DIALOG
        };
        const identity = identities[args.kind];
        if (!identity || !Number.isSafeInteger(args.pid) || args.pid <= 0)
            throw new Error(this._t('badIdentity'));
        // Native HTTP inserts its own PID and role; browser-provided identity is never forwarded. A shell
        // surface may share its pid with the other shell surfaces (winp-shell), never with an app.
        const allowed = SHELL_SURFACES.has(identity) ? [...SHELL_SURFACES] : [identity];
        allowed.push(FILE_PICKER);
        const candidates = this._windows().filter(w => w.get_pid() === args.pid);
        if (candidates.some(w => {
            const wt = w.get_window_type();
            return [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG].includes(wt) &&
                !allowed.includes(windowIdentity(w));
        }))
            throw new Error(this._t('identityMismatch'));
        if (!this._hosts.has(args.pid)) this._hosts.set(args.pid, new Set());
        this._hosts.get(args.pid).add(identity);
        if (OWN_APPS.has(identity)) {
            if (args.dark === true) this._darkHosts.add(args.pid);
            else this._darkHosts.delete(args.pid);
        }
        this._userTransparency = args.transparency === true;
        this._userHighContrast = args.highContrast === true;
        this._userAutoHide = args.autoHide === true;
        this.sync();
        return this.capabilities();
    }

    _t(key) {
        return TEXT[key][this._language()] ?? TEXT[key].nl;
    }

    /** The pid registered this identity. */
    _has(pid, identity) {
        return this._hosts.get(pid)?.has(identity) === true;
    }

    /** nativeBackdrop.start {pid, phase, motion}: the registered Start host's menu opened (after its first
     *  picture), began closing or is hidden. motion: the host leaves the menu's rise and drop to the compositor
     *  (capabilities().startMotion), which moves the window and its glass together (_moveStart); false: no motion
     *  (reduce motion); absent: an older host that moves its menu itself. */
    start(args) {
        if (!Number.isSafeInteger(args.pid) || !this._has(args.pid, START) || !START_PHASES.includes(args.phase))
            throw new Error(this._t('badIdentity'));
        this._startPhase.set(args.pid, args.phase);
        if (typeof args.motion === 'boolean') this._startMoves.set(args.pid, args.motion);
        else this._startMoves.delete(args.pid);
        if (args.phase === 'closing' && this._startMoves.get(args.pid) === true)
            for (const window of this._startWindows(args.pid)) this._dropStart(window);
        if (args.phase === 'hidden')
            for (const window of this._startWindows(args.pid)) this._endStart(window, { hidden: true, sync: false });
        this.sync();
        if (args.phase === 'open')
            for (const window of this._startWindows(args.pid)) this._riseStart(window);
        return { phase: args.phase };
    }

    /** A Start window appeared (panelBridge, from its creation on): until its host reports its first picture
     *  ("open") it stays invisible, so it never shows a frame without its glass. Only a window not yet shown. */
    startShown(window) {
        const actor = window.get_compositor_private();
        const pid = window.get_pid();
        if (!this._enabled || !actor || this._startMotion.has(window) || this._startRevealed.has(window) ||
            !this._has(pid, START))
            return;
        if (actor.mapped && (this._startReady(window) || this._startPhase.get(pid) === 'open'))
            return;
        const state = { phase: 'waiting', actor, timer: 0, mapped: 0, timeline: null };
        state.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, START_REVEAL_MS, () => {
            state.timer = 0;
            if (this._startMotion.get(window) === state && state.phase === 'waiting') this._endStart(window);
            return GLib.SOURCE_REMOVE;
        });
        this._startMotion.set(window, state);
        actor.opacity = 0;
        if (this._startPhase.get(pid) === 'open') {
            this.sync();
            this._riseStart(window);
        }
    }

    _startWindows(pid) {
        return this._windows().filter(w => w.get_pid() === pid && windowIdentity(w) === START);
    }

    /** Apply Start's motion state (translation_y, opacity, and dynamic glass layers) in one frame, without
     *  cutting off any edge of the window or its rounded glass frame. */
    _applyStartFrame(window, state, ty, opacity) {
        const actor = state.actor;
        actor.remove_clip();
        actor.translation_y = ty;
        actor.opacity = opacity;
        const entry = this._entries.get(window);
        if (entry) {
            entry.outer.remove_clip();
            entry.outer.translation_y = ty;
            entry.outer.opacity = opacity;
            entry.backdrop.translation_y = 0;
            this._syncLayers(entry);
        }
    }

    _stopStartTimeline(state) {
        if (!state?.timeline) return;
        state.timeline.stop();
        state.timeline = null;
    }

    /** Start's first picture is there (or it opens again while dropping): show the window, rising smoothly with its
     *  glass and dynamically updating background layers on every compositor frame. */
    _riseStart(window) {
        const state = this._startMotion.get(window);
        const actor = window.get_compositor_private();
        if (!state || state.phase === 'rising' || !actor) return;
        if (!actor.mapped) {
            // The picture is on its way to Mutter: rise once the window shows.
            if (!state.mapped) state.mapped = actor.connect('notify::mapped', () => {
                if (!actor.mapped) return;
                actor.disconnect(state.mapped);
                state.mapped = 0;
                this.sync();
                this._riseStart(window);
            });
            return;
        }
        if (state.timer) GLib.Source.remove(state.timer);
        state.timer = 0;
        this._stopStartTimeline(state);
        this._startRevealed.add(window);
        if (this._startMoves.get(window.get_pid()) !== true) {
            this._endStart(window);
            return;
        }
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const fromTy = state.phase === 'waiting' ? START_RISE * scale : actor.translation_y;
        state.phase = 'rising';
        // Keep the glass fully opaque on open so crisp background windows never bleed through the blurred glass.
        this._applyStartFrame(window, state, fromTy, 255);
        const timeline = new Clutter.Timeline({ actor, duration: START_RISE_MS });
        state.timeline = timeline;
        timeline.connect('new-frame', () => {
            if (this._startMotion.get(window) !== state || state.timeline !== timeline) return;
            const p = timeline.get_progress();
            const ease = 1 - Math.pow(1 - p, 3);
            this._applyStartFrame(window, state, fromTy * (1 - ease), 255);
        });
        timeline.connect('completed', () => {
            if (this._startMotion.get(window) !== state || state.timeline !== timeline) return;
            state.timeline = null;
            this._endStart(window);
        });
        timeline.start();
    }

    /** Start closes: the window drops and fades with its glass, keeping background layers locked to the scene. */
    _dropStart(window) {
        const actor = window.get_compositor_private();
        if (!actor?.mapped) return;
        let state = this._startMotion.get(window);
        if (!state) {
            state = { phase: 'dropping', actor, timer: 0, mapped: 0, timeline: null };
            this._startMotion.set(window, state);
        }
        if (state.timer) GLib.Source.remove(state.timer);
        state.timer = 0;
        this._stopStartTimeline(state);
        state.phase = 'dropping';
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const fromTy = actor.translation_y;
        const toTy = START_DROP * scale;
        const fromOp = actor.opacity;
        const timeline = new Clutter.Timeline({ actor, duration: START_DROP_MS });
        state.timeline = timeline;
        timeline.connect('new-frame', () => {
            if (this._startMotion.get(window) !== state || state.timeline !== timeline) return;
            const p = timeline.get_progress();
            const ease = p * p * p;
            const fade = Math.max(0, (p - 0.25) / 0.75);
            const op = Math.round(fromOp * (1 - fade * fade));
            this._applyStartFrame(window, state, fromTy + (toTy - fromTy) * ease, op);
        });
        timeline.connect('completed', () => {
            if (this._startMotion.get(window) !== state || state.timeline !== timeline) return;
            state.timeline = null;
            this._applyStartFrame(window, state, toTy, 0);
        });
        timeline.start();
    }

    /** Start's own motion is over (or never came): the window is itself again. hidden: the host hid it, so it is
     *  restored once Mutter no longer shows it. */
    _endStart(window, { hidden = false, sync = true } = {}) {
        const state = this._startMotion.get(window);
        if (!state) return;
        this._startRevealed.add(window);
        if (state.timer) GLib.Source.remove(state.timer);
        this._stopStartTimeline(state);
        const actor = state.actor;
        if (state.mapped) actor.disconnect(state.mapped);
        state.timer = state.mapped = 0;
        const restore = () => {
            actor.remove_transition('translation-y');
            actor.remove_transition('opacity');
            actor.remove_clip();
            actor.translation_y = 0;
            actor.opacity = 255;
            const entry = this._entries.get(window);
            if (entry) {
                entry.outer.remove_clip();
                entry.outer.translation_y = 0;
                entry.outer.opacity = 255;
                entry.backdrop.translation_y = 0;
                this._syncLayers(entry);
            }
        };
        if (hidden && actor.mapped) {
            this._startMotion.delete(window);
            const id = actor.connect('notify::mapped', () => {
                if (actor.mapped) return;
                actor.disconnect(id);
                restore();
            });
        } else {
            // Still in _startMotion while the window becomes itself again: these changes are no Mutter effect
            // that should take its glass away (suspend).
            restore();
            this._startMotion.delete(window);
        }
        if (sync) this.sync();
    }

    /** nativeBackdrop.flyout {pid, name, size: {w, h}, rects: [{x, y, w, h}], rise}: the cards of the registered
     *  panel's open flyout that lie on glass, in the panel window's coordinates as GTK lays them out (size: that
     *  window as GTK sees it, so they map onto a stage of another scale); no rects: the flyout closed. rise (px):
     *  the cards are sliding up into place, the glass rises with them; riseAt (us, CLOCK_MONOTONIC as
     *  GLib.get_monotonic_time): the frame time the cards' slide began, so the glass keeps step with them although
     *  this message comes a frame or more later. Each name is its own layer: the toasts stay on glass whatever
     *  flyout opens or closes beside them. */
    flyout(args) {
        if (!Number.isSafeInteger(args.pid) || !this._has(args.pid, PANEL) || !GLASS_FLYOUTS.has(args.name))
            throw new Error(this._t('badIdentity'));
        const finite = value => typeof value === 'number' && Number.isFinite(value);
        const rects = Array.isArray(args.rects) && args.rects.length <= GLASS_AREAS ? args.rects : null;
        const size = args.size;
        if (!rects || (rects.length && !(size && finite(size.w) && finite(size.h) && size.w >= 1 && size.h >= 1)) ||
            !rects.every(r => r && [r.x, r.y, r.w, r.h].every(finite) && r.w >= 1 && r.h >= 1))
            throw new Error(this._t('badGlassArea'));
        let layers = this._flyouts.get(args.pid);
        if (rects.length) {
            if (!layers) this._flyouts.set(args.pid, layers = new Map());
            // An open flyout is one layer: the one opened before it is gone (the host closes one first).
            if (args.name !== 'toasts')
                for (const name of [...layers.keys()]) if (name !== 'toasts' && name !== args.name) layers.delete(name);
            layers.set(args.name, {
                name: args.name, size: { w: size.w, h: size.h },
                rects: rects.map(r => ({ x: r.x, y: r.y, w: r.w, h: r.h })),
                rise: finite(args.rise) ? Math.max(0, Math.min(64, args.rise)) : 0,
                riseAt: finite(args.riseAt) && args.riseAt > 0 ? args.riseAt : null
            });
        } else if (layers) {
            layers.delete(args.name);
            if (!layers.size) this._flyouts.delete(args.pid);
        }
        this.sync();
        return { rects: rects.length };
    }

    forget(pid) {
        // A native picker shares its app's PID. Retain the main window's registration
        // when that child closes; only the last eligible matching window releases it. The native shell
        // registers several identities under one pid: each is released by its own windows (D-G63).
        const identities = this._hosts.get(pid);
        if (identities) {
            const windows = this._windows().filter(w => w.get_pid() === pid);
            for (const identity of [...identities]) {
                if (windows.some(w => {
                    const id = windowIdentity(w), wt = w.get_window_type();
                    if (id === FILE_PICKER && identity === EXPLORER)
                        return [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG].includes(wt);
                    return id === identity && (wt === Meta.WindowType.NORMAL || identity === PANEL);
                }))
                    continue;
                // Resident Start hides its window on every close, which unmanages it on Wayland; the next open
                // brings a new window under the registration its page made once. Dropping it here left only the
                // first open with glass (D-G60).
                if (identity === START && GLib.file_test(`/proc/${pid}`, GLib.FileTest.EXISTS))
                    this._startPhase.set(pid, 'hidden');
                else
                    identities.delete(identity);
            }
            if (!identities.size) {
                this._hosts.delete(pid);
                this._darkHosts.delete(pid);
            }
        }
        if (!this._has(pid, START))
            this._startPhase.delete(pid);
        if (!this._has(pid, PANEL))
            this._flyouts.delete(pid);
        this.sync();
    }

    capabilities() {
        const available = this._enabled && this._available() && !this._userHighContrast;
        const windows = [];
        for (const window of this._windows()) {
            const pid = window.get_pid();
            const id = windowIdentity(window);
            const wt = window.get_window_type();
            if (!this._has(pid, registrationFor(id)) || (!id.endsWith('.Panel') && wt !== Meta.WindowType.NORMAL &&
                wt !== Meta.WindowType.DIALOG && wt !== Meta.WindowType.MODAL_DIALOG)) continue;
            const entry = this._entries.get(window);
            const kind = id.endsWith('.Panel') ? 'taskbar' : id === START ? 'start' : 'window';
            // Start's glass is translucent whenever it may be blurred, so it never switches while the menu opens.
            const blur = kind === 'start' ? this._startEligible() : Boolean(entry?.effect && !this._blurHold.has(window));
            windows.push({
                pid, kind, id, blur: Boolean(available && blur), shadow: Boolean(available && entry?.shadowOption),
                focused: global.display.focus_window === window,
                // The native app uses this to keep the correct window translucent during a move
                // even if GTK temporarily considers another window in the process active.
                movingTitle: blur && this._moving.has(window) ? window.get_title() : null
            });
        }
        for (const { window, monitor } of this._strips()) {
            const pid = window.get_pid();
            if (!this._has(pid, PANEL)) continue;
            windows.push({
                pid, kind: 'taskbar-secondary', monitor,
                blur: Boolean(available && this._entries.get(window)?.effect), shadow: false, focused: false
            });
        }
        // Hidden resident Start has no window, but its page keeps the translucent glass for the next open.
        for (const [pid, ids] of this._hosts) {
            if (ids.has(START) && !windows.some(w => w.pid === pid && w.kind === 'start'))
                windows.push({ pid, kind: 'start', blur: Boolean(available && this._startEligible()), shadow: false, focused: false });
            // The panel's flyout cards, like Start: translucent whenever they may be blurred, so a card never
            // switches look while its flyout opens.
            if (ids.has(PANEL))
                windows.push({ pid, kind: 'flyout', blur: Boolean(available && this._startEligible()), shadow: false, focused: false });
        }
        // Start hosts may leave their menu's rise and drop to the compositor (nativeBackdrop.start motion).
        // toastGlass: the panel may put its toasts on glass (flyout name "toasts").
        return {
            available, generation: this._generation, serial: this._serial, startMotion: true, toastGlass: true,
            windows
        };
    }

    _publish() {
        const state = this.capabilities();
        const fingerprint = JSON.stringify({ available: state.available, windows: state.windows });
        if (fingerprint === this._lastState) return;
        this._lastState = fingerprint;
        state.serial = ++this._serial;
        this._onChanged(state);
    }

    setMoving(window, moving) {
        if (!window || this._moving.has(window) === moving) return;
        if (moving) {
            if (!OWN_APPS.has(windowIdentity(window))) return;
            this._moving.add(window);
        } else {
            this._moving.delete(window);
        }
        // A grab can begin mid-fade, before any position or focus notification.
        this.sync();
    }

    isMoving(window) {
        return this._moving.has(window);
    }

    suspend(window) {
        // Start's own motion moves the window with its glass (_riseStart, _dropStart): nothing to suspend.
        if (this._startMotion.has(window)) return;
        // The panel skips transform notifications during a move. Hiding still ends the grab's exemption.
        this._moving.delete(window);
        // Actor notifications can arrive inside a compositor animation frame. Remove
        // synchronously; the coalesced sync may restore only a stable final frame.
        this._destroy(window);
        this._publish();
    }

    /** A window with a backdrop moved or changed size: invalidate the old shadow bounds. GNOME redraws only the damaged
     *  rectangle around the moving window, but the shadow (box-shadow) and the blur reach beyond it, so on real
     *  hardware the old shadow stayed and the rectangle showed as a box around it (Robin, 13-11: "schaduw
     *  blijft hangen", "boxed effect rondom de schaduw"). Blur my Shell's "hack level" does the same. */
    damage(window) {
        if (this._entries.has(window)) {
            global.stage.queue_redraw();
            this._queueSceneSync();
        }
    }

    /** Where the window is drawn: its visible frame when its size matches the actor (±2 px), the frame
     *  translated onto the actor's buffer during a CSD/popover shadow margin, or the actor bounds during a drag. */
    _rect(window, actor) {
        const r = window.get_frame_rect();
        if (this._fits(actor, r)) return { x: r.x, y: r.y, w: r.width, h: r.height };
        const [ax, ay] = actor.get_transformed_position();
        const [aw, ah] = actor.get_transformed_size();
        const buf = window.get_buffer_rect();
        if (r.width > 1 && r.height > 1 && buf.width > 0 && buf.height > 0 &&
            Math.abs(aw - buf.width) <= 2 && Math.abs(ah - buf.height) <= 2) {
            return { x: Math.round(ax + (r.x - buf.x)), y: Math.round(ay + (r.y - buf.y)), w: r.width, h: r.height };
        }
        return { x: Math.round(ax), y: Math.round(ay), w: Math.round(aw), h: Math.round(ah) };
    }

    /** No Mutter effect (map, minimize, fade) is scaling, sliding or fading the actor. */
    _stable(actor) {
        return actor.opacity === 255 && Math.abs(actor.scale_x - 1) <= 0.001 &&
            Math.abs(actor.scale_y - 1) <= 0.001 && Math.abs(actor.translation_x) <= 0.1 &&
            Math.abs(actor.translation_y) <= 0.1 && Math.abs(actor.translation_z) <= 0.1 &&
            Math.abs(actor.rotation_angle_z) <= 0.1;
    }

    /** The actor is where the window's frame is (±2 px). */
    _fits(actor, r) {
        const [ax, ay] = actor.get_transformed_position();
        const [aw, ah] = actor.get_transformed_size();
        return Math.abs(ax - r.x) <= 2 && Math.abs(ay - r.y) <= 2 &&
            Math.abs(aw - r.width) <= 2 && Math.abs(ah - r.height) <= 2;
    }

    _destroy(key) {
        this._blurHold.delete(key);
        const entry = this._entries.get(key);
        if (!entry) return;
        this._entries.delete(key);
        this._disconnectScene(entry);
        if (entry.effect) entry.scene.remove_effect(entry.effect);
        entry.effect = null;
        entry.outer.destroy();
    }

    _startEligible() {
        return this._options.blur && this._options.windowBlur && this._userTransparency && !this._userHighContrast;
    }

    _clearBlurHold() {
        this._blurHold.clear();
        if (this._blurHoldTimer) {
            GLib.Source.remove(this._blurHoldTimer);
            this._blurHoldTimer = 0;
        }
    }

    _scheduleBlurHold() {
        if (this._blurHoldTimer || !this._blurHold.size) return;
        const nowUs = GLib.get_monotonic_time();
        let nextUs = Infinity;
        for (const deadline of this._blurHold.values()) nextUs = Math.min(nextUs, deadline);
        const waitMs = Math.max(16, Math.ceil((nextUs - nowUs) / 1000) + 10);
        this._blurHoldTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, waitMs, () => {
            this._blurHoldTimer = 0;
            this.sync();
            if (this._blurHold.size) this._scheduleBlurHold();
            return GLib.SOURCE_REMOVE;
        });
    }

    _desired() {
        const desired = new Map();
        if (!this._enabled || !this._available() || !this._userTransparency || this._userHighContrast) return desired;
        const panel = this._panel();
        const geometry = this._geometry();
        const panelActor = panel?.get_compositor_private();
        if (panelActor?.mapped && panelActor.visible && geometry?.available && this._options.blur &&
            !this._options.taskbarAutoHide && !this._taskbarAutoHide() && !this._userAutoHide &&
            (!this._registeredOnly || this._has(panel.get_pid(), PANEL))) {
            // Never create a full-screen backdrop for the transparent Panel host.
            const h = Math.min(geometry.h, Math.max(1, geometry.barHeight));
            desired.set(panel, {
                window: panel, actor: panelActor, kind: 'taskbar',
                rect: { x: geometry.x, y: geometry.y + geometry.h - h, w: geometry.w, h }
            });
        }
        if (this._options.blur && !this._options.taskbarAutoHide && !this._taskbarAutoHide() && !this._userAutoHide) {
            // A taskbar of another monitor is its whole window: the backdrop is its frame.
            for (const { window } of this._strips()) {
                const actor = window.get_compositor_private();
                const r = window.get_frame_rect();
                if (!actor?.mapped || !actor.visible || r.width <= 1 || r.height <= 1 ||
                    (this._registeredOnly && !this._has(window.get_pid(), PANEL))) continue;
                desired.set(window, { window, actor, kind: 'strip', rect: { x: r.x, y: r.y, w: r.width, h: r.height } });
            }
        }
        if (this._startEligible()) {
            for (const window of this._windows()) {
                // Moving itself (_riseStart, _dropStart) Start keeps its glass while it drops, and has it from
                // its first picture on (the host reported it: no need to wait for Mutter's first-frame).
                const moving = this._startMotion.get(window);
                if (windowIdentity(window) !== START || !this._has(window.get_pid(), START) ||
                    (this._startPhase.get(window.get_pid()) !== 'open' && moving?.phase !== 'dropping') ||
                    window.minimized || window.get_window_type() !== Meta.WindowType.NORMAL) continue;
                const actor = window.get_compositor_private();
                const r = window.get_frame_rect();
                if (!actor?.mapped || !actor.visible || (!moving && ((!this._startReady(window) && !this._startRevealed.has(window)) || !this._stable(actor))) ||
                    r.width <= 1 || r.height <= 1) continue;
                desired.set(window, { window, actor, kind: 'start', rect: { x: r.x, y: r.y, w: r.width, h: r.height } });
            }
            // The cards of the panel's open flyout (nativeBackdrop.flyout), below the panel like its strip.
            const layers = panel && this._flyouts.get(panel.get_pid());
            if (layers && panelActor?.mapped && panelActor.visible && geometry?.available && this._has(panel.get_pid(), PANEL)) {
                const buffer = panel.get_buffer_rect();
                for (const glass of layers.values()) {
                    const sx = buffer.width / glass.size.w, sy = buffer.height / glass.size.h;
                    glass.rects.forEach((r, i) => {
                        const rect = {
                            x: Math.round(buffer.x + r.x * sx), y: Math.round(buffer.y + r.y * sy),
                            w: Math.round(r.w * sx), h: Math.round(r.h * sy)
                        };
                        const key = `flyout:${glass.name}:${i}`;
                        if (rect.w > 1 && rect.h > 1)
                            desired.set(key, {
                                key, name: glass.name, window: panel, actor: panelActor, kind: 'flyout',
                                rect, rise: Math.round(glass.rise * sy), riseAt: glass.riseAt
                            });
                    });
                }
            }
        }
        if ((this._options.blur && this._options.windowBlur) || this._options.shadows) {
            const nowUs = GLib.get_monotonic_time();
            const focusWin = global.display.focus_window;
            if (!this._options.blur || !this._options.windowBlur)
                this._clearBlurHold();
            for (const window of this._windows()) {
                const wt = window.get_window_type();
                const popup = isPopupType(wt);
                const owner = popup ? rootWindow(window) : window;
                const id = windowIdentity(owner);
                const allowedOwner = OWN_APPS.has(id) || (popup && SHELL_SURFACES.has(id));
                // The secondary desktop and taskbar share the Panel registration. Only
                // accept a popup when its root owner belongs to the same shell process.
                const registration = popup && (id === DESKTOP || id === STRIP) ? PANEL : registrationFor(id);
                if (!allowedOwner || (popup && window.get_pid() !== owner.get_pid()) ||
                    (this._registeredOnly && !this._has(window.get_pid(), registration)) ||
                    window.minimized || window.is_fullscreen() ||
                    (!popup && wt !== Meta.WindowType.NORMAL && wt !== Meta.WindowType.DIALOG && wt !== Meta.WindowType.MODAL_DIALOG) ||
                    !window.showing_on_its_workspace()) {
                    this._blurHold.delete(window);
                    continue;
                }
                const moving = !popup && this._moving.has(window);
                const active = popup || ((moving || focusWin === window) && !id.endsWith('.Search'));
                const existing = this._entries.get(window);
                if (active) {
                    this._blurHold.delete(window);
                } else if (!popup && this._options.blur && this._options.windowBlur &&
                    existing?.effect && !id.endsWith('.Search') && !this._blurHold.has(window)) {
                    this._blurHold.set(window, nowUs + FOCUS_BLUR_HOLD_MS * 1000);
                    this._scheduleBlurHold();
                }
                const deadline = this._blurHold.get(window);
                const held = Boolean(!active && deadline && deadline > nowUs);
                if (deadline && !held) this._blurHold.delete(window);
                const wantBlur = this._options.blur && this._options.windowBlur && (active || held);
                // Mutter marks side-by-side tiles as vertically maximized. Either maximized
                // axis sets xdg-toplevel tiled edges, which GTK's w11-square and cal-square follow.
                const squareFrame = !popup && (window.is_maximized() ||
                    window.maximized_vertically === true || window.maximized_horizontally === true);
                // The existing UI intentionally makes inactive Mica opaque once its fade settles.
                if (!wantBlur && (!this._options.shadows || squareFrame)) continue;
                const actor = window.get_compositor_private();
                if (!actor?.mapped || !actor.visible) {
                    this._blurHold.delete(window);
                    continue;
                }
                // A sibling shadow must never remain at the final frame while Mutter
                // scales, moves or fades its window. Suspend until the actor is stable,
                // except while the user is actively moving the window.
                if (!moving && !this._stable(actor)) {
                    this._blurHold.delete(window);
                    continue;
                }
                const rect = this._rect(window, actor);
                if (popup ? (rect.w < 48 || rect.h < 24) : (rect.w <= 1 || rect.h <= 1)) continue;
                desired.set(window, {
                    window, actor, kind: popup ? 'popup' : 'window', rect, wantBlur,
                    squareFrame, desktopPopup: popup && id === DESKTOP,
                });
            }
        } else {
            this._clearBlurHold();
        }
        return desired;
    }

    _new(item) {
        const names = {
            taskbar: 'win11-frosted-taskbar', strip: 'win11-frosted-strip', start: 'win11-frosted-start',
            flyout: 'win11-frosted-flyout', popup: 'win11-frosted-popup'
        };
        const outer = new St.Widget({ reactive: false, can_focus: false, name: names[item.kind] ?? 'win11-frosted-own-window' });
        const bar = item.kind === 'taskbar' || item.kind === 'strip';
        const backdrop = bar ? outer : new St.Widget({ reactive: false, can_focus: false });
        // Clip the full-screen source layers *inside* the refraction effect's
        // allocation. Its paint volume must stay exactly the size of the card.
        const scene = bar ? outer : new Clutter.Actor({ reactive: false, clip_to_allocation: true });
        if (!bar) {
            outer.add_child(backdrop);
            backdrop.add_child(scene);
            scene.add_constraint(new Clutter.BindConstraint({ source: backdrop, coordinate: Clutter.BindCoordinate.SIZE }));
        }
        // The refraction maps the glass's own rectangle: nothing of a card may reach beyond it.
        if (item.kind === 'flyout') outer.clip_to_allocation = true;
        const key = item.key ?? item.window;
        const entry = {
            outer, backdrop, scene, effect: null, refraction: null, focused: null, kind: item.kind,
            window: item.window, rect: null, layers: new Map(), places: new Map(),
        };
        entry.origin = () => this._origin(entry);
        this._entries.set(key, entry);
        this._created = (this._created ?? 0) + 1;
        if (item.kind === 'window' || item.kind === 'popup') {
            // The glass moves with its window in the layout pass (_place); so does the scene it shows (SceneLayer).
            const follow = () => {
                for (const layer of entry.layers.values()) layer.queue_relayout();
            };
            item.actor.connectObject('notify::x', follow, 'notify::y', follow,
                'notify::translation-x', follow, 'notify::translation-y', follow, outer);
        }
        outer.connect('destroy', () => {
            entry.flyoutTimeline?.stop();
            entry.flyoutTimeline = null;
            this._disconnectScene(entry, false);
            // A compositor shutdown can dispose the containing window group before
            // the extension's disable callback; never revisit an already dead actor.
            if (this._entries.get(key) === entry) {
                this._entries.delete(key);
            }
            entry.effect = null;
            entry.refraction = null;
        });
        return entry;
    }

    /** The top left corner of an entry's backdrop in its parent's coordinates, where the current layout pass puts
     *  it: includes any active translation so animated glass keeps its background layers locked to the scene. */
    _origin(entry) {
        const parent = entry.outer.get_parent();
        if (!parent) return null;
        const host = entry.boundTo ?? entry.outer;
        let [x, y] = host.get_position();
        x += host.translation_x;
        y += host.translation_y;
        if (entry.backdrop !== entry.outer) {
            const [bx, by] = entry.backdrop.get_position();
            x += bx + entry.backdrop.translation_x;
            y += by + entry.backdrop.translation_y;
        }
        return { parent, x, y };
    }

    /** Ask every background layer of `entry` to recompute its origin in the current layout pass. */
    _syncLayers(entry) {
        for (const layer of entry.layers.values()) layer.queue_relayout();
    }

    /** A window that some glass shows moved: its layers find their place again in this frame's layout pass. */
    _follow(source) {
        for (const entry of this._entries.values())
            entry.layers?.get(source)?.queue_relayout();
    }

    /** The glass lies below its window, with at most other glass of that window in between. */
    _below(entry, actor) {
        for (let next = entry.outer.get_next_sibling(); next; next = next.get_next_sibling()) {
            if (next === actor) return true;
            if (![...this._entries.values()].some(other => other.outer === next && other.window === entry.window))
                return false;
        }
        return false;
    }

    _queueSceneSync() {
        if (!this._enabled || this._sceneSyncId) return;
        this._sceneSyncId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._sceneSyncId = 0;
            this.sync();
            return GLib.SOURCE_REMOVE;
        });
    }

    _dropSource(source, destroyed = false) {
        const record = this._sources.get(source);
        if (!record) return;
        this._sources.delete(source);
        if (record.timer) GLib.Source.remove(record.timer);
        if (!destroyed) for (const id of record.signals) source.disconnect(id);
        record.content = null;
        // A layer of a destroyed window waits for the next sync; it no longer asks that window where it is.
        if (destroyed) for (const entry of this._entries.values()) {
            const place = entry.places?.get(source);
            if (place) place.source = null;
        }
    }

    _pruneSources() {
        const used = new Set([...this._entries.values()].flatMap(entry => [...(entry.layers?.keys() ?? [])]));
        for (const source of this._sources.keys()) if (!used.has(source)) this._dropSource(source);
    }

    _disconnectScene(entry, destroyLayers = true) {
        if (destroyLayers) for (const layer of entry.layers?.values() ?? []) layer.destroy();
        entry.layers?.clear();
        entry.places?.clear();
        this._pruneSources();
    }

    // Shell.BlurEffect paints the scene at a reduced resolution before blurring it.
    // Linear sampling can skip whole text strokes as the window moves by one pixel.
    // Large menus (including Start) can also shrink 4x. The narrow taskbar and
    // monitor strips keep their existing filters. Renew mipmaps on each snapshot.
    _setSceneContent(entry, layer, content) {
        if (entry.kind !== 'taskbar' && entry.kind !== 'strip' &&
            typeof layer.set_content_scaling_filters === 'function' &&
            Clutter.ScalingFilter?.TRILINEAR !== undefined) {
            let min = Clutter.ScalingFilter.LINEAR;
            const texture = content.get_texture?.();
            if (typeof texture?.set_auto_mipmap === 'function') {
                texture.set_auto_mipmap(true);
                min = Clutter.ScalingFilter.TRILINEAR;
            }
            layer.set_content_scaling_filters(min, Clutter.ScalingFilter.LINEAR);
        }
        layer.set_content(content);
    }

    _windowContent(source) {
        let record = this._sources.get(source);
        if (record) return record.content;
        record = { content: null, timer: 0, signals: [] };
        this._sources.set(source, record);
        const capture = () => {
            record.timer = 0;
            let content;
            try { content = source.paint_to_content(null); } catch { content = null; }
            if (content) {
                record.content = content;
                this._sourceCaptures++;
                for (const entry of this._entries.values()) {
                    const layer = entry.layers?.get(source);
                    if (layer) this._setSceneContent(entry, layer, content);
                }
            }
            return GLib.SOURCE_REMOVE;
        };
        const damaged = () => {
            if (!record.timer) record.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 33, capture);
        };
        record.signals.push(source.connect('damaged', damaged));
        for (const prop of ['x', 'y', 'width', 'height', 'scale-x', 'scale-y',
            'translation-x', 'translation-y', 'opacity', 'visible', 'mapped']) {
            const moves = prop === 'x' || prop === 'y' || prop === 'translation-x' || prop === 'translation-y';
            record.signals.push(source.connect(`notify::${prop}`, () => {
                if (prop === 'width' || prop === 'height') damaged();
                if (moves) this._follow(source);
                this._queueSceneSync();
            }));
        }
        record.signals.push(source.connect('destroy', () => {
            this._dropSource(source, true);
            this._queueSceneSync();
        }));
        capture();
        return record.content;
    }

    /** Compose desktop and visible windows below this client in their actual stacking order. Snapshots
     * inhibit culling; a covered client still supplies its complete pixels. Sibling glass and this client's
     * own pixels are never captured, so hover/dropdown redraws cannot feed back into their own blur. */
    _scene(entry, item, parent) {
        const desktops = this._windows().filter(w => windowIdentity(w) === DESKTOP &&
            w.get_compositor_private()?.mapped &&
            w.get_compositor_private().width > 0 && w.get_compositor_private().height > 0);
        const desktop = desktops.find(w => w.get_monitor() === item.window.get_monitor()) ?? desktops[0];
        const base = desktop?.get_compositor_private();
        if (!base) return false;
        const rect = entry.blurRect;
        const x0 = item.rect.x + rect.x, y0 = item.rect.y + rect.y;
        const children = parent.get_children();
        const target = children.indexOf(item.actor);
        if (target < 0) return false;
        const baseIdx = children.indexOf(base);
        const startPhase = item.kind === 'start' ? this._startMotion.get(item.window)?.phase : null;
        // Mutter can map a new Start actor below Desktop/existing windows until SYNC_STACK runs: compose all
        // normal non-above windows beneath Start on its opening frames so Frame 1 never flashes bare wallpaper.
        const startUnstacked = item.kind === 'start' && (target < baseIdx || startPhase === 'waiting' || startPhase === 'rising');
        const scan = startUnstacked ? children : children.slice(0, target);
        const desktopBand = item.kind === 'taskbar' || item.kind === 'strip';
        const desktopActors = new Set([base]);
        const sources = [base];
        if (!desktopBand) {
            for (const other of desktops) {
                const actor = other.get_compositor_private();
                if (!actor || actor === base) continue;
                const [x, y] = actor.get_transformed_position();
                const [width, height] = actor.get_transformed_size();
                if (x + width <= x0 || y + height <= y0 || x >= x0 + rect.w || y >= y0 + rect.h) continue;
                desktopActors.add(actor);
                sources.push(actor);
            }
        }
        for (let i = 0; i < scan.length; i++) {
            const actor = scan[i];
            const w = actor.meta_window;
            if (!w || desktopActors.has(actor) || w === item.window || !actor.mapped || !actor.visible ||
                !actor.opacity || w.minimized || !w.showing_on_its_workspace()) continue;
            const id = windowIdentity(w);
            if (id === DESKTOP) continue;
            if (startUnstacked && i > target &&
                (w.is_above() || w.get_window_type() === Meta.WindowType.DOCK || SHELL_SURFACES.has(id))) continue;
            const [x, y] = actor.get_transformed_position();
            const [width, height] = actor.get_transformed_size();
            if (x + width <= x0 || y + height <= y0 || x >= x0 + rect.w || y >= y0 + rect.h) continue;
            sources.push(actor);
        }
        entry.layers ??= new Map();
        entry.places ??= new Map();
        const used = new Set();
        for (const source of sources) {
            const content = this._windowContent(source);
            if (!content) continue;
            used.add(source);
            let layer = entry.layers.get(source);
            if (!layer) {
                layer = new Clutter.Actor({ reactive: false });
                this._setSceneContent(entry, layer, content);
                const place = new SceneLayer(entry, source);
                layer.add_constraint(place);
                entry.places.set(source, place);
                entry.layers.set(source, layer);
                entry.scene.add_child(layer);
            }
            const place = entry.places.get(source);
            const [x, y] = source.get_transformed_position();
            let [width, height] = source.get_transformed_size();
            if (source === base && desktopBand) {
                // Desktop actors stop at the workarea. Extend their edge under the taskbar.
                const zoom = Math.max(1, rect.w / width, rect.h / height);
                width *= zoom; height *= zoom;
                layer.set_position(-Math.max(0, Math.min(x0 - x, width - rect.w)),
                    -Math.max(0, Math.min(y0 - y, height - rect.h)));
                if (place) place.span = [Math.max(0, width - rect.w), Math.max(0, height - rect.h)];
            } else {
                layer.set_position(x - x0, y - y0);
                if (place) place.span = null;
            }
            layer.set_size(width, height);
            layer.opacity = source.opacity;
        }
        for (const [source, layer] of entry.layers) if (!used.has(source)) {
            layer.destroy(); entry.layers.delete(source); entry.places.delete(source);
        }
        const ordered = sources.filter(source => used.has(source)).map(source => entry.layers.get(source));
        for (let i = 0; i < ordered.length; i++)
            if (entry.scene.get_children()[i] !== ordered[i])
                entry.scene.set_child_at_index(ordered[i], i);
        entry.wallpaperKind = 'windows';
        return used.has(base);
    }

    // Restore only sibling order after Mutter restacks. Scene contents, lifecycle,
    // geometry and capability notifications remain the responsibility of sync().
    restack() {
        if (!this._enabled) return;
        for (const entry of this._entries.values()) {
            const actor = entry.window.get_compositor_private();
            const parent = actor?.get_parent();
            if (!parent || entry.outer.get_parent() !== parent) continue;
            if (!this._below(entry, actor))
                parent.set_child_below_sibling(entry.outer, actor);
        }
    }

    sync() {
        const desired = this._desired();
        for (const key of [...this._entries.keys()]) if (!desired.has(key)) this._destroy(key);
        for (const [key, item] of desired) {
            const parent = item.actor.get_parent();
            if (!parent) { this._destroy(key); continue; }
            const created = !this._entries.has(key);
            const entry = this._entries.get(key) ?? this._new(item);
            if (entry.outer.get_parent() !== parent) {
                entry.outer.get_parent()?.remove_child(entry.outer);
                parent.insert_child_below(entry.outer, item.actor);
            } else if (!this._below(entry, item.actor)) {
                parent.set_child_below_sibling(entry.outer, item.actor);
            }
            const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
            const focused = global.display.focus_window === item.window;
            this._place(entry, item, parent);
            const squareFlyout = item.kind === 'flyout' && item.name === 'taskview';
            const roundFlyout = item.kind === 'flyout' && ROUND_FLYOUTS.has(item.name);
            const popup = item.kind === 'popup';
            const shadowOn = this._options.shadows && (popup || (item.kind === 'window' && !item.squareFrame));
            // The primary desktop uses the 8 px context flyout. Its secondary-monitor
            // fallback is a distinct 2 px GTK popover (desktop.css, popover.dt-menu).
            const radius = item.kind === 'taskbar' || item.kind === 'strip' || squareFlyout || item.squareFrame ? 0
                : (item.kind === 'start' || (popup && !item.desktopPopup) || roundFlyout) ? 8 : 2;
            if (entry.focused !== focused || entry.shadowOption !== shadowOn || entry.square !== squareFlyout || entry.radius !== radius) {
                const shadow = shadowOn
                    ? (focused ? '0 8px 26px 0 rgba(0,0,0,0.34)' : '0 4px 14px 0 rgba(0,0,0,0.20)') : 'none';
                entry.outer.set_style(`background-color: rgba(28,28,28,0.01); border-radius: ${radius}px; box-shadow: ${shadow};`);
                entry.focused = focused;
                entry.shadowOption = shadowOn;
                entry.square = squareFlyout;
                entry.radius = radius;
            }
            // _desired accounts for move grabs and the focus fade. Keyboard focus alone only styles the shadow.
            const blurOn = (item.wantBlur ?? this._options.blur) && this._scene(entry, item, parent);
            if (!blurOn) this._disconnectScene(entry);
            const appGlass = item.kind === 'window';
            const targetRadius = Math.round(this._options.radius * scale * (appGlass ? 1.25 : 1));
            const dimming = appGlass && this._darkHosts.has(item.window.get_pid()) ? 0.3 : 0;
            if (blurOn && !entry.effect) {
                entry.effect = new Shell.BlurEffect({
                    mode: Shell.BlurMode.ACTOR,
                    radius: targetRadius, brightness: 1
                });
                entry.scene.add_effect_with_name('win11-frosted-backdrop', entry.effect);
                // The card's parent masks the already blurred child. Bars have square
                // corners and keep their original, single-actor effect chain.
                // Full-screen Task View keeps win11_edges zeroed (grain without edge bending).
                entry.refraction = edgeRefraction();
                entry.refractionKey = null;
                if (entry.refraction) entry.backdrop.add_effect_with_name(REFRACTION, entry.refraction);
                if (item.kind === 'start') {
                    // When the host leaves motion to the compositor, _riseStart/_dropStart move outer + actor together.
                    // An older host without startMotion falls back to rising the backdrop inside its outer box.
                    if (!this._startMoves.has(item.window.get_pid())) {
                        entry.outer.clip_to_allocation = true;
                        entry.backdrop.translation_y = START_RISE * scale;
                        entry.backdrop.ease({
                            translation_y: 0, duration: START_RISE_MS,
                            mode: Clutter.AnimationMode.EASE_OUT_EXPO
                        });
                    }
                } else if (item.kind === 'flyout' && created && item.rise > 0) {
                    // The card slides up and fades in (quick.css q-slide-in); its glass slides with it at full blur
                    // from the first frame (a fading glass let the sharp desktop through: the blur seemed to fade in),
                    // on the card's own curve and clock, keeping background layers fixed to the scene behind it.
                    entry.flyoutTimeline?.stop();
                    const rise = item.rise;
                    const nowUs = GLib.get_monotonic_time();
                    // GTK may stamp a frame a little ahead of now (its predicted presentation): the glass waits for it then.
                    const startUs = item.riseAt && item.riseAt - nowUs < 100000 ? item.riseAt : nowUs;
                    const at = () => Math.min(1, (GLib.get_monotonic_time() - startUs) / (FLYOUT_RISE_MS * 1000));
                    entry.outer.opacity = 255;
                    entry.outer.translation_y = rise * (1 - flyoutRise(at()));
                    this._syncLayers(entry);
                    const left = FLYOUT_RISE_MS - (nowUs - startUs) / 1000;
                    const tl = new Clutter.Timeline({ actor: item.actor, duration: Math.max(1, Math.round(left)) });
                    entry.flyoutTimeline = tl;
                    tl.connect('new-frame', () => {
                        if (entry.flyoutTimeline !== tl) return;
                        entry.outer.translation_y = rise * (1 - flyoutRise(at()));
                        this._syncLayers(entry);
                    });
                    tl.connect('completed', () => {
                        if (entry.flyoutTimeline !== tl) return;
                        entry.flyoutTimeline = null;
                        entry.outer.opacity = 255;
                        entry.outer.translation_y = 0;
                        this._syncLayers(entry);
                    });
                    tl.start();
                } else if (item.kind === 'popup' && created) {
                    entry.outer.opacity = 0;
                    entry.outer.show();
                    entry.outer.ease({ opacity: 255, duration: 110, mode: Clutter.AnimationMode.EASE_OUT_QUAD });
                }
            } else if (!blurOn && entry.effect) {
                entry.scene.remove_effect(entry.effect);
                if (entry.refraction) entry.backdrop.remove_effect(entry.refraction);
                entry.refraction = null;
                entry.effect = null;
            }
            if (entry.effect && entry.effect.radius !== targetRadius)
                entry.effect.radius = targetRadius;
            if (entry.refraction)
                this._refract(entry, item, scale, squareFlyout, radius, dimming);
            else if (entry.effect && Math.abs(entry.effect.brightness - (1 - dimming)) > 0.001)
                entry.effect.brightness = 1 - dimming;
            entry.outer.show();
        }
        // A flyout's rise belongs to the open that asked for it, not to glass made again later.
        for (const layers of this._flyouts.values()) for (const glass of layers.values()) glass.rise = 0;
        this._pruneSources();
        this._publish();
    }

    /** The refraction's uniforms for the entry's current size (refractionFor), set when they change: an app
     *  window's glass is its backdrop, inset within the window (_place). */
    _refract(entry, item, scale, square, cornerRadius, dimming) {
        const size = entry.blurRect ?? item.rect;
        const values = refractionFor(item.kind, size.w, size.h, scale, square, cornerRadius);
        values.win11_dimming = [dimming];
        const key = JSON.stringify(values);
        if (entry.refractionKey === key) return;
        entry.refractionKey = key;
        for (const [name, value] of Object.entries(values))
            setUniform(entry.refraction, name, value);
    }

    /** Position and size an entry's backdrop for item.rect (stage coordinates) inside its window's parent. */
    _place(entry, item, parent) {
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        // Keep backdrop flush to every frame (inset 0); REFRACTION_GLSL rounds the corners via win11_corner.
        const inset = 0;
        const blurRect = { x: inset, y: inset, w: item.rect.w - inset * 2, h: item.rect.h - inset * 2 };
        const canBind = item.kind === 'window' &&
            this._fits(item.actor, { x: item.rect.x, y: item.rect.y, width: item.rect.w, height: item.rect.h });
        if (canBind) {
            // An app window's shadow and glass are bound to its actor (Clutter.BindConstraint, as Rounded Window
            // Corners binds its shadow): Clutter moves and sizes them in the same layout pass as the window, so
            // nothing trails or stays behind during a drag (Robin, 13-11: "schaduw blijft soms hangen"). Before
            // that the extension moved them itself after each step (D-G60).
            if (entry.boundTo !== item.actor) {
                entry.outer.clear_constraints();
                entry.outer.add_constraint(new Clutter.BindConstraint({ source: item.actor, coordinate: Clutter.BindCoordinate.POSITION }));
                entry.outer.add_constraint(new Clutter.BindConstraint({ source: item.actor, coordinate: Clutter.BindCoordinate.SIZE }));
                entry.inner = new Clutter.BindConstraint({ source: entry.outer, coordinate: Clutter.BindCoordinate.SIZE });
                entry.backdrop.clear_constraints();
                entry.backdrop.add_constraint(entry.inner);
                entry.boundTo = item.actor;
            }
            entry.inner.offset = -2 * inset;
            entry.backdrop.set_position(inset, inset);
            entry.backdrop.remove_clip();
            entry.backdrop.clip_to_allocation = true;
            entry.rect = { ...item.rect };
            entry.blurRect = { ...blurRect };
            return;
        }
        if (entry.boundTo) {
            entry.outer.clear_constraints();
            entry.backdrop.clear_constraints();
            entry.boundTo = null;
            entry.inner = null;
        }
        const [ok, px, py] = parent.transform_stage_point(item.rect.x, item.rect.y);
        entry.outer.set_position(ok ? px : item.rect.x, ok ? py : item.rect.y);
        entry.outer.set_size(item.rect.w, item.rect.h);
        if (entry.backdrop !== entry.outer) {
            entry.backdrop.set_position(blurRect.x, blurRect.y);
            entry.backdrop.set_size(blurRect.w, blurRect.h);
        }
        entry.backdrop.set_clip(0, 0, blurRect.w, blurRect.h);
        entry.backdrop.clip_to_allocation = true;
        entry.rect = { ...item.rect };
        entry.blurRect = { ...blurRect };
    }

    status() {
        return {
            experimental: true, enabled: this._enabled, sources: this._sources.size, sourceCaptures: this._sourceCaptures, options: { ...this._options }, created: this._created ?? 0,
            entries: [...this._entries.values()].map(e => ({
                kind: e.kind, focused: e.focused,
                rect: e.boundTo ? live(e.outer) : e.rect, blurRect: e.blurRect, effect: Boolean(e.effect), refraction: Boolean(e.refraction), source: e.wallpaperKind ?? null, layers: e.layers?.size ?? 0, mode: e.effect?.mode ?? null, shadow: e.shadowOption,
                reactive: e.outer.reactive, clips: e.backdrop.clip_to_allocation
            }))
        };
    }

    disable() {
        this._enabled = false;
        this._clearBlurHold();
        this._moving.clear();
        for (const window of [...this._startMotion.keys()]) this._endStart(window, { sync: false });
        if (this._sceneSyncId) GLib.Source.remove(this._sceneSyncId);
        this._sceneSyncId = 0;
        for (const key of [...this._entries.keys()]) this._destroy(key);
        this._publish();
        this._hosts.clear();
        this._darkHosts.clear();
        this._flyouts.clear();
    }
}
