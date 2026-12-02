#!/usr/bin/env python3
"""Owned GTK fixture for launch-focus.py; refuses to run outside the private harness.

Normal Exec creates a quiet window. The unique Gtk.Application receives real GIO
D-Bus activations. A deliberate lossy mode drops only launch platform tokens,
modelling apps which forward an activation without forwarding its startup data.
Only this fixture's private JSON files are read/written; no shell or live IPC.
"""
import argparse
import json
import os
from pathlib import Path
import re
import signal
import sys
import tempfile
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--root', type=Path, required=True)
parser.add_argument('--app-id', required=True)
parser.add_argument('--kind', choices=('normal', 'application'), required=True)
args = parser.parse_args()
run = Path(os.environ.get('WIN11_GE0C_RUN', '/missing')).resolve(strict=True)
root = args.root.resolve(strict=True)
assert os.geteuid() != 0 and root.parent == run / 'tmp/launch-focus'
assert not args.root.is_symlink() and run.name == 'run'
assert re.fullmatch(r'org\.example\.WinPointLaunchFocus[A-Za-z]+', args.app_id)
assert os.environ.get('WAYLAND_DISPLAY') == 'w11-wl' and os.environ.get('GDK_BACKEND') in (None, 'wayland')
assert not os.environ.get('DISPLAY')
os.environ['GDK_BACKEND'] = 'wayland'
initial = json.loads((root / 'next.json').read_text())
token_present = bool(os.environ.get('XDG_ACTIVATION_TOKEN') or os.environ.get('DESKTOP_STARTUP_ID'))
if initial.get('stripToken'):
    os.environ.pop('XDG_ACTIVATION_TOKEN', None)
    os.environ.pop('DESKTOP_STARTUP_ID', None)

import gi  # noqa: E402
gi.require_version('Gtk', '3.0')
from gi.repository import GLib, Gio  # noqa: E402
GLib.set_prgname(args.app_id)
from gi.repository import Gtk  # noqa: E402

os.umask(0o077)
pid = os.getpid()
started_ticks = Path('/proc/self/stat').read_text().rsplit(')', 1)[1].split()[19]
state_path = root / ('state-' + str(pid) + '.json')
event_path = root / ('events-' + str(pid) + '.jsonl')
windows = []
activations = 0
last_command = json.loads((root / 'command.json').read_text())['serial'] if (root / 'command.json').exists() else 0
application = None
platform_token_present = False


def atomic(path, value):
    fd, temporary = tempfile.mkstemp(prefix='.fixture-', dir=root)
    try:
        with os.fdopen(fd, 'w') as stream:
            json.dump(value, stream)
            stream.write('\n')
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def event(kind, **values):
    with event_path.open('a') as stream:
        stream.write(json.dumps({'event': kind, 'pid': pid, 'monotonic': time.monotonic(), **values}) + '\n')


def save():
    atomic(state_path, {'pid': pid, 'startTicks': started_ticks, 'appId': args.app_id,
        'kind': args.kind, 'activations': activations, 'tokenWasPresent': token_present,
        'platformTokenWasPresent': platform_token_present,
        'windows': [{'tag': tag, 'title': window.get_title(), 'visible': window.get_visible(),
                     'mapped': window.get_mapped(), 'active': window.is_active()}
                    for tag, window in windows]})


def plan():
    value = json.loads((root / 'next.json').read_text())
    assert re.fullmatch('[a-z0-9-]{1,48}', value['tag'])
    assert value['op'] in ('new', 'reuse', 'silent')
    assert isinstance(value['delayMs'], int) and 0 <= value['delayMs'] <= 2000
    return value


def quit_owned(*_):
    event('quit')
    if application is not None:
        application.quit()
    else:
        Gtk.main_quit()
    return GLib.SOURCE_REMOVE


def create(tag):
    window = Gtk.ApplicationWindow(application=application) if application else Gtk.Window()
    window.set_title('WP Focus ' + tag)
    window.set_default_size(360, 240)
    window.add(Gtk.Label(label='Private launch focus fixture'))
    windows.append((tag, window))
    window.connect('map-event', lambda *_: (event('mapped', tag=tag), save(), False)[-1])
    window.connect('notify::is-active', lambda *_: save())
    # No present(), no urgency hint, no direct compositor activation in this path.
    window.show_all()
    event('window-created', tag=tag, quiet=True)
    save()


def perform(value):
    op, tag = value['op'], value['tag']
    if op == 'new':
        create(tag)
    elif op == 'reuse':
        candidates = [window for existing, window in windows if existing == value.get('reuseTag')]
        window = (candidates or [window for _, window in windows])[-1]
        # A legacy single-instance app requests attention with its old startup data.
        window.present()
        event('present', tag=tag)
    else:
        event('silent', tag=tag)
    save()
    return GLib.SOURCE_REMOVE


def activate():
    global activations
    activations += 1
    value = plan()
    event('activate', tag=value['tag'], operation=value['op'], delayMs=value['delayMs'])
    save()
    GLib.timeout_add(max(1, value['delayMs']), perform, value)


class Fixture(Gtk.Application):
    def do_startup(self):
        Gtk.Application.do_startup(self)
        self.hold()
        event('registered')

    def do_before_emit(self, data):
        global platform_token_present
        keys = data.unpack().keys()
        token_keys = {'desktop-startup-id', 'activation-token', 'xdg-activation-token'}
        platform_token_present = platform_token_present or bool(set(keys) & token_keys)
        if plan().get('stripToken'):
            data = GLib.Variant('a{sv}', {key: data.lookup_value(key, None) for key in keys if key not in token_keys})
        # Chain up even in lossy mode; only startup tokens are intentionally omitted.
        Gtk.Application.do_before_emit(self, data)

    def do_activate(self):
        activate()


def poll():
    global last_command
    path = root / 'command.json'
    if path.exists():
        value = json.loads(path.read_text())
        if value['serial'] > last_command:
            last_command = value['serial']
            event('command', operation=value['op'])
            if value['op'] == 'quit':
                return quit_owned()
            assert value['op'] in ('present', 'new')
            if value['op'] == 'new':
                create(value['tag'])
            else:
                target = next(window for tag, window in windows if tag == value['tag'])
                target.present()
            save()
    return GLib.SOURCE_CONTINUE


for sig in (signal.SIGTERM, signal.SIGINT):
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, sig, quit_owned)
GLib.timeout_add(40, poll)
GLib.timeout_add_seconds(120, quit_owned)
event('started', tokenWasPresent=token_present)
if args.kind == 'application':
    application = Fixture(application_id=args.app_id, flags=Gio.ApplicationFlags.FLAGS_NONE)
    status = application.run([sys.argv[0]])
else:
    activate()
    Gtk.main()
    status = 0
event('stopped')
raise SystemExit(status)
