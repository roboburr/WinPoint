"""Real Start/search/taskbar launch focus, only inside the private Wayland harness.

Run with the reviewed 19 binaries, --source worktree, --session-mode winpoint,
--scenario tests/gnome/scenarios/launch-focus.py and --strace <OUT>/strace.txt.
No harness changes, installed apps, system services, X11 or network are needed.
The host's real apps.launch -> win11-launch -> GIO route launches only private
desktop entries. Pointer and keyboard input never pre-focus the clicked window.
Control windows are activated only while setting up a case, never during its
observation period. The old release should fail quiet-map/late-window cases.
"""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
HELPER = HERE / 'launch-focus-helper.py'
BRIDGE = "Main.extensionManager.lookup('win11-gnome@win11shell.local').stateObj._panelBridge"
IDS = {name: 'org.example.WinPointLaunchFocus' + name.capitalize() for name in ('normal', 'warm', 'other')}
NAMES = {'normal': 'FocusFresh', 'warm': 'FocusTerminal', 'other': 'FocusOther'}
SNAPSHOT = """(()=>{const b=BRIDGE,f=global.display.focus_window;
return {focus:f?.get_id()??null,activeWorkspace:global.workspace_manager.get_active_workspace_index(),
lastUserTime:global.display.get_last_user_time?.()??null,
grantUserTime:b._launchGrants?.values().next().value?.userTime??null,
panelSearch:Boolean(b._panelSearch),panelExclusive:Boolean(b._panelExclusive),pending:b._launchGrants?.size??null,
startVisible:global.get_window_actors().some(a=>a.meta_window.get_wm_class()==='io.github.win11shell.Start'&&a.visible),
windows:global.get_window_actors().map(a=>{const w=a.meta_window,r=w.get_frame_rect();
return {id:w.get_id(),pid:w.get_pid(),title:w.get_title(),wm:w.get_wm_class(),appId:w.get_gtk_application_id(),
trackerId:imports.gi.Shell.WindowTracker.get_default().get_window_app(w)?.get_id()??null,
workspace:w.get_workspace()?.index()??null,minimized:w.minimized,focus:f===w,
mapped:Boolean(a.mapped),visible:Boolean(a.visible),urgent:Boolean(w.urgent||w.demands_attention),
frame:[r.x,r.y,r.width,r.height]};}).filter(w=>w.title?.startsWith('WP Focus ')||
w.wm==='io.github.win11shell.Settings'||w.wm==='io.github.win11shell.Start'||w.wm==='io.github.win11shell.Panel')};})()""".replace('BRIDGE', BRIDGE)


def atomic(path, value):
    fd, temporary = tempfile.mkstemp(prefix='.launch-focus-', dir=path.parent)
    try:
        with os.fdopen(fd, 'w') as stream:
            json.dump(value, stream)
            stream.write('\n')
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def tree(node):
    return [node] + [item for child in node.get('children', []) for item in tree(child)] if node else []


