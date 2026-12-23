// SPDX-License-Identifier: MIT
// User Account Control in a GNOME session: the counterpart of native/shell/src/elevation.rs, the agent of a Hyprland
// session. Under GNOME, GNOME Shell stays the session's polkit authentication agent
// (resource:///org/gnome/shell/ui/components/polkitAgent.js). Its AuthenticationDialog is a system-modal
// ModalDialog that the compositor draws itself, with GNOME Shell's own keyboard grab, so no app can draw over it or
// imitate it; it keeps the whole conversation with polkit (the PolkitAgentSession, PAM's questions, the cookie).
// This module only restyles and relabels that dialog the way elevation.rs draws its own: the screen dimmed at 45 %,
// "Gebruikersaccountbeheer", the question, the app with polkit's icon, Meer details weergeven, "Voer het wachtwoord
// van … in om door te gaan.", the password, and Ja then Nee as Windows orders them. The texts are elevation.rs's
// (Win11's language, followed live), the look is native/shell/css/elevation.css (Win11's theme.mode and accent).
//
// polkitAgent.js exports only the agent, not the dialog class. The class is found when the agent adds a dialog to
// Main.layoutManager.modalDialogGroup: that happens inside ModalDialog._init, before the dialog's own _init runs, so
// the wrapped methods (_patch) are in place before the dialog binds them. GNOME's agent gets no polkit details
// (Shell.PolkitAuthenticationAgent's 'initiate' passes the action, message, icon, cookie and user names only), so
// the app line is polkit's message, as elevation.rs shows it whenever polkit names no program.
//
// Every change is checked before it is made (partsOf, _patch): a GNOME Shell whose dialog lacks a part keeps its
// own dialog untouched. disable() undoes all of it, also on a dialog that is open (GNOME Shell disables extensions
// while the screen is locked; the dialog then waits hidden, and enable() restyles it again after the unlock).
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as ModalDialog from 'resource:///org/gnome/shell/ui/modalDialog.js';

// i18n: pairs (tools/i18n/check_pairs.py): the texts of native/shell/src/elevation.rs, word for word.
const TEXT = {
    caption: {nl: 'Gebruikersaccountbeheer', en: 'User Account Control'},
    question: {nl: 'Wil je toestaan dat deze app wijzigingen aanbrengt op je apparaat?',
        en: 'Do you want to allow this app to make changes to your device?'},
    more: {nl: 'Meer details weergeven', en: 'Show more details'},
    fewer: {nl: 'Minder details weergeven', en: 'Show fewer details'},
    action: {nl: 'Actie: {action}', en: 'Action: {action}'},
    enterPassword: {nl: 'Voer het wachtwoord van {name} in om door te gaan.',
        en: 'To continue, enter the password for {name}.'},
    password: {nl: 'Wachtwoord', en: 'Password'},
    yes: {nl: 'Ja', en: 'Yes'},
    no: {nl: 'Nee', en: 'No'},
    incorrect: {nl: 'Het wachtwoord is onjuist. Probeer het opnieuw.', en: 'The password is incorrect. Try again.'},
    notAsked: {nl: 'Er kon niet om het wachtwoord worden gevraagd. Probeer het opnieuw.',
        en: 'Couldn’t ask for the password. Try again.'},
};
// What AuthenticationDialog must have before anything is patched (GNOME Shell 50 and 51).
const DIALOG_METHODS = ['_initiateSession', '_onSessionRequest', '_onSessionCompleted', '_onEntryActivate',
    '_onUserChanged', 'cancel'];
// PAM's own words for the password, as polkitAgent.js recognises them before it shows its own 'Password'.
const PASSWORD_PROMPTS = new Set(['Password:', 'Password: ']);
// polkit's icon of the requests still open, by cookie: the agent's 'initiate' gives it, the dialog does not keep it.
const MAX_ICONS = 8;

// GNOME binds the wrapped methods in the dialog's _init, so a dialog keeps the wrappers of the ElevationPrompt that
// was enabled when it opened, also through disable() and a later enable() (a screen lock): they reach whichever
// ElevationPrompt is enabled now, and pass straight through while none is.
let current = null;
const asked = new WeakMap();    // dialog → PAM asked something in this try
const requests = new WeakMap(); // dialog → PAM's last question

