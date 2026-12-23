"""User Account Control on GNOME (extension/elevation.js): GNOME Shell stays the polkit agent, its dialog asks as the
Hyprland one does (native/shell/src/elevation.rs).

The private session has no polkitd, so lib/fake_polkit.py stands in for it (the Authority on the private system bus,
polkit-agent-helper-1's socket in the sandbox's own /run, pkexec's authorization step); GNOME Shell's polkit agent
is registered with it again (Main.componentManager's polkitAgent: disable(), enable()). The password is a fixture
value only that helper accepts. Checks:

1. Dutch: `pkexec /bin/true` opens the dialog restyled: Gebruikersaccountbeheer, the question, polkit's message as
   the app, Meer details weergeven, "Voer het wachtwoord van <user> in om door te gaan.", the hint Wachtwoord, Ja
   then Nee, an even dim instead of GNOME's vignette, the password box focused; no GNOME title, Cancel or
   Authenticate. Ja is active, in the accent, with the password box still empty (elevation.rs's Yes; GNOME's
   Authenticate waits for a typed password). polkit's message wraps as elevation.rs's GtkLabel does (max-width-chars
   50, even lines). Meer details weergeven shows the action. (uac-prompt.nl, uac-details.nl)
2. Ja with the password box empty answers PAM with it, as elevation.rs does: "Het wachtwoord is onjuist. Probeer het
   opnieuw." and the password is asked again. A wrong password: the same text and another try at the helper; typed,
   Ja is the accent button; the right password and a click on Ja authorize: pkexec runs /bin/true. (uac-wrong.nl,
   uac-typed.nl)
3. Escape and a click on Nee cancel: pkexec ends as dismissed (126). A long command's message breaks into even lines.
   (uac-long.nl)
4. Win11's language switched to English while a dialog is open: the open dialog relabels (User Account Control, Yes,
   No, Password, the English wrong-password text); then light mode. (uac-prompt.en, uac-wrong.en, uac-light.en)
5. Disabling the extension while a dialog is open restores GNOME's own dialog in place (its title, Cancel before
   Authenticate, its hint, its vignette, Authenticate inactive while the box is empty); enabling it restyles the same dialog again, as after a screen lock.
   (gnome-restored, uac-reenabled)
6. With the extension disabled a new request gets GNOME's own dialog, untouched (Authenticate waits for a typed
   password), with GNOME's own "Sorry, that didn't work" after a wrong password. (gnome-own)
7. The feature check: partsOf() refuses an actor that is not GNOME's dialog.
"""

import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from lib.scenario import POINTER_CLICK_JS  # noqa: E402

UUID = 'winp-gnome@win11shell.local'
FAKE = Path(__file__).resolve().parents[1] / 'lib' / 'fake_polkit.py'
# fixture values: lib/fake_polkit.py's helper accepts the first only; neither is anyone's password
TEST_PASSWORD = 'uac-harness-pass-1'
WRONG_PASSWORD = 'not-the-password'
ACTION = 'org.freedesktop.policykit.exec'
LONG_COMMAND = ('/usr/bin/env', 'WINPOINT_HARNESS=a-long-command-line-for-the-app-line', '/bin/true')
MESSAGE = "Authentication is needed to run `/bin/true' as the super user"
# native/shell/src/elevation.rs
TEXT = {
    'nl': {'caption': 'Gebruikersaccountbeheer',
           'question': 'Wil je toestaan dat deze app wijzigingen aanbrengt op je apparaat?',
           'more': 'Meer details weergeven', 'fewer': 'Minder details weergeven', 'action': f'Actie: {ACTION}',
           'prompt': 'Voer het wachtwoord van {name} in om door te gaan.', 'hint': 'Wachtwoord',
           'yes': 'Ja', 'no': 'Nee', 'incorrect': 'Het wachtwoord is onjuist. Probeer het opnieuw.'},
    'en': {'caption': 'User Account Control',
           'question': 'Do you want to allow this app to make changes to your device?',
           'more': 'Show more details', 'fewer': 'Show fewer details', 'action': f'Action: {ACTION}',
           'prompt': 'To continue, enter the password for {name}.', 'hint': 'Password',
           'yes': 'Yes', 'no': 'No', 'incorrect': 'The password is incorrect. Try again.'},
}
# GNOME Shell's own dialog in the session's locale (the harness runs gnome-shell with LANG=en_US.UTF-8)
GNOME = {'title': 'Authentication Required', 'cancel': 'Cancel', 'ok': 'Authenticate', 'hint': 'Password',
         'sorry': 'Sorry, that didn’t work. Please try again.'}

