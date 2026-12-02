#!/usr/bin/env python3
"""Exercise the real win11-launch ACK on a new, isolated D-Bus (no GUI).

Default: print the plan. Explicit --run --launcher BIN --report NEW.json runs it.
Optional --before-launcher BIN also reproduces the old premature success ACK.
The only application/Exec targets are this file's private fixture. No user bus,
system bus, display, desktop preferences or installed application is used.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import selectors
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

APP = 'org.example.WinPointLaunchCompletion'
TOKEN = 'private-launch-completion-token'
MARKER = 'winpoint-launch-completion-v1'
CHILDREN = []
SPAWNING = CLOSING = CANCELLED = False


def interrupt(_signum, _frame):
    global CANCELLED
    CANCELLED = True
    if not SPAWNING and not CLOSING:
        raise InterruptedError('Private launch fixture cancelled')


def spawn(argv, **kwargs):
    global SPAWNING
    SPAWNING = True
    try:
        child = subprocess.Popen(argv, start_new_session=True, **kwargs)
        CHILDREN.append(child)
    finally:
        SPAWNING = False
    if CANCELLED:
        raise InterruptedError('Private launch fixture cancelled')
    return child


def stop_children():
    global CLOSING
    CLOSING = True
    for child in reversed(CHILDREN):
        if child.poll() is None:
            try:
                os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                child.wait(timeout=3)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
        child.wait()
    CLOSING = False


def digest(path):
    with Path(path).open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def guard(root):
    root = Path(root).resolve()
    assert (root / 'marker').read_text() == MARKER
    assert root.stat().st_uid == os.getuid() and root.stat().st_mode & 0o077 == 0
    assert os.environ['DBUS_SESSION_BUS_ADDRESS'].split(',')[0] == 'unix:path=' + str(root / 'bus')
    assert os.environ['DBUS_SYSTEM_BUS_ADDRESS'] == 'unix:path=' + str(root / 'no-system-bus')
    assert not (root / 'no-system-bus').exists()
    assert not os.environ.get('DISPLAY') and not os.environ.get('WAYLAND_DISPLAY')
    return root


def events(root):
    path = root / 'events.jsonl'
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def startup_stage(root, stage):
    with (root / 'startup.jsonl').open('a') as stream:
        stream.write(json.dumps(dict(stage=stage, monotonic=time.monotonic())) + '\n')


def diagnostics(root, bus, service):
    return dict(busExit=bus.poll() if bus else None, serviceExit=service.poll() if service else None,
        **{name: (root / name).read_text(errors='replace')[-8192:]
           for name in ('startup.jsonl', 'bus.stderr', 'service.stderr', 'launcher.stderr')
           if (root / name).exists()})


def serve(root):
    root = guard(root)
    startup_stage(root, 'service-import-gio')
    import gi
    gi.require_version('Gio', '2.0')
    from gi.repository import Gio, GLib
    startup_stage(root, 'service-connect-and-hello')
    bus = Gio.DBusConnection.new_for_address_sync(os.environ['DBUS_SESSION_BUS_ADDRESS'],
        Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
    startup_stage(root, 'service-connected')
    xml = '''<node><interface name="org.freedesktop.Application">
      <method name="Activate"><arg type="a{sv}" direction="in"/></method>
      <method name="Open"><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/></method>
    </interface></node>'''
    def record(value):
        with (root / 'events.jsonl').open('a') as stream:
            stream.write(json.dumps(value) + '\n')
            stream.flush()
    def method(_bus, _sender, _path, _iface, name, params, invocation):
        case = json.loads((root / 'case.json').read_text())
        args = params.unpack()
        platform = args[-1]
        record(dict(event='received', method=name, uris=args[0] if name == 'Open' else [],
            tokenMatches=platform.get('desktop-startup-id') == TOKEN
                and platform.get('activation-token') == TOKEN))
        def finish():
            record(dict(event='replied', error=bool(case.get('error'))))
            if case.get('error'):
                invocation.return_dbus_error('org.example.LaunchRefused', 'fixture activation refused')
            else:
                invocation.return_value(GLib.Variant('()', ()))
            return False
        if not case.get('never'):
            GLib.timeout_add(case['delayMs'], finish)
    node = Gio.DBusNodeInfo.new_for_xml(xml)
    registration = bus.register_object('/' + APP.replace('.', '/'), node.interfaces[0], method, None, None)
    startup_stage(root, 'service-request-name')
    answer = bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
        'RequestName', GLib.Variant('(su)', (APP, 0)), GLib.VariantType('(u)'),
        Gio.DBusCallFlags.NONE, 2000, None)
    assert answer.unpack() == (1,)
    startup_stage(root, 'service-ready')
    (root / 'ready').write_text('ready')
    try:
        GLib.MainLoop().run()
    finally:
        bus.unregister_object(registration)
        bus.close_sync(None)


def exec_marker(root):
    root = guard(root)
    with (root / 'exec.jsonl').open('a') as stream:
        stream.write(json.dumps(dict(arguments=sys.argv[3:], tokenMatches=os.environ.get('XDG_ACTIVATION_TOKEN') == TOKEN)) + '\n')


def until(check, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        answer = check()
        if answer:
            return answer
        time.sleep(.01)
    raise TimeoutError('Private launch fixture timed out')


def run_case(root, env, launcher, request, *, error=False, never=False, legacy=False):
    for name in ('events.jsonl', 'exec.jsonl'):
        (root / name).unlink(missing_ok=True)
    (root / 'case.json').write_text(json.dumps(dict(delayMs=700, error=error, never=never)))
    ack = root / 'ack'
    ack.unlink(missing_ok=True)
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(str(ack))
        listener.listen(1)
        listener.settimeout(13)
        started = time.monotonic()
        with (root / 'launcher.stdout').open('wb') as stdout, (root / 'launcher.stderr').open('wb') as stderr:
            child = spawn([str(launcher), json.dumps({**request, 'ack': str(ack)})],
                env=env, cwd=root, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr)
            with listener.accept()[0] as stream:
                stream.settimeout(2)
                raw = b''
                while block := stream.recv(4096):
                    raw += block
            elapsed = time.monotonic() - started
            rc = child.wait(timeout=3)
        reply = json.loads(raw)
    received = [x for x in events(root) if x['event'] == 'received']
    replied = [x for x in events(root) if x['event'] == 'replied']
    result = dict(elapsedSeconds=round(elapsed, 3), exitCode=rc, ack=reply,
        calls=received, repliesBeforeAck=len(replied))
    if legacy:
        assert rc == 0 and reply['ok'] is True and not replied, result
        # Let the old queued operation finish before reusing this one private service.
        time.sleep(.9)
        result['prematureSuccessReproduced'] = True
    elif never:
        assert rc != 0 and reply['ok'] is False and 9 <= elapsed < 12, result
        assert len(received) == 1 and not replied, result
        assert not (root / 'exec.jsonl').exists(), result
    elif request.get('plainExec'):
        assert rc == 0 and reply['ok'] is True and not received, result
        until(lambda: (root / 'exec.jsonl').exists(), 3)
        rows = [json.loads(line) for line in (root / 'exec.jsonl').read_text().splitlines()]
        assert len(rows) == 1 and rows[0]['tokenMatches'], rows
        assert rows[0]['arguments'] == request.get('uris', []), rows
    else:
        assert elapsed >= .65 and len(received) == len(replied) == 1, result
        assert received[0]['tokenMatches'], result
        assert not (root / 'exec.jsonl').exists(), result
        assert (rc == 0 and reply['ok'] is True) if not error else (rc != 0 and reply['ok'] is False), result
        if error:
            assert 'fixture activation refused' in reply['error'], result
        else:
            assert received[0]['uris'] == request.get('uris', [request['uri']] if 'uri' in request else []), result
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--run', action='store_true')
    parser.add_argument('--launcher', type=Path)
    parser.add_argument('--before-launcher', type=Path)
    parser.add_argument('--report', type=Path)
    args = parser.parse_args()
    if not args.run:
        print(json.dumps(dict(plan=True, run='--run --launcher /absolute/new/win11-launch --report /new/report.json',
            checks=['delayed desktop Activate/Open', 'delayed default URI Open', 'activation errors in both routes',
                'Exec-only exactly once', 'bounded unanswered activation', 'optional pre-fix premature ACK'],
            privateBus=True, gui=False, installed=False)))
        return
    assert args.launcher and args.launcher.is_absolute() and args.launcher.is_file()
    assert args.report and args.report.is_absolute() and not args.report.exists()
    assert not args.before_launcher or args.before_launcher.is_absolute() and args.before_launcher.is_file()
    for signum in (signal.SIGTERM, signal.SIGINT):
        signal.signal(signum, interrupt)
    report = dict(ok=False, launcherSha256=digest(args.launcher), checks={}, gui=False, installed=False)
    try:
        with tempfile.TemporaryDirectory(prefix='w11-launch-') as temporary:
            root = Path(temporary)
            bus = service = None
            try:
                (root / 'marker').write_text(MARKER)
                for name in ('home', 'config', 'data', 'cache', 'runtime', 'empty', 'bin'):
                    (root / name).mkdir(mode=0o700)
                launcher = root / 'bin/win11-launch'
                shutil.copy2(args.launcher, launcher)
                assert digest(launcher) == report['launcherSha256']
                env = dict(PATH='/usr/bin:/bin', HOME=str(root / 'home'), LC_ALL='C.UTF-8',
                    XDG_CONFIG_HOME=str(root / 'config'), XDG_CONFIG_DIRS=str(root / 'empty'),
                    XDG_DATA_HOME=str(root / 'data'), XDG_DATA_DIRS=str(root / 'empty'),
                    XDG_CACHE_HOME=str(root / 'cache'), XDG_RUNTIME_DIR=str(root / 'runtime'), TMPDIR=str(root),
                    GSETTINGS_BACKEND='memory', GIO_USE_VFS='local', NO_AT_BRIDGE='1', GTK_A11Y='none',
                    DBUS_SYSTEM_BUS_ADDRESS='unix:path=' + str(root / 'no-system-bus'),
                    XDG_ACTIVATION_TOKEN=TOKEN, DESKTOP_STARTUP_ID=TOKEN)
                config = root / 'bus.conf'
                config.write_text('<busconfig><type>session</type><keep_umask/><listen>unix:path=' + str(root / 'bus')
                    + '</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/>'
                    + '<allow receive_sender="*"/><allow own="*"/></policy></busconfig>')
                startup_deadline = time.monotonic() + 10
                startup_stage(root, 'runner-start-private-bus')
                with (root / 'bus.stderr').open('wb') as stderr:
                    bus = spawn(['/usr/bin/dbus-daemon', '--nofork', '--config-file=' + str(config), '--print-address=1'],
                        env=env, stdout=subprocess.PIPE, stderr=stderr)
                with selectors.DefaultSelector() as selector:
                    selector.register(bus.stdout, selectors.EVENT_READ)
                    assert selector.select(3), 'Private bus did not start'
                    env['DBUS_SESSION_BUS_ADDRESS'] = bus.stdout.readline().decode().strip()
                assert env['DBUS_SESSION_BUS_ADDRESS'].split(',')[0] == 'unix:path=' + str(root / 'bus')
                startup_stage(root, 'runner-private-bus-address-ready')
                script = Path(__file__).resolve()
                with (root / 'service.stderr').open('wb') as stderr:
                    service = spawn(['/usr/bin/python3', '-I', '-B', str(script), '--service', str(root)], env=env,
                        stdout=subprocess.DEVNULL, stderr=stderr)
                until(lambda: (root / 'ready').exists() or service.poll() is not None,
                    max(0, startup_deadline - time.monotonic()))
                assert service.poll() is None and (root / 'ready').exists(), (root / 'service.stderr').read_text()
                report['startupSeconds'] = round(10 - (startup_deadline - time.monotonic()), 3)
                apps = root / 'data/applications'
                apps.mkdir()
                command = '/usr/bin/python3 -I -B ' + shlex.quote(str(script)) + ' --exec-marker ' + str(root) + ' %U'
                desktop = apps / (APP + '.desktop')
                desktop.write_text('[Desktop Entry]\nType=Application\nName=Private launch fixture\nExec=' + command
                    + '\nDBusActivatable=true\nStartupNotify=true\nMimeType=x-scheme-handler/w11completion;\n')
                plain = apps / 'org.example.WinPointPlainExec.desktop'
                plain.write_text(desktop.read_text().replace('DBusActivatable=true', 'DBusActivatable=false'))
                (root / 'config/mimeapps.list').write_text('[Default Applications]\nx-scheme-handler/w11completion=' + APP + '.desktop;\n')
                (apps / 'mimeinfo.cache').write_text('[MIME Cache]\nx-scheme-handler/w11completion=' + APP + '.desktop;\n')
                activate = dict(action='desktop', filename=str(desktop))
                if args.before_launcher:
                    previous = root / 'bin/before-launch'
                    shutil.copy2(args.before_launcher, previous)
                    report['beforeLauncherSha256'] = digest(previous)
                    report['before'] = run_case(root, env, previous, activate, error=True, legacy=True)
                cases = [('desktopActivate', activate), ('desktopOpen', dict(action='desktop', filename=str(desktop),
                    uris=['file:///tmp/private%20%23%C3%A9.txt', 'file:///tmp/private%252.txt'])),
                    ('defaultUri', dict(action='default', uri='w11completion://private/space%20%23%C3%A9'))]
                for name, request in cases:
                    report['checks'][name] = run_case(root, env, launcher, request)
                report['checks']['desktopError'] = run_case(root, env, launcher, activate, error=True)
                report['checks']['defaultError'] = run_case(root, env, launcher, cases[2][1], error=True)
                report['checks']['plainExec'] = run_case(root, env, launcher,
                    dict(action='desktop', filename=str(plain), uris=['w11completion://literal/%23'], plainExec=True))
                report['checks']['activationTimeout'] = run_case(root, env, launcher, activate, never=True)
                assert digest(launcher) == report['launcherSha256']
            finally:
                # Preserve the last phase and bounded stderr before deleting the
                # private tree, including on an early handshake/startup failure.
                report['fixtureDiagnostics'] = diagnostics(root, bus, service)
                stop_children()
        report.update(ok=True, privateTreeRemoved=True, fixtureProcessesStopped=True)
    except BaseException as error:
        report['error'] = type(error).__name__ + ': ' + str(error)
        raise
    finally:
        with args.report.open('x') as stream:
            stream.write(json.dumps(report, indent=2) + '\n')
        print(json.dumps(report), flush=True)


if __name__ == '__main__':
    if len(sys.argv) >= 3 and sys.argv[1] == '--service':
        serve(sys.argv[2])
    elif len(sys.argv) >= 3 and sys.argv[1] == '--exec-marker':
        exec_marker(sys.argv[2])
    else:
        main()