/** GNOME Shell's polkit dialog, part by part; null when one is missing or not what GNOME Shell 50 and 51 have. */
export function partsOf(dialog) {
    if (!(dialog instanceof ModalDialog.ModalDialog))
        return null;
    const box = dialog.dialogLayout?._dialog;
    const {contentLayout: content, buttonLayout: buttons, _lightbox: lightbox} = dialog;
    const {_passwordEntry: entry, _okButton: ok, _cancelButton: cancel, _userAvatar: avatar} = dialog;
    const {_errorMessageLabel: error, _infoMessageLabel: info, _nullMessageLabel: spacer} = dialog;
    if (!(box instanceof St.BoxLayout) || !(content instanceof St.BoxLayout) || !(buttons instanceof St.Widget) ||
        !(buttons.layout_manager instanceof Clutter.BoxLayout) || !(entry instanceof St.PasswordEntry) ||
        !(ok instanceof St.Button) || !(cancel instanceof St.Button) || !(avatar instanceof St.Widget) ||
        ![error, info, spacer].every(label => label instanceof St.Label) || !(lightbox instanceof St.Widget) ||
        typeof dialog.actionId !== 'string' || typeof dialog.message !== 'string')
        return null;
    const userBox = avatar.get_parent();
    const passwordBox = entry.get_parent();
    const body = passwordBox?.get_parent();
    const header = content.get_first_child();
    if (ok.get_parent() !== buttons || cancel.get_parent() !== buttons || !body || body.get_parent() !== content ||
        userBox?.get_parent() !== body || error.get_parent()?.get_parent() !== passwordBox || !header || header === body)
        return null;
    return {box, content, buttons, lightbox, entry, ok, cancel, error, info, spacer, userBox, passwordBox, body, header,
        // the vignette ModalDialog dims with (lightbox.js RadialShaderEffect); absent, GNOME's own dim stays
        radial: lightbox.get_effect('radial')};
}

function label(styleClass, text = '') {
    const actor = new St.Label({style_class: styleClass, text, x_expand: true});
    actor.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
    actor.clutter_text.line_wrap = true;
    actor.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
    return actor;
}

// elevation.rs's labels wrap at 50 characters (GtkLabel max-width-chars)
const MAX_WIDTH_CHARS = 50;

/** The width GTK 4 gives a wrapping GtkLabel that is not stretched (the app's name beside its icon): as narrow as it
 *  can be without more lines than at max-width-chars, so a long name breaks into even lines. -1 for one line. */
function balancedWidth(actor) {
    const text = actor.clutter_text;
    // the theme node's font (const): ClutterText.get_font_description() lacks (transfer none), so GJS would free the
    // actor's own description
    const font = actor.get_theme_node().get_font();
    const layout = text.create_pango_layout(actor.text);
    layout.set_font_description(font);
    layout.set_wrap(Pango.WrapMode.WORD_CHAR);
    const metrics = layout.get_context().get_metrics(font, null);
    const char = Math.max(metrics.get_approximate_char_width(), metrics.get_approximate_digit_width());
    let high = Math.ceil(char * MAX_WIDTH_CHARS / Pango.SCALE);
    layout.set_width(high * Pango.SCALE);
    const lines = layout.get_line_count();
    if (lines < 2)
        return -1;
    let low = 1;
    while (low < high) {
        const mid = (low + high) >> 1;
        layout.set_width(mid * Pango.SCALE);
        if (layout.get_line_count() <= lines)
            high = mid;
        else
            low = mid + 1;
    }
    return high;
}

/* ------------------------------------------------------------ the accent (native/shell/src/theme.rs) */

const toLinear = c => (c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
const fromLinear = c => 255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
const hex = rgb => `#${rgb.map(v => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, '0')).join('')}`;
const rgbOf = text => [1, 3, 5].map(i => parseInt(text.slice(i, i + 2), 16));

function oklch(text) {
    const [r, g, b] = rgbOf(text).map(toLinear);
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, Math.hypot(a, bb),
        (Math.atan2(bb, a) * 180 / Math.PI + 360) % 360];
}