class Test:
    def __init__(self, h):
        self.h = h
        self.root = h.hm.RUN / 'tmp/launch-focus'
        self.root.mkdir(mode=0o700)
        self.roots = {name: self.root / name for name in IDS}
        self.children = []
        self.serial = 0
        self.cases = []
        for root in self.roots.values():
            root.mkdir(mode=0o700)

    def snapshot(self):
        return self.h.eval(SNAPSHOT)

    def window(self, tag):
        return next((w for w in self.snapshot()['windows'] if w['title'] == 'WP Focus ' + tag), None)

    def plan(self, name, tag, op='new', delay=800, strip=True, reuse=None):
        atomic(self.roots[name] / 'next.json', {'tag': tag, 'op': op, 'delayMs': delay,
            'stripToken': strip, 'reuseTag': reuse})

    def command(self, name, op, tag=''):
        self.serial += 1
        atomic(self.roots[name] / 'command.json', {'serial': self.serial, 'op': op, 'tag': tag})

    def states(self, name):
        return [json.loads(path.read_text()) for path in self.roots[name].glob('state-*.json')]

    def activations(self, name):
        return sum(state['activations'] for state in self.states(name))

    def spawn(self, name):
        proc = self.h.spawn('launch-focus-' + name, [sys.executable, '-I', '-B', str(HELPER),
            '--root', str(self.roots[name]), '--app-id', IDS[name], '--kind', 'application'],
            {'XDG_ACTIVATION_TOKEN': '', 'DESKTOP_STARTUP_ID': ''})
        self.children.append(proc)
        self.h.until(lambda: self.window(name + '-seed'), name + ' private initial window', 10)
        self.h.require(name + ' fixture registered a unique Gtk.Application',
            any(state['pid'] == proc.pid and state['kind'] == 'application' for state in self.states(name)))

    def pointer(self, x, y, button=1):
        return self.h.eval("(async()=>{const C=(await import('gi://Clutter')).default,G=(await import('gi://GLib')).default;"
            "const wait=ms=>new Promise(r=>G.timeout_add(G.PRIORITY_DEFAULT,ms,()=>{r();return G.SOURCE_REMOVE;}));"
            "globalThis.__launchFocusPointer??=global.stage.get_context().get_backend().get_default_seat().create_virtual_device(C.InputDeviceType.POINTER_DEVICE);"
            f"const d=globalThis.__launchFocusPointer;d.notify_absolute_motion(G.get_monotonic_time(),{x},{y});await wait(30);"
            f"const pressed=G.get_monotonic_time();d.notify_button(pressed,{button},C.ButtonState.PRESSED);await wait(40);"
            f"const released=G.get_monotonic_time();d.notify_button(released,{button},C.ButtonState.RELEASED);"
            f"return {{pressMonotonicUs:pressed,releaseMonotonicUs:released,x:{x},y:{y},button:{button}}};}})()")

    def input_probe(self, operation):
        """Private diagnostics only: delegate unchanged to the original policy method."""
        return self.h.eval("(()=>{const b=" + BRIDGE + ",op=" + json.dumps(operation) + ";"
            "let p=globalThis.__winpointLaunchFocusInputProbe;"
            "if(op==='install'&&!p){if(typeof b._launchInput!=='function')return {available:false,events:[]};"
            "p={original:b._launchInput,events:[]};p.wrapper=function(type){const before=this._launchGrants?.size??null;"
            "try{return p.original.call(this,type);}finally{p.events.push({type,before,after:this._launchGrants?.size??null,"
            "monotonicUs:imports.gi.GLib.get_monotonic_time()});if(p.events.length>256)p.events.shift();}};"
            "globalThis.__winpointLaunchFocusInputProbe=p;b._launchInput=p.wrapper;}"
            "if(!p)return {available:false,events:[]};"
            "if(op==='clear')p.events.length=0;"
            "const result={available:true,events:p.events.slice()};"
            "if(op==='restore'){if(b._launchInput===p.wrapper)b._launchInput=p.original;"
            "delete globalThis.__winpointLaunchFocusInputProbe;}return result;})()")

    def keys(self, names):
        self.h.eval("(async()=>{const C=(await import('gi://Clutter')).default,G=(await import('gi://GLib')).default;"
            "const wait=ms=>new Promise(r=>G.timeout_add(G.PRIORITY_DEFAULT,ms,()=>{r();return G.SOURCE_REMOVE;}));"
            "globalThis.__launchFocusKeys??=global.stage.get_context().get_backend().get_default_seat().create_virtual_device(C.InputDeviceType.KEYBOARD_DEVICE);"
            "const d=globalThis.__launchFocusKeys;for(const n of " + json.dumps(names) + "){"
            "d.notify_keyval(G.get_monotonic_time(),C['KEY_'+n],C.KeyState.PRESSED);await wait(25);"
            "d.notify_keyval(G.get_monotonic_time(),C['KEY_'+n],C.KeyState.RELEASED);await wait(25);}return true;})()")

    def click(self, name, button=1):
        wm = 'io.github.win11shell.Start' if name.startswith('start-') else 'io.github.win11shell.Panel'
        previous, stable, attempts = None, 0, 0
        last = []
        def find():
            nonlocal previous, stable, attempts, last
            attempts += 1
            candidates = []
            window = next((w for w in self.snapshot()['windows'] if w['wm'] == wm and w['mapped'] and w['visible']), None)
            for top in self.h.native_state():
                if top.get('visible') and top.get('mapped'):
                    for node in tree(top.get('tree')):
                        if node.get('name') != name:
                            continue
                        bounds = {key: top.get(key) for key in ('title', 'visible', 'mapped', 'width', 'height')}
                        candidate = {'top': bounds, 'node': {'name': name, 'rect': node.get('rect')}, 'frame': window}
                        candidates.append(candidate)
                        rect = node.get('rect')
                        tw, th = top.get('width') or 0, top.get('height') or 0
                        if not window or not rect or tw <= 0 or th <= 0:
                            continue
                        x, y, width, height = rect
                        if width <= 0 or height <= 0 or x < 0 or y < 0 or x + width > tw + 1 or y + height > th + 1:
                            continue
                        frame = window['frame']
                        if frame[2] <= 0 or frame[3] <= 0:
                            continue
                        signature = (window['id'], tw, th, tuple(rect), tuple(frame))
                        stable = stable + 1 if signature == previous else 1
                        previous, last = signature, candidates
                        return (top, node, frame) if stable >= 3 else None
            previous, stable, last = None, 0, candidates
            return None
        try:
            top, node, frame = self.h.until(find, 'stable in-bounds real click target ' + name, 12, .1)
        except TimeoutError:
            self.h.record('launch-focus.click-readiness-timeout', {'widget': name, 'attempts': attempts,
                'lastCandidates': last, 'snapshot': self.snapshot()})
            raise
        x, y, width, height = node['rect']
        self.h.require('click is inside the real native surface', width > 0 and height > 0
            and 0 <= x + width / 2 < top['width'] and 0 <= y + height / 2 < top['height'])
        px = frame[0] + (x + width / 2) * frame[2] / top['width']
        py = frame[1] + (y + height / 2) * frame[3] / top['height']
        self.h.record('launch-focus.pointer', {'widget': name, 'button': button, 'point': [px, py], 'preFocus': False,
            'topBounds': [top['width'], top['height']], 'nodeRect': node['rect'], 'frame': frame, 'stablePolls': stable})
        self.pointer(px, py, button)

    def launch(self, name, route='pin'):
        if route == 'pin':
            self.click('tb-start')
            self.click('start-pin-' + IDS[name] + '.desktop')
        elif route == 'search':
            self.click('tb-search-input')
            self.keys(list(NAMES[name].lower()))
            self.h.until(lambda: any(node.get('label') == NAMES[name] for top in self.h.native_state()
                if top.get('visible') for node in tree(top.get('tree'))), 'exact app search result', 8)
            self.keys(['Return'])
        elif route in ('taskbar', 'middle'):
            self.click('tb-app-' + IDS[name] + '.desktop', 2 if route == 'middle' else 1)
        else:
            raise ValueError(route)

    def focus_control(self):
        # Setup only. No Main.activateWindow is called after the tested launch.
        self.h.open('settings')
        self.h.eval("(()=>{const w=global.get_window_actors().map(a=>a.meta_window).find(w=>"
            "w.get_wm_class()==='io.github.win11shell.Settings');if(!w)return false;"
            "if(w.is_maximized())w.unmaximize();w.move_resize_frame(false,40,80,440,320);"
            "Main.activateWindow(w,global.display.get_current_time_roundtrip());return true;})()")
        control = self.h.until(lambda: next((w for w in self.snapshot()['windows']
            if w['wm'] == 'io.github.win11shell.Settings' and w['focus'] and w['mapped']
            and abs(w['frame'][0] - 40) <= 3 and abs(w['frame'][1] - 80) <= 3), None),
            'control window focused and positioned during setup', 6)
        # A real setup click also makes Mutter's last-user timestamp newer than
        # the previous launch. The subsequent observation never repairs focus.
        self.pointer(control['frame'][0] + 60, control['frame'][1] + 16)
        self.h.sleep(.15)

    def samples(self, seconds=2.2):
        result, start = [], time.monotonic()
        while time.monotonic() - start < seconds:
            result.append({'afterMs': round((time.monotonic() - start) * 1000), **self.snapshot()})
            self.h.sleep(.1)
        return result

    def expect(self, label, tag, seconds=2.2, focused=True, same_pid=None):
        samples = self.samples(seconds)
        last = samples[-1]
        target = next((w for w in last['windows'] if w['title'] == 'WP Focus ' + tag), None)
        ok = bool(target and target['mapped'] and target['visible'] and not target['minimized'])
        if focused:
            ok = ok and target['focus'] and target['workspace'] == last['activeWorkspace']
        else:
            ok = ok and not any(w['title'] == 'WP Focus ' + tag and w['focus'] for row in samples for w in row['windows'])
        if same_pid is not None:
            ok = ok and target is not None and target['pid'] == same_pid
        roles_clear = not last['startVisible'] and not last['panelSearch'] and not last['panelExclusive']
        consumed = last['pending'] == 0
        case = {'label': label, 'tag': tag, 'ok': bool(ok and roles_clear and consumed),
                'samples': samples, 'expectedFocus': focused, 'grantConsumedOrCancelled': consumed}
        self.cases.append(case)
        self.h.record('launch-focus.' + label, case)
        self.h.check(label, case['ok'], target=target, rolesClear=roles_clear, grantConsumedOrCancelled=consumed)
        return samples

    def pending(self):
        self.h.until(lambda: (value if (value := self.snapshot())['pending'] else None), 'explicit pending launch grant', 1.0, .03)

    def prepare_ordinary_taskbar(self, tag):
        """Isolate this case from any failed earlier minimized/workspace test."""
        # Settings may live on a different workspace after the previous test.
        # Establish its workspace before moving the one window for this case.
        self.focus_control()
        before = self.snapshot()
        target = next(window for window in before['windows'] if window['title'] == 'WP Focus ' + tag)
        # Setup only, before the tested pointer click. The earlier failed checks
        # remain recorded. Never repair application focus during observation.
        self.h.eval('(()=>{const b=' + BRIDGE + ';'
            "if(typeof b._clearLaunchGrant==='function')b._clearLaunchGrant();else b._launchGrants?.clear();"
            f'const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_id()==={target["id"]});'
            'w.change_workspace(global.workspace_manager.get_active_workspace());'
            'if(w.minimized)w.unminimize();return true;})()')
        def ready():
            state = self.snapshot()
            matching = [window for window in state['windows'] if window['wm'] == IDS['warm']]
            return state if len(matching) == 1 and matching[0]['id'] == target['id'] and not matching[0]['minimized'] \
                and matching[0]['mapped'] and matching[0]['visible'] and matching[0]['workspace'] == state['activeWorkspace'] else None
        after = self.h.until(ready, 'ordinary taskbar has exactly one local unminimized window', 6, .05)
        self.h.record('launch-focus.ordinary-taskbar-isolated-setup', {'before': before, 'after': after})
        self.focus_control()
        def button_ready():
            state = ready()
            if not state:
                return None
            for top in self.h.native_state():
                if top.get('visible') and top.get('mapped'):
                    node = next((node for node in tree(top.get('tree'))
                        if node.get('name') == 'tb-app-' + IDS['warm'] + '.desktop'), None)
                    classes = (node or {}).get('classes', [])
                    if 'is-running' in classes and 'is-multi' not in classes and 'is-focused' not in classes:
                        return {'activeWorkspace': state['activeWorkspace'], 'targetId': target['id'], 'classes': classes}
            return None
        button = self.h.until(button_ready, 'ordinary taskbar shows exactly one running local window', 6, .05)
        self.h.record('launch-focus.ordinary-taskbar-click-ready', button)

    def cleanup(self):
        for name in self.roots:
            self.command(name, 'quit')
        for proc in self.children:
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.terminate()
                proc.wait(timeout=3)
        # Cold Exec children belong to the private launcher, rather than our Popen.
        # Bind every fallback signal to the fixture root, PID and proc start time.
        for root in self.roots.values():
            for path in root.glob('state-*.json'):
                value = json.loads(path.read_text())
                pid = value['pid']
                try:
                    before = Path('/proc/' + str(pid) + '/stat').read_text().rsplit(')', 1)[1].split()[19]
                    command = Path('/proc/' + str(pid) + '/cmdline').read_bytes().split(b'\0')
                    if before == value['startTicks'] and os.fsencode(HELPER) in command and os.fsencode(root) in command:
                        os.kill(pid, signal.SIGTERM)
                except (FileNotFoundError, ProcessLookupError):
                    pass
        self.h.sleep(.2)