AGENT = 'Main.componentManager._allComponents.polkitAgent'
REREGISTER_JS = f"(()=>{{const a={AGENT};if(!a)return 'no agent';a.disable();a.enable();return 'ok';}})()"
DIALOG_JS = r"""(async()=>{
const St=(await import('gi://St')).default;
const d=Main.componentManager._allComponents.polkitAgent?._currentDialog;
if(!d)return null;
const box=d.dialogLayout._dialog;
const rect=a=>{const [x,y]=a.get_transformed_position();const [w,h]=a.get_transformed_size();
  return [x,y,w,h].map(v=>Number.isFinite(v)?Math.round(v):null);};
const texts=[];
const walk=actor=>{for(const c of actor.get_children()){if(!c.mapped)continue;
  if(c instanceof St.Button&&c.label){texts.push({text:c.label,cls:c.get_style_class_name()||'',rect:rect(c)});continue;}
  if(c instanceof St.Label&&c.text)texts.push({text:c.text,cls:c.get_style_class_name()||'',rect:rect(c)});walk(c);}};
walk(box);
const buttons=d.buttonLayout.get_children().filter(b=>b.visible)
  .map(b=>({label:b.label,reactive:b.reactive,cls:b.get_style_class_name()||'',rect:rect(b)}))
  .sort((a,b)=>a.rect[0]-b.rect[0]);
const radial=d._lightbox?.get_effect('radial');
const focus=global.stage.key_focus;
const proto=Object.getPrototypeOf(d);
return {state:d.state,opened:d.state===0,uac:box.has_style_class_name('winp-uac'),
  light:box.has_style_class_name('winp-uac-light'),box:rect(box),texts,buttons,
  hint:d._passwordEntry.hint_text,entryShown:d._passwordEntry.mapped,entryReactive:d._passwordEntry.reactive,
  entryFocus:focus===d._passwordEntry.clutter_text||focus===d._passwordEntry,
  error:{shown:d._errorMessageLabel.mapped,text:d._errorMessageLabel.text},
  dim:{radialEnabled:radial?radial.enabled:null,uacDim:Boolean(d._lightbox?.has_style_class_name('winp-uac-dim'))},
  patched:['_initiateSession','_onSessionRequest','_onSessionCompleted','_onEntryActivate']
    .filter(n=>proto[n]?.winpointUac===true),
  user:d._identityToAuth?.get_name?.()??null};
})()"""
LINK_RECT_JS = r"""(async()=>{
const St=(await import('gi://St')).default;
const d=Main.componentManager._allComponents.polkitAgent?._currentDialog;
let found=null;
const walk=a=>{for(const c of a.get_children()){if(c instanceof St.Button&&c.has_style_class_name('winp-uac-link')&&c.mapped)
  found=c;else walk(c);}};
if(d)walk(d.dialogLayout._dialog);
if(!found)return null;
const [x,y]=found.get_transformed_position();const [w,h]=found.get_transformed_size();
return [Math.round(x),Math.round(y),Math.round(w),Math.round(h)];})()"""
KEYS_JS = r"""(async()=>{const Clutter=(await import('gi://Clutter')).default;const GLib=(await import('gi://GLib')).default;
const wait=ms=>new Promise(r=>GLib.timeout_add(GLib.PRIORITY_DEFAULT,ms,()=>{r();return GLib.SOURCE_REMOVE;}));
const seat=global.stage.get_context().get_backend().get_default_seat();
globalThis.__uacKeyboard??=seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
const k=globalThis.__uacKeyboard,us=()=>GLib.get_monotonic_time();
const press=async v=>{k.notify_keyval(us(),v,Clutter.KeyState.PRESSED);await wait(20);
  k.notify_keyval(us(),v,Clutter.KeyState.RELEASED);await wait(20);};
for(const ch of TEXT)await press(Clutter.unicode_to_keysym(ch.codePointAt(0)));
for(const name of KEYS)await press(Clutter['KEY_'+name]);
return true;})()"""
EXTENSION_JS = ("(async()=>{const m=Main.extensionManager;const e=m.lookup('" + UUID + "');"
                "await m.%s;return e.state;})()")