function linearOf(l, c, h) {
    const [a, b] = [c * Math.cos(h * Math.PI / 180), c * Math.sin(h * Math.PI / 180)];
    const l3 = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const m3 = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const s3 = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
        -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
        -0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3];
}

function fromOklch(l, c, h) {
    l = Math.min(1, Math.max(0, l));
    const inGamut = rgb => rgb.every(v => v >= -0.0005 && v <= 1.0005);
    let rgb = linearOf(l, c, h);
    if (!inGamut(rgb)) {
        let [lo, hi] = [0, c];
        for (let i = 0; i < 22; i++) {
            const mid = (lo + hi) / 2;
            if (inGamut(linearOf(l, mid, h))) lo = mid; else hi = mid;
        }
        rgb = linearOf(l, lo, h);
    }
    return hex(rgb.map(v => fromLinear(Math.min(1, Math.max(0, v)))));
}

/** theme.rs accent_palette: the fills of the accent in dark mode (light 2, light 3) and light mode (dark 1, dark 2). */
export function palette(accent) {
    const base = /^#[0-9a-f]{6}$/i.test(accent ?? '') ? accent.toLowerCase() : '#0078d4';
    if (base === '#0078d4' || base === '#0067c0')
        return {light2: '#4cc2ff', light3: '#99ebff', dark1: '#0067c0', dark2: '#003e92'};
    const [l, c, h] = oklch(base);
    const make = (lightness, chroma) => fromOklch(Math.min(0.97, Math.max(0.12, lightness)), c * chroma, h);
    const up = k => l + (0.95 - l) * k;
    return {light2: make(Math.max(up(0.55), 0.72), 0.86), light3: make(Math.max(up(0.85), 0.86), 0.55),
        dark1: make(Math.min(l * 0.91, 0.6), 0.97), dark2: make(Math.min(l * 0.68, 0.47), 0.9)};
}

/** color-mix(in srgb, fill 90%, black), the hover of elevation.css's accent button (desktop.css dt-btn--accent). */
const darker = fill => hex(rgbOf(fill).map(v => v * 0.9));

/** The accent rules of the dialog, for the generated stylesheet (extension.js AccentPreview): the rest is in
 *  stylesheet.css, which cannot know Win11's accent. */
export function accentCss(accent) {
    const p = palette(accent);
    const card = '.modal-dialog.winp-uac', light = '.modal-dialog.winp-uac.winp-uac-light';
    // more specific than stylesheet.css's .winp-uac-button rules, whatever order St loads the two files in; its
    // :insensitive rules are more specific still
    const yes = '.modal-dialog-button-box StButton.modal-dialog-button.winp-uac-button.winp-uac-yes';
    const entry = 'StEntry.prompt-dialog-password-entry.winp-uac-entry:focus';
    return [
        `${card} ${yes} { background-color: ${p.light2}; color: #000000; border-color: transparent; }`,
        `${card} ${yes}:hover, ${card} ${yes}:active { background-color: ${darker(p.light2)}; }`,
        `${light} ${yes} { background-color: ${p.dark1}; color: #ffffff; }`,
        `${light} ${yes}:hover, ${light} ${yes}:active { background-color: ${darker(p.dark1)}; }`,
        `${card} ${entry} { box-shadow: inset 0 -2px 0 ${p.light2} !important; }`,
        `${light} ${entry} { box-shadow: inset 0 -2px 0 ${p.dark1} !important; }`,
        `${card} .winp-uac-link { color: ${p.light3}; }`,
        `${light} .winp-uac-link { color: ${p.dark2}; }`,
    ].join('\n') + '\n';
}

/* ------------------------------------------------------------ one restyled dialog */