def run(h):
    test = Test(h)
    h.require('private Wayland harness only', Path(os.environ.get('WIN11_GE0C_RUN', '/missing')).resolve() == h.hm.RUN.resolve()
        and not os.environ.get('DISPLAY') and h.eval('global.context.unsafe_mode') is True)
    apps = h.hm.RUN / 'data/applications'
    apps.mkdir(exist_ok=True)
    input_probe = None
    try:
        test.input_probe('install')
        for name, app_id in IDS.items():
            test.plan(name, name + '-seed', delay=20, strip=True)
            quote = lambda value: '"' + str(value).replace('\\', '\\\\').replace('"', '\\"').replace('`', '\\`').replace('$', '\\$') + '"'
            executable = '/usr/bin/python3 -I -B ' + quote(HELPER) + ' --root ' + quote(test.roots[name])
            executable += ' --app-id ' + app_id + ' --kind ' + ('normal' if name == 'normal' else 'application')
            with (apps / (app_id + '.desktop')).open('x') as stream:
                stream.write('[Desktop Entry]\nType=Application\nName=' + NAMES[name] + '\nExec=' + executable
                    + '\nIcon=utilities-terminal\nStartupNotify=true\nStartupWMClass=' + app_id
                    + '\nDBusActivatable=' + ('false' if name == 'normal' else 'true') + '\n')
        h.until(lambda: h.eval('[' + ','.join(json.dumps(value + '.desktop') for value in IDS.values())
            + '].every(id=>Boolean(imports.gi.Shell.AppSystem.get_default().lookup_app(id)))'), 'private desktop entries discovered', 20)
        h.open('settings')
        for path, value in (('start.pinned', [value + '.desktop' for value in IDS.values()]),
                            ('taskbar.pinned', [value + '.desktop' for value in IDS.values()]),
                            ('taskbar.search', 'box'), ('taskbar.autoHide', False)):
            answer = h.backend('settings', 'settings.set', {'path': path, 'value': value})
            h.require('private fixture setting accepted', not (isinstance(answer, dict) and answer.get('error')), path=path)
        test.spawn('warm')
        test.spawn('other')
        warm_pid = test.window('warm-seed')['pid']

        test.focus_control()
        test.plan('normal', 'cold-token', delay=20, strip=False)
        test.launch('normal')
        test.expect('cold token-aware Exec from Start', 'cold-token')

        test.focus_control()
        test.plan('normal', 'cold-quiet', delay=900, strip=True)
        test.launch('normal')
        test.expect('quiet delayed Exec from Start', 'cold-quiet')

        test.focus_control()
        seed = test.window('warm-seed')
        h.eval(f'(()=>{{const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_id()==={seed["id"]});w.minimize();return true;}})()')
        test.plan('warm', 'warm-reuse', op='reuse', delay=250, reuse='warm-seed')
        test.launch('warm', 'search')
        test.expect('single-instance search launch restores minimized window', 'warm-seed', same_pid=warm_pid)

        test.focus_control()
        h.eval(f'(()=>{{const m=global.workspace_manager;if(m.n_workspaces<2)m.append_new_workspace(false,global.get_current_time());'
            f'const w=global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_id()==={seed["id"]});'
            'w.change_workspace(m.get_workspace_by_index(m.get_active_workspace_index()===0?1:0));return true;})()')
        test.plan('warm', 'warm-workspace', op='reuse', delay=250, reuse='warm-seed')
        test.launch('warm')
        test.expect('single-instance launch reaches another workspace', 'warm-seed', same_pid=warm_pid)

        test.prepare_ordinary_taskbar('warm-seed')
        before = test.activations('warm')
        test.launch('warm', 'taskbar')
        test.expect('taskbar focuses existing window without relaunching', 'warm-seed', same_pid=warm_pid)
        h.check('ordinary taskbar activation does not call Gtk.Application again', test.activations('warm') == before)

        test.focus_control()
        test.plan('warm', 'warm-new', delay=800)
        test.launch('warm')
        test.expect('single-instance quiet new window wins over old window', 'warm-new', same_pid=warm_pid)

        test.focus_control()
        test.plan('warm', 'warm-middle', delay=500)
        test.launch('warm', 'middle')
        test.expect('middle taskbar click uses the real launcher', 'warm-middle', same_pid=warm_pid)

        test.focus_control()
        test.command('warm', 'present', 'warm-middle')
        samples = test.samples(1.0)
        blocked = not any(w['title'] == 'WP Focus warm-middle' and w['focus'] for row in samples for w in row['windows'])
        h.record('launch-focus.no-launch', samples)
        h.check('consumed grant cannot focus a later unsolicited request', blocked)

        test.focus_control()
        test.plan('normal', 'wrong-app-pending', delay=1500)
        test.launch('normal')
        test.pending()
        test.command('other', 'present', 'other-seed')
        samples = test.expect('matching quiet window still activates after wrong app request', 'wrong-app-pending', seconds=2.5)
        h.check('pending launch never grants focus to a different app', not any(w['title'] == 'WP Focus other-seed'
            and w['focus'] for row in samples for w in row['windows']))

        test.focus_control()
        test.input_probe('clear')
        test.plan('normal', 'cancelled-quiet', delay=1500)
        test.launch('normal')
        test.pending()
        h.sleep(.25)  # Start's closing surface no longer overlaps the control.
        control = next(w for w in test.snapshot()['windows'] if w['wm'] == 'io.github.win11shell.Settings')
        before_click = test.snapshot()
        click = test.pointer(control['frame'][0] + 60, control['frame'][1] + 16)
        h.record('launch-focus.cancel-real-click', {'before': before_click, 'click': click,
            'immediateAfter': test.snapshot(), 'inputProbe': test.input_probe('read')})
        samples = test.expect('later real user click cancels pending quiet launch', 'cancelled-quiet', seconds=2.5, focused=False)
        h.check('user cancellation preserves the control application focus', any(w['wm'] == 'io.github.win11shell.Settings'
            and w['focus'] for w in samples[-1]['windows']))
        h.screenshot('launch-focus-final', settle=0)
    finally:
        try:
            input_probe = test.input_probe('read')
            h.record('launch-focus.input-probe', input_probe)
        finally:
            try:
                test.input_probe('restore')
            finally:
                test.cleanup()
        atomic(h.hm.RUN / 'logs/launch-focus-proof.json', {'cases': test.cases,
            'fixtureStates': {name: test.states(name) for name in IDS}, 'waylandOnly': True,
            'inputProbe': input_probe, 'realInputWithoutPreFocus': True, 'activeSessionTouched': False})
    failed = [check['check'] for check in h.results['checks'] if not check['ok']]
    h.require('all isolated launch focus checks passed', not failed, failed=failed)