FEATURE_JS = ("(async()=>{const St=(await import('gi://St')).default;const e=Main.extensionManager.lookup('" + UUID + "');"
              "const m=await import('file://'+e.path+'/elevation.js');"
              "return {widget:m.partsOf(new St.Widget()),object:m.partsOf({}),nothing:m.partsOf(null)};})()")
# the app's line measured as GTK 4 measures a wrapping GtkLabel with max-width-chars 50 (elevation.rs), with the label's
# own font: its line count at 50 characters, at its width and 3 px narrower
APP_JS = r"""(async()=>{const St=(await import('gi://St')).default;const Pango=(await import('gi://Pango')).default;
const d=Main.componentManager._allComponents.polkitAgent?._currentDialog;let app=null;
const walk=a=>{for(const c of a.get_children()){if(c instanceof St.Label&&c.has_style_class_name('winp-uac-app'))app=c;else walk(c);}};
if(d)walk(d.dialogLayout._dialog);if(!app)return null;
const font=app.get_theme_node().get_font();const y=app.clutter_text.create_pango_layout(app.text);
y.set_font_description(font);y.set_wrap(Pango.WrapMode.WORD_CHAR);const m=y.get_context().get_metrics(font,null);
const max=Math.ceil(Math.max(m.get_approximate_char_width(),m.get_approximate_digit_width())*50/Pango.SCALE);
const lines=w=>{y.set_width(w*Pango.SCALE);return y.get_line_count();};
const [w,h]=app.get_transformed_size();const width=Math.round(w);
const linesAtWidth=lines(width),needed=y.get_pixel_size()[1];
return {text:app.text,width,height:Math.round(h),needed,max,linesAtMax:lines(max),linesAtWidth,
  linesNarrower:lines(width-3),shown:app.clutter_text.get_layout().get_line_count()};})()"""


def dialog(h):
    try:
        return h.eval(DIALOG_JS)
    except Exception as error:   # noqa: BLE001 - recorded by the caller's wait
        return {'error': str(error)}


def texts_of(state) -> list[str]:
    """The dialog's texts top to bottom; one not laid out yet (no position) is left out."""
    placed = [t for t in (state or {}).get('texts', []) if None not in t['rect']]
    return [t['text'] for t in sorted(placed, key=lambda t: (t['rect'][1], t['rect'][0]))]


def wait_open(h, label, restyled=True, timeout=20):
    def ready():
        st = dialog(h)
        if st and st.get('opened') and st.get('entryShown') and st.get('entryReactive') and st['uac'] == restyled:
            return st
        return None
    try:
        return h.until(ready, label, timeout)
    except Exception:   # noqa: BLE001
        h.record(f'{label}: last state', dialog(h))
        return None


def wait_gone(h, label, timeout=10):
    try:
        return h.until(lambda: True if dialog(h) is None else None, label, timeout)
    except Exception:   # noqa: BLE001
        return None


def keys(h, text='', names=()):
    js = KEYS_JS.replace('TEXT', json.dumps(text)).replace('KEYS', json.dumps(list(names)))
    return h.eval(js)