class Restyled {
    constructor(owner, dialog, parts, icon) {
        this._owner = owner;
        this._dialog = dialog;
        this._parts = parts;
        this._undo = [];
        this._open = false;
        this._hintOurs = false;
        this._gnomeHint = null;
        this._errorKey = null;
        this._errorText = null;
        this._gnomeError = null;
        this._balancing = false;
        try {
            const p = parts;

            this._addClass(p.box, 'winp-uac');
            this._undo.push(() => p.box.remove_style_class_name('winp-uac-light'));
            // GNOME's "Authentication Required" and polkit's message make way for Windows' caption and question
            this._hide(p.header);
            this._caption = label('winp-uac-caption');
            this._question = label('winp-uac-question');
            const head = new St.BoxLayout({style_class: 'winp-uac-head', orientation: Clutter.Orientation.VERTICAL,
                x_expand: true});
            head.add_child(this._caption);
            head.add_child(this._question);
            p.content.insert_child_above(head, p.header);
            this._own(head);

            // the app, Meer details weergeven and whose password, above GNOME's password box; its avatar goes
            this._addClass(p.body, 'winp-uac-body');
            this._hide(p.userBox);
            const app = new St.BoxLayout({style_class: 'winp-uac-app-row', x_expand: true});
            this._icon = new St.Icon({style_class: 'winp-uac-icon', icon_size: 32, y_align: Clutter.ActorAlign.START});
            this.setIcon(icon);
            const names = new St.BoxLayout({style_class: 'winp-uac-names', orientation: Clutter.Orientation.VERTICAL});
            this._app = label('winp-uac-app', dialog.message);
            this._app.connect('style-changed', () => this._balance(false));
            names.add_child(this._app);
            // the balanced width goes on the box: a vertical box asks its children's height for its own width
            this._names = names;
            app.add_child(this._icon);
            app.add_child(names);
            this._toggle = new St.Button({style_class: 'winp-uac-link', can_focus: true, x_align: Clutter.ActorAlign.START});
            this._toggle.connect('clicked', () => {
                this._open = !this._open;
                this._action.visible = this._open;
                this.relabel();
            });
            // always shown, as elevation.rs's Revealer is: the body's spacing stays the same when it is closed
            const details = new St.BoxLayout({style_class: 'winp-uac-details', orientation: Clutter.Orientation.VERTICAL});
            this._action = label('winp-uac-meta');
            this._action.visible = false;
            details.add_child(this._action);
            this._prompt = label('winp-uac-prompt');
            for (const actor of [app, this._toggle, details, this._prompt]) {
                p.body.insert_child_below(actor, p.passwordBox);
                this._own(actor);
            }

            // the password box and PAM's messages under it
            this._addClass(p.passwordBox, 'winp-uac-password');
            this._addClass(p.entry, 'winp-uac-entry');
            const align = p.entry.x_align;
            p.entry.x_align = Clutter.ActorAlign.FILL;
            this._undo.push(() => (p.entry.x_align = align));
            this._addClass(p.error, 'winp-uac-error');
            this._addClass(p.info, 'winp-uac-info');
            this._addClass(p.spacer, 'winp-uac-spacer');

            // Ja (the accent) before Nee, as Windows orders them; GNOME has Cancel before Authenticate
            const labels = [p.ok.label, p.cancel.label];
            this._undo.push(() => ([p.ok.label, p.cancel.label] = labels));
            this._addClass(p.buttons, 'winp-uac-footer');
            this._addClass(p.ok, 'winp-uac-button');
            this._addClass(p.ok, 'winp-uac-yes');
            this._addClass(p.cancel, 'winp-uac-button');
            const layout = p.buttons.layout_manager;
            const spacing = layout.spacing;
            layout.spacing = 8;
            this._undo.push(() => (layout.spacing = spacing));
            if (p.buttons.get_children().indexOf(p.ok) > p.buttons.get_children().indexOf(p.cancel)) {
                p.buttons.set_child_below_sibling(p.ok, p.cancel);
                this._undo.push(() => p.buttons.set_child_above_sibling(p.ok, p.cancel));
            }
            // Ja stays active while the password box is, as elevation.rs's Yes and Windows' are: GNOME's Authenticate
            // waits for a typed password, Ja with an empty box asks PAM all the same (answerEmpty). Undone last:
            // GNOME's own rule again, Authenticate only with something typed.
            this._undo.push(() => {
                if (p.entry.visible && p.entry.reactive)
                    p.ok.reactive = p.entry.get_text().length > 0;
            });
            const keepYes = () => {
                if (!p.ok.reactive && p.entry.visible && p.entry.reactive)
                    p.ok.reactive = true;
            };
            for (const [actor, signal] of [[p.ok, 'notify::reactive'], [p.entry, 'notify::reactive'],
                [p.entry, 'notify::visible']]) {
                const id = actor.connect(signal, keepYes);
                this._undo.push(() => actor.disconnect(id));
            }
            keepYes();

            // an even dim over the whole screen (elevation.css .uac-backdrop) instead of GNOME's vignette
            if (p.radial) {
                const enabled = p.radial.enabled;
                p.radial.enabled = false;
                this._undo.push(() => (p.radial.enabled = enabled));
                this._addClass(p.lightbox, 'winp-uac-dim');
            }

            // whose password: the account's full name once AccountsService has it, as elevation.rs's user_name
            const user = dialog._user;
            if (user instanceof GObject.Object) {
                const ids = ['notify::is-loaded', 'changed'].map(signal => user.connect(signal, () => this.relabel()));
                this._undo.push(() => ids.forEach(id => user.disconnect(id)));
            }

            this.retheme();
            this.relabel();
            this._balance(true);
        } catch (error) {
            // GNOME's dialog as it was, rather than half restyled
            this.undo();
            throw error;
        }
    }

    /** @param {boolean} style compute the label's style first (not from its own style-changed: that emits it) */
    _balance(style) {
        if (this._balancing || !this._app.get_stage())
            return;
        this._balancing = true;
        try {
            if (style)
                this._app.ensure_style();
            const width = balancedWidth(this._app);
            if (this._names.width !== width)
                this._names.width = width;
        } finally {
            this._balancing = false;
        }
    }

    _addClass(actor, name) {
        if (actor.has_style_class_name(name))
            return;
        actor.add_style_class_name(name);
        this._undo.push(() => actor.remove_style_class_name(name));
    }

    _hide(actor) {
        if (!actor.visible)
            return;
        actor.hide();
        this._undo.push(() => actor.show());
    }

    _own(actor) {
        this._undo.push(() => actor.destroy());
    }

    _name() {
        const user = this._dialog._user;
        const full = user?.is_loaded ? (user.get_real_name() ?? '').trim() : '';
        let login = '';
        try {
            login = this._dialog._identityToAuth?.get_name?.() ?? '';
        } catch { /* a dialog without an identity: the user's own name below */ }
        return full || (user?.is_loaded ? user.get_user_name() : '') || login || GLib.get_user_name();
    }

    setIcon(iconName) {
        this._icon.icon_name = iconName || 'dialog-password';
    }

    relabel() {
        const t = (key, params) => this._owner._t(key, params);
        const p = this._parts;
        this._caption.text = t('caption');
        this._question.text = t('question');
        this._toggle.label = t(this._open ? 'fewer' : 'more');
        this._action.text = t('action', {action: this._dialog.actionId});
        this._prompt.text = t('enterPassword', {name: this._name()});
        p.ok.label = t('yes');
        p.cancel.label = t('no');
        if (this._hintOurs)
            p.entry.hint_text = t('password');
        if (this._errorKey && p.error.text === this._errorText) {
            this._errorText = t(this._errorKey);
            p.error.text = this._errorText;
        }
    }

    retheme() {
        const light = this._owner._settings()?.theme?.mode === 'light';
        if (light)
            this._parts.box.add_style_class_name('winp-uac-light');
        else
            this._parts.box.remove_style_class_name('winp-uac-light');
    }

    /** GNOME has just shown PAM's question (polkitAgent.js _onSessionRequest, after its own hint text). */
    requested(request) {
        const entry = this._parts.entry;
        this._hintOurs = PASSWORD_PROMPTS.has(request);
        if (this._hintOurs) {
            this._gnomeHint = entry.hint_text;
            entry.hint_text = this._owner._t('password');
        }
    }

    /** Ja or Enter with the password box empty, where polkitAgent.js _onEntryActivate does nothing: answer PAM with
     *  it, as elevation.rs does (an account without a password gets in, any other hears the password is wrong).
     *  The rest is what _onEntryActivate does with a typed password. False when PAM is not asking. */
    answerEmpty() {
        const p = this._parts;
        const session = this._dialog._session;
        if (p.entry.get_text() !== '' || !p.entry.visible || !p.entry.reactive || typeof session?.response !== 'function')
            return false;
        p.entry.reactive = false;
        p.ok.reactive = false;
        session.response('');
        p.error.hide();
        p.info.hide();
        p.spacer.show();
        return true;
    }