def click(h, rect):
    x, y, w, hh = rect
    return h.eval(POINTER_CLICK_JS.format(x=x + w // 2, y=y + hh // 2))


def button(state, label):
    return next((b for b in (state or {}).get('buttons', []) if b['label'] == label), None)


def calls(h) -> list[dict]:
    try:
        return [json.loads(line) for line in (h.hm.RUN / 'logs' / 'fake-polkitd.calls.jsonl').read_text().splitlines()
                if line.strip()]
    except OSError:
        return []


class Pkexec:
    n = 0

    def __init__(self, h, command=('/bin/true',)):
        Pkexec.n += 1
        self.name = f'pkexec-{Pkexec.n}'
        self.proc = h.spawn(self.name, ['python3', '-I', '-B', str(FAKE), 'pkexec', *command])
        self.log = h.hm.RUN / 'logs' / f'app-{self.name}.log'

    def result(self, h, timeout=15):
        try:
            h.until(lambda: self.proc.poll() is not None or None, f'{self.name} ends', timeout)
        except Exception:   # noqa: BLE001
            return {'running': True}
        lines = [line for line in self.log.read_text().splitlines() if line.startswith('{')]
        return {'exit': self.proc.returncode, **(json.loads(lines[-1]) if lines else {})}


def check_restyled(h, st, lang, tag):
    t = TEXT[lang]
    user = st.get('user') or ''
    shown = texts_of(st)
    expected = [t['caption'], t['question'], MESSAGE, t['more'], t['prompt'].format(name=user)]
    h.record(f'{tag}: texts top to bottom', shown)
    h.check(f'{tag}: {expected[0]}, the question, polkit\'s message, {t["more"]} and whose password, in that order',
            [s for s in shown if s in expected] == expected, shown=shown)
    h.check(f'{tag}: GNOME\'s title, Cancel and Authenticate are gone',
            not {GNOME['title'], GNOME['cancel'], GNOME['ok']} & set(shown), shown=shown)
    labels = [b['label'] for b in st['buttons']]
    h.check(f'{tag}: {t["yes"]} then {t["no"]}, as Windows orders them', labels == [t['yes'], t['no']], buttons=labels)
    yes = button(st, t['yes'])
    h.check(f'{tag}: {t["yes"]} is the accent button', bool(yes) and 'winp-uac-yes' in yes['cls'], yes=yes)
    h.check(f'{tag}: the password\'s hint is {t["hint"]}', st['hint'] == t['hint'], hint=st['hint'])


def check_app(h, what):
    """GTK 4 gives a wrapping GtkLabel that is not stretched the narrowest width with as many lines as at
    max-width-chars: one line up to 50 characters, else even lines (elevation.rs's app label beside its icon)."""
    app = h.eval(APP_JS)
    if not app:
        return h.check(f'{what}: the app line is there', False)
    whole = app['height'] >= app['needed'] - 1
    h.check(f'{what}: every line is shown (the label is as tall as its lines)', whole, app=app)
    if app['linesAtMax'] == 1:
        ok = app['shown'] == 1 and app['width'] <= app['max']
        name = f'{what} fits on one line within 50 characters, as GTK keeps it'
    else:
        ok = (app['shown'] == app['linesAtWidth'] == app['linesAtMax'] and app['linesNarrower'] > app['linesAtMax']
              and app['width'] < app['max'])
        name = f'{what} breaks into {app["linesAtMax"]} even lines, as narrow as GTK makes them'
    return h.check(name, ok, app=app)


def change_theme(h, mode):
    path = h.hm.RUN / 'config' / 'winp-gnome' / 'settings.json'
    theme = dict(json.loads(path.read_text() or '{}').get('theme') or {})
    theme['mode'] = mode
    h.hm.write_settings({'theme': theme})


def run(h):
    lang = h.lang
    other = 'en' if lang == 'nl' else 'nl'
    log = h.hm.RUN / 'logs' / 'fake-polkitd.calls.jsonl'
    log.write_text('')
    fake = h.spawn('fake-polkitd', ['python3', '-I', '-B', str(FAKE), 'serve', str(log), TEST_PASSWORD])
    ready = h.hm.RUN / 'logs' / 'app-fake-polkitd.log'
    h.until(lambda: 'ready' in ready.read_text() or None, 'the stand-in polkitd owns its name', 15)
    h.record('GNOME Shell\'s polkit agent registers again', h.eval(REREGISTER_JS))
    registered = h.until(lambda: next((c for c in calls(h) if c.get('method', '').startswith('RegisterAuthentication')),
                                      None), 'GNOME Shell registers its polkit agent', 15)
    h.require('GNOME Shell\'s polkit agent is registered with polkit', bool(registered), call=registered)

    # ---- 1. the restyled dialog
    first = Pkexec(h)
    st = wait_open(h, 'the restyled dialog opens')
    h.require('pkexec /bin/true opens the restyled dialog', bool(st), state=st)
    h.record('dialog (nl)', st)
    check_restyled(h, st, lang, lang)
    h.check('the four wrapped AuthenticationDialog methods are in place', len(st['patched']) == 4, patched=st['patched'])
    h.check('an even dim (45 %) instead of GNOME\'s vignette', st['dim'] == {'radialEnabled': False, 'uacDim': True},
            dim=st['dim'])
    h.check('the password box has the keyboard focus', st['entryFocus'])
    h.check('the dialog is as wide as the Hyprland one (590 px)', st['box'][2] == 590, box=st['box'])
    check_app(h, 'polkit\'s message')
    empty = button(st, TEXT[lang]['yes'])
    h.check(f'{TEXT[lang]["yes"]} can be clicked with the password box still empty (elevation.rs, Windows)',
            bool(empty) and empty['reactive'], yes=empty)
    shot = h.screenshot(f'uac-prompt.{lang}')
    if empty:
        x, y, w, hh = empty['rect']
        rgb = h.pixel(shot, x + 8, y + hh // 2)
        h.check(f'empty box, {TEXT[lang]["yes"]} is drawn in the accent (blue, not grey)',
                bool(rgb) and rgb[2] > 150 and rgb[2] - rgb[0] > 60, rgb=rgb)
    link = h.eval(LINK_RECT_JS)
    if link:
        click(h, link)
        time.sleep(0.4)
        opened = dialog(h)
        shown = texts_of(opened)
        h.check(f'{TEXT[lang]["more"]} shows the action and becomes {TEXT[lang]["fewer"]}',
                TEXT[lang]['action'] in shown and TEXT[lang]['fewer'] in shown, shown=shown)
        h.screenshot(f'uac-details.{lang}')
        click(h, h.eval(LINK_RECT_JS) or link)
        time.sleep(0.3)
    else:
        h.check(f'{TEXT[lang]["more"]} is a link', False)

    # ---- 2. Ja with the box empty, a wrong password, then the right one and Ja
    def asked_again():
        state = dialog(h)
        return state if state and state['error']['shown'] and state['entryReactive'] and state['entryShown'] else None
    if empty:
        click(h, empty['rect'])
    try:
        blank = h.until(asked_again, 'Ja with an empty box is answered and asked again', 10)
    except Exception:   # noqa: BLE001
        blank = dialog(h)
    h.record('after Ja with an empty box', blank)
    answers = [c for c in calls(h) if c.get('helper') == 'answer']
    h.check(f'{TEXT[lang]["yes"]} with the box empty answers PAM with it (the helper got an empty answer)',
            len(answers) == 1 and answers[0].get('empty') is True and answers[0].get('right') is False, answers=answers)
    h.check(f'then "{TEXT[lang]["incorrect"]}" and the password is asked again',
            bool(blank) and blank['error']['text'] == TEXT[lang]['incorrect'], error=(blank or {}).get('error'))
    keys(h, WRONG_PASSWORD, ['Return'])
    try:
        wrong = h.until(lambda: (lambda s: s if len([c for c in calls(h) if c.get('helper') == 'asks']) >= 3 else None)(
            asked_again()), 'the wrong password is refused and asked again', 10)
    except Exception:   # noqa: BLE001
        wrong = dialog(h)
    h.record('after a wrong password', wrong)
    h.check(f'a wrong password says "{TEXT[lang]["incorrect"]}"',
            bool(wrong) and wrong['error']['text'] == TEXT[lang]['incorrect'], error=(wrong or {}).get('error'))
    tries = [c for c in calls(h) if c.get('helper') == 'asks']
    h.check('the password is asked again (a third try at the helper)', len(tries) >= 3, tries=len(tries))
    h.check('pkexec still waits', first.proc.poll() is None)
    h.screenshot(f'uac-wrong.{lang}')
    keys(h, TEST_PASSWORD)
    yes = button(dialog(h), TEXT[lang]['yes'])
    h.check(f'{TEXT[lang]["yes"]} can be clicked once the password is typed', bool(yes) and yes['reactive'], yes=yes)
    typed = h.screenshot(f'uac-typed.{lang}')
    if yes:
        x, y, w, hh = yes['rect']
        rgb = h.pixel(typed, x + 8, y + hh // 2)
        h.check(f'typed, {TEXT[lang]["yes"]} is drawn in the accent (blue, not grey)',
                bool(rgb) and rgb[2] > 150 and rgb[2] - rgb[0] > 60, rgb=rgb)
    if yes:
        click(h, yes['rect'])
    result = first.result(h)
    h.record('pkexec after Ja', result)
    h.check(f'the right password and {TEXT[lang]["yes"]} authorize: pkexec runs /bin/true',
            result.get('authorized') is True and result.get('exit') == 0, result=result)
    h.check('the dialog closes', wait_gone(h, 'the dialog closes') is not None)

    # ---- 3. Escape and Nee cancel
    for how in ('Escape', TEXT[lang]['no']):
        p = Pkexec(h)
        st = wait_open(h, f'a dialog for {how}')
        if not st:
            h.check(f'{how}: the dialog opens', False)
            continue
        if how == 'Escape':
            keys(h, '', ['Escape'])
        else:
            click(h, button(st, how)['rect'])
        result = p.result(h)
        h.check(f'{how} cancels: pkexec ends as dismissed (126)',
                result.get('exit') == 126 and result.get('dismissed') is True, result=result)
        wait_gone(h, f'{how}: the dialog closes')

    # ---- a long command: the app's line breaks into even lines
    p = Pkexec(h, LONG_COMMAND)
    if wait_open(h, 'a dialog for a long command'):
        check_app(h, 'a long command')
        h.screenshot(f'uac-long.{lang}')
        keys(h, '', ['Escape'])
        h.check('Escape cancels the long command', p.result(h).get('exit') == 126)
        wait_gone(h, 'the long command\'s dialog closes')

    # ---- 4. the other language while a dialog is open, then light mode
    p = Pkexec(h)
    st = wait_open(h, 'a dialog before the language switch')
    if st:
        h.record('language switch', h.set_language(other))
        try:
            st = h.until(lambda: (lambda s: s if s and TEXT[other]['caption'] in texts_of(s) else None)(dialog(h)),
                         'the open dialog relabels', 10)
        except Exception:   # noqa: BLE001
            st = dialog(h)
        check_restyled(h, st or {'texts': [], 'buttons': [], 'hint': None}, other, f'{other} (live)')
        h.screenshot(f'uac-prompt.{other}')
        keys(h, WRONG_PASSWORD, ['Return'])
        try:
            wrong = h.until(asked_again, f'{other}: the wrong password is refused', 10)
        except Exception:   # noqa: BLE001
            wrong = dialog(h)
        h.check(f'{other}: a wrong password says "{TEXT[other]["incorrect"]}"',
                bool(wrong) and wrong['error']['text'] == TEXT[other]['incorrect'], error=(wrong or {}).get('error'))
        h.screenshot(f'uac-wrong.{other}')
        change_theme(h, 'light')
        try:
            light = h.until(lambda: (lambda s: s if s and s['light'] else None)(dialog(h)), 'light mode', 10)
        except Exception:   # noqa: BLE001
            light = None
        h.check('light mode restyles the open dialog', bool(light))
        h.screenshot(f'uac-light.{other}')
        change_theme(h, 'dark')
        keys(h, '', ['Escape'])
        h.check('Escape cancels after the switch', p.result(h).get('exit') == 126)
        wait_gone(h, 'the dialog closes after the switch')
        h.set_language(lang)

    # ---- 5. disable and enable the extension while a dialog is open
    p = Pkexec(h)
    st = wait_open(h, 'a dialog before the extension is disabled')
    if st:
        h.record('disable', h.eval(EXTENSION_JS % f"_callExtensionDisableWithRebase('{UUID}')"))
        time.sleep(0.5)
        restored = dialog(h)
        h.record('restored dialog', restored)
        shown = texts_of(restored)
        labels = [b['label'] for b in (restored or {}).get('buttons', [])]
        h.check('disabling restores GNOME\'s dialog in place: its title, Cancel before Authenticate, its hint',
                bool(restored) and restored['opened'] and not restored['uac'] and GNOME['title'] in shown and
                labels == [GNOME['cancel'], GNOME['ok']] and restored['hint'] == GNOME['hint'],
                shown=shown, buttons=labels, hint=(restored or {}).get('hint'))
        h.check('GNOME\'s vignette is back and no WinPoint text is left',
                bool(restored) and restored['dim'] == {'radialEnabled': True, 'uacDim': False} and
                not {TEXT['nl']['caption'], TEXT['en']['caption']} & set(shown), dim=(restored or {}).get('dim'))
        h.check('the wrapped methods are GNOME\'s own again', bool(restored) and restored['patched'] == [],
                patched=(restored or {}).get('patched'))
        ok = button(restored, GNOME['ok'])
        h.check('GNOME\'s Authenticate waits for a typed password again', bool(ok) and ok['reactive'] is False, authenticate=ok)
        h.screenshot('gnome-restored')
        h.record('enable', h.eval(EXTENSION_JS % f"_callExtensionEnable('{UUID}')"))
        try:
            again = h.until(lambda: (lambda s: s if s and s['uac'] and TEXT[lang]['caption'] in texts_of(s) else None)(
                dialog(h)), 'restyled again', 15)
        except Exception:   # noqa: BLE001
            again = dialog(h)
        h.check('enabling restyles the same dialog again (as after a screen lock)',
                bool(again) and again['uac'] and TEXT[lang]['caption'] in texts_of(again), state=again)
        h.screenshot('uac-reenabled')
        keys(h, '', ['Escape'])
        h.check('Escape cancels the restyled-again dialog', p.result(h).get('exit') == 126)
        wait_gone(h, 'the dialog closes after enable')

    # ---- 6. GNOME's own dialog while the extension is disabled
    h.record('disable for a new request', h.eval(EXTENSION_JS % f"_callExtensionDisableWithRebase('{UUID}')"))
    p = Pkexec(h)
    own = wait_open(h, 'GNOME\'s own dialog', restyled=False)
    shown = texts_of(own)
    labels = [b['label'] for b in (own or {}).get('buttons', [])]
    h.record('GNOME\'s own dialog', own)
    h.check('with the extension disabled GNOME\'s own dialog asks, untouched',
            bool(own) and GNOME['title'] in shown and labels == [GNOME['cancel'], GNOME['ok']] and
            own['dim'] == {'radialEnabled': True, 'uacDim': False} and own['patched'] == [] and
            (button(own, GNOME['ok']) or {}).get('reactive') is False, shown=shown, buttons=(own or {}).get('buttons'))
    h.screenshot('gnome-own')
    if own:
        keys(h, WRONG_PASSWORD, ['Return'])
        try:
            wrong = h.until(asked_again, 'GNOME: the wrong password is refused', 10)
        except Exception:   # noqa: BLE001
            wrong = dialog(h)
        h.check('GNOME says its own "Sorry, that didn\'t work" after a wrong password',
                bool(wrong) and wrong['error']['text'] == GNOME['sorry'], error=(wrong or {}).get('error'))
        keys(h, '', ['Escape'])
        h.check('Escape cancels GNOME\'s own dialog', p.result(h).get('exit') == 126)
        wait_gone(h, 'GNOME\'s dialog closes')
    h.record('enable at the end', h.eval(EXTENSION_JS % f"_callExtensionEnable('{UUID}')"))

    # ---- 7. the feature check
    feature = h.eval(FEATURE_JS)
    h.check('partsOf() refuses what is not GNOME Shell\'s polkit dialog (it then keeps its own look)',
            feature == {'widget': None, 'object': None, 'nothing': None}, feature=feature)

    h.record('fake polkitd calls', calls(h))
    h.check('no password reached the log', not any(TEST_PASSWORD in json.dumps(c) for c in calls(h)))
    fake.terminate()