    /** A try failed and GNOME has just put its "Sorry, that didn't work" up (PAM said nothing of its own): say it as
     *  elevation.rs does, whether a password was asked for or the try could not even ask. */
    failed(asked) {
        const error = this._parts.error;
        this._gnomeError = error.text;
        this._errorKey = asked ? 'incorrect' : 'notAsked';
        this._errorText = this._owner._t(this._errorKey);
        error.text = this._errorText;
    }

    undo() {
        const p = this._parts;
        if (this._hintOurs && this._gnomeHint !== null)
            p.entry.hint_text = this._gnomeHint;
        if (this._errorKey && p.error.text === this._errorText)
            p.error.text = this._gnomeError ?? '';
        for (const step of this._undo.reverse()) {
            try {
                step();
            } catch (error) {
                console.error(`WinPoint UAC: undo: ${error.message}`);
            }
        }
        this._undo = [];
    }
}

/* ------------------------------------------------------------ the module */

export class ElevationPrompt {
    /** @param {() => string} language Win11's language; @param {() => object} settings Win11's settings.json */
    constructor(language, settings) {
        this._language = language;
        this._settings = settings;
        this._records = new Map();   // dialog → Restyled
        this._pending = new Map();   // dialog → idle source: restyled once its _init has run
        this._icons = new Map();     // cookie → polkit's icon name
        this._proto = null;
        this._originals = null;
        this._wrappers = null;
        this._group = null;
        this._groupId = 0;
        this._agent = null;
        this._initiateId = 0;
    }

    _t(key, params = {}) {
        const language = this._language() === 'en' ? 'en' : 'nl';
        return (TEXT[key][language] ?? TEXT[key].nl)
            .replace(/\{(\w+)\}/g, (all, name) => Object.hasOwn(params, name) ? String(params[name]) : all);
    }

    enable() {
        const group = Main.layoutManager?.modalDialogGroup;
        if (!(group instanceof Clutter.Actor) || !GObject.signal_lookup('child-added', Clutter.Actor.$gtype)) {
            console.warn('WinPoint UAC: no modal dialog group in this GNOME Shell; its own polkit dialog stays');
            return;
        }
        current = this;
        this._group = group;
        this._groupId = group.connect('child-added', (_group, actor) => this._seen(actor, false));
        this._watchAgent();
        // a dialog that waited while the screen was locked (and the extension disabled)
        for (const actor of group.get_children())
            this._seen(actor, true);
    }

    disable() {
        for (const [dialog, id] of this._pending) {
            GLib.source_remove(id);
            dialog.disconnectObject(this);
        }
        this._pending.clear();
        if (this._groupId)
            this._group.disconnect(this._groupId);
        this._group = null;
        this._groupId = 0;
        if (this._initiateId)
            this._agent.disconnect(this._initiateId);
        this._agent = null;
        this._initiateId = 0;
        for (const [dialog, record] of this._records) {
            record.undo();
            dialog.disconnectObject(this);
        }
        this._records.clear();
        this._icons.clear();
        if (this._proto) {
            // a later patch on top of ours keeps our wrapper, which passes straight through once no dialog is ours
            for (const [name, original] of Object.entries(this._originals)) {
                if (this._proto[name] === this._wrappers[name])
                    this._proto[name] = original;
            }
        }
        this._proto = this._originals = this._wrappers = null;
        if (current === this)
            current = null;
    }

    /** Win11's language changed: the open dialog says it in the new one. */
    relabel() {
        for (const record of this._records.values())
            record.relabel();
    }

    /** Win11's theme changed. */
    retheme() {
        for (const record of this._records.values())
            record.retheme();
    }

    /** polkit's icon for each request (Shell.PolkitAuthenticationAgent 'initiate'; the dialog does not keep it). */
    _watchAgent() {
        const agent = Main.componentManager?._allComponents?.polkitAgent;
        if (this._agent || !(agent instanceof GObject.Object) || !GObject.signal_lookup('initiate', agent.constructor.$gtype))
            return;
        this._agent = agent;
        this._initiateId = agent.connect('initiate', (_agent, _action, _message, iconName, cookie) => {
            if (typeof cookie !== 'string')
                return;
            this._icons.set(cookie, typeof iconName === 'string' ? iconName : '');
            while (this._icons.size > MAX_ICONS)
                this._icons.delete(this._icons.keys().next().value);
            for (const [dialog, record] of this._records) {
                if (dialog._cookie === cookie)
                    record.setIcon(iconName);
            }
        });
    }

    _seen(actor, constructed) {
        const proto = Object.getPrototypeOf(actor);
        if (proto?.constructor?.name !== 'AuthenticationDialog' || !(actor instanceof ModalDialog.ModalDialog) ||
            this._records.has(actor) || this._pending.has(actor) || !this._patch(proto))
            return;
        this._watchAgent();
        if (constructed) {
            this._restyle(actor);
            return;
        }
        // still inside ModalDialog._init: restyle once the dialog's own _init has run, before it is drawn
        const id = GLib.idle_add(GLib.PRIORITY_HIGH, () => {
            this._pending.delete(actor);
            actor.disconnectObject(this);
            this._restyle(actor);
            return GLib.SOURCE_REMOVE;
        });
        this._pending.set(actor, id);
        actor.connectObject('destroy', () => {
            GLib.source_remove(this._pending.get(actor));
            this._pending.delete(actor);
        }, this);
    }

    _restyle(dialog) {
        const parts = partsOf(dialog);
        if (!parts) {
            console.warn('WinPoint UAC: this GNOME Shell polkit dialog is laid out differently; it keeps its own look');
            return;
        }
        let record;
        try {
            record = new Restyled(this, dialog, parts, this._icons.get(dialog._cookie));
        } catch (error) {
            console.error(`WinPoint UAC: ${error.message}`);
            return;
        }
        this._records.set(dialog, record);
        const request = requests.get(dialog);
        if (request !== undefined)
            record.requested(request);
        dialog.connectObject('destroy', () => {
            this._records.delete(dialog);
            this._icons.delete(dialog._cookie);
        }, this);
    }

    /** Wrap the AuthenticationDialog methods whose text or state the restyle needs; false (and nothing patched)
     *  when the class lacks one of the methods GNOME Shell 50 and 51 have. */
    _patch(proto) {
        if (this._proto)
            return this._proto === proto;
        if (!DIALOG_METHODS.every(name => typeof proto[name] === 'function')) {
            console.warn('WinPoint UAC: this GNOME Shell polkit dialog has other methods; it keeps its own look');
            return false;
        }
        const originals = {
            _initiateSession: proto._initiateSession,
            _onSessionRequest: proto._onSessionRequest,
            _onSessionCompleted: proto._onSessionCompleted,
            _onEntryActivate: proto._onEntryActivate,
        };
        const wrappers = {
            // a new try (the first, after a failure, or after Yes for an account without a password)
            _initiateSession(...args) {
                asked.delete(this);
                return originals._initiateSession.apply(this, args);
            },
            // PAM asks: GNOME shows its question and the password box; the password's hint in Win11's language
            _onSessionRequest(session, request, ...rest) {
                const result = originals._onSessionRequest.call(this, session, request, ...rest);
                asked.set(this, true);
                requests.set(this, request);
                current?._records.get(this)?.requested(request);
                return result;
            },
            // a try ended: GNOME's "Sorry, that didn't work. Please try again." becomes elevation.rs's text
            _onSessionCompleted(session, gained, ...rest) {
                const record = current?._records.get(this);
                const shown = this._errorMessageLabel?.visible;
                const wasAsked = asked.get(this) === true;
                const result = originals._onSessionCompleted.call(this, session, gained, ...rest);
                if (record && !gained && !shown && this._errorMessageLabel?.visible)
                    record.failed(wasAsked);
                return result;
            },
            // Ja or Enter: with the password box empty GNOME does nothing, elevation.rs answers PAM all the same
            _onEntryActivate(...args) {
                if (current?._records.get(this)?.answerEmpty())
                    return undefined;
                return originals._onEntryActivate.apply(this, args);
            },
        };
        for (const wrapper of Object.values(wrappers))
            Object.defineProperty(wrapper, 'winpointUac', {value: true});
        Object.assign(proto, wrappers);
        this._proto = proto;
        this._originals = originals;
        this._wrappers = wrappers;
        return true;
    }
}
