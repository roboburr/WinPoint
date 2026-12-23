"""polkit for the GNOME harness's private session (scenarios/uac-prompt.py): a stand-in polkitd, its agent helper and
pkexec's authorization step, so GNOME Shell's own polkit agent (and the WinPoint extension's restyle of its dialog)
is driven exactly as on a real system, while no root helper, no PAM and no real password are involved.

    python3 -I -B fake_polkit.py serve CALLS_JSONL TEST_PASSWORD     # prints "ready" once it owns its name
    python3 -I -B fake_polkit.py pkexec PROGRAM [ARG...]               # prints one JSON line, exits as pkexec does

serve (one process, inside the sandbox, a child of the harness):
* owns org.freedesktop.PolicyKit1 on the private system bus with polkitd's Authority interface: agents register
  (RegisterAuthenticationAgent[WithOptions]); CheckAuthorization with AllowUserInteraction picks the subject's agent
  and calls its BeginAuthentication (action, message, icon, details, cookie, identities: the sandbox's own user, as an
  administrator); the reply is authorized once the helper confirmed the cookie, dismissed when the agent answered
  org.freedesktop.PolicyKit1.Error.Cancelled (No or Escape), as polkitd answers;
* the message is polkitd's: details["polkit.message"] (pkexec's "Authentication is needed to run `$(cmdline_short)'
  as the super user") with $(key) expanded from the details;
* listens on /run/polkit/agent-helper.socket, the socket libpolkit-agent-1 127 (PolkitAgentSession) tries before it
  spawns polkit-agent-helper-1. /run is the sandbox's own tmpfs (README, "What it guards"): nothing on the host. It
  speaks polkit-agent-helper-1's protocol (user name and cookie in; PAM_PROMPT_ECHO_OFF/PAM_ERROR_MSG/PAM_TEXT_INFO
  lines and SUCCESS or FAILURE out) and accepts only TEST_PASSWORD, a fixture value of the scenario;
* gives the sandbox's user a display session in /run/systemd/users/UID (DISPLAY=winpoint-harness): GNOME Shell
  registers its agent for its own session (polkit_unix_session_new_for_process_sync), and with no logind libpolkit
  finds it only through that file (sd_uid_get_display). Only inside the harness's sandbox (PID 1 is bwrap, as the
  harness's guard checks), and never over a file that is there;
* every call and every helper exchange is one JSON line in CALLS_JSONL (the password itself is never logged).

pkexec: CheckAuthorization for org.freedesktop.policykit.exec with pkexec's details and AllowUserInteraction, then
runs PROGRAM (as this user: the harness has no root) and exits with its status; 126 when the request was dismissed,
127 when it was not authorized, as pkexec does.
"""
from __future__ import annotations

import json
import os
import pwd
import re
import subprocess
import sys
import time
import warnings

warnings.simplefilter('ignore', DeprecationWarning)
from gi.repository import Gio, GLib  # noqa: E402

AUTHORITY = 'org.freedesktop.PolicyKit1'
PATH = '/org/freedesktop/PolicyKit1/Authority'
IFACE = 'org.freedesktop.PolicyKit1.Authority'
AGENT_IFACE = 'org.freedesktop.PolicyKit1.AuthenticationAgent'
CANCELLED = 'org.freedesktop.PolicyKit1.Error.Cancelled'
SOCKET = '/run/polkit/agent-helper.socket'
SESSION = 'winpoint-harness'
EXEC_ACTION = 'org.freedesktop.policykit.exec'
# pkexec.c: the message for org.freedesktop.policykit.exec as root (gettext domain polkit-1)
EXEC_MESSAGE = "Authentication is needed to run `$(cmdline_short)' as the super user"
ALLOW_USER_INTERACTION = 1
XML = f'''<node><interface name="{IFACE}">
  <method name="EnumerateActions"><arg type="s" direction="in"/><arg type="a(ssssssuuua{{ss}})" direction="out"/></method>
  <method name="CheckAuthorization">
    <arg type="(sa{{sv}})" direction="in"/><arg type="s" direction="in"/><arg type="a{{ss}}" direction="in"/>
    <arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="(bba{{ss}})" direction="out"/></method>
  <method name="CancelCheckAuthorization"><arg type="s" direction="in"/></method>
  <method name="RegisterAuthenticationAgent">
    <arg type="(sa{{sv}})" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/></method>
  <method name="RegisterAuthenticationAgentWithOptions">
    <arg type="(sa{{sv}})" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="a{{sv}}" direction="in"/></method>
  <method name="UnregisterAuthenticationAgent"><arg type="(sa{{sv}})" direction="in"/><arg type="s" direction="in"/></method>
  <method name="AuthenticationAgentResponse"><arg type="s" direction="in"/><arg type="(sa{{sv}})" direction="in"/></method>
  <method name="AuthenticationAgentResponse2">
    <arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="(sa{{sv}})" direction="in"/></method>
  <signal name="Changed"/>
  <property name="BackendName" type="s" access="read"/>
  <property name="BackendVersion" type="s" access="read"/>
  <property name="BackendFeatures" type="u" access="read"/>
</interface></node>'''


def expand(message: str, details: dict) -> str:
    """polkitd's expansion of $(key) in a message from the request's details."""
    return re.sub(r'\$\(([^)]+)\)', lambda m: details.get(m.group(1), m.group(0)), message)


class Polkitd:
    def __init__(self, calls: str, password: str):
        self.log = open(calls, 'a', buffering=1)
        self.password = password
        self.agent = None           # (unique name, object path, locale)
        self.pending = {}           # cookie → {'identities': [uid], 'confirmed': bool, 'cancellation': str}
        self.cancellations = {}     # cancellation id → cookie
        self.serial = 0
        self.bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
        info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
        self.bus.register_object(PATH, info, self.call, self.get, None)

    def note(self, **entry):
        self.log.write(json.dumps({'t': round(time.monotonic(), 3), **entry}) + '\n')

    def get(self, _conn, _sender, _path, _iface, name):
        return {'BackendName': GLib.Variant('s', 'winpoint-harness'), 'BackendVersion': GLib.Variant('s', '127'),
                'BackendFeatures': GLib.Variant('u', 1)}[name]

    def call(self, _conn, sender, _path, _iface, method, params, invocation):
        if method in ('RegisterAuthenticationAgent', 'RegisterAuthenticationAgentWithOptions'):
            subject, locale, path = params.unpack()[:3]
            self.agent = (sender, path, locale)
            self.note(method=method, sender=sender, subject=subject[0], locale=locale, path=path)
            invocation.return_value(None)
        elif method == 'UnregisterAuthenticationAgent':
            if self.agent and self.agent[0] == sender:
                self.agent = None
            self.note(method=method, sender=sender)
            invocation.return_value(None)
        elif method == 'CheckAuthorization':
            self.check(sender, params, invocation)
        elif method == 'CancelCheckAuthorization':
            (cancellation,) = params.unpack()
            cookie = self.cancellations.get(cancellation)
            self.note(method=method, cancellation=cancellation, cookie=cookie)
            if cookie and self.agent:
                self.bus.call(self.agent[0], self.agent[1], AGENT_IFACE, 'CancelAuthentication',
                              GLib.Variant('(s)', (cookie,)), None, Gio.DBusCallFlags.NONE, -1, None, None)
            invocation.return_value(None)
        elif method in ('AuthenticationAgentResponse', 'AuthenticationAgentResponse2'):
            # polkitd accepts these from root only, and the real helper runs as root; this helper lives in this
            # process and confirms its cookies itself (confirm()), so a call from outside is refused here
            self.note(method=method, sender=sender, refused=True)
            invocation.return_dbus_error('org.freedesktop.PolicyKit1.Error.NotAuthorized', 'Only the helper answers')
        elif method == 'EnumerateActions':
            self.note(method=method)
            invocation.return_value(GLib.Variant('(a(ssssssuuua{ss}))', ([],)))
        else:
            invocation.return_dbus_error('org.freedesktop.DBus.Error.UnknownMethod', method)

    def check(self, sender, params, invocation):
        subject, action, details, flags, cancellation = params.unpack()
        entry = {'method': 'CheckAuthorization', 'sender': sender, 'action': action, 'flags': flags,
                 'details': {k: v for k, v in details.items() if not k.startswith('polkit.')}}
        if not flags & ALLOW_USER_INTERACTION or not self.agent:
            self.note(**entry, answer='challenge' if not self.agent else 'no-interaction')
            invocation.return_value(GLib.Variant('((bba{ss}))', ((False, True, {}),)))
            return
        self.serial += 1
        cookie = f'winpoint-harness-{os.getpid()}-{self.serial}'
        uid = os.getuid()
        self.pending[cookie] = {'uid': uid, 'confirmed': False}
        if cancellation:
            self.cancellations[cancellation] = cookie
        message = expand(details.get('polkit.message') or 'Authentication is required', details)
        identities = [('unix-user', {'uid': GLib.Variant('u', uid)})]
        agent_details = {k: v for k, v in details.items() if not k.startswith('polkit.')}
        self.note(**entry, cookie=cookie, message=message, agent=self.agent[0])

        def done(conn, result):
            state = self.pending.pop(cookie, {})
            try:
                conn.call_finish(result)
                outcome = 'authorized' if state.get('confirmed') else 'not-authorized'
            except GLib.Error as error:
                outcome = 'dismissed' if CANCELLED in (Gio.DBusError.get_remote_error(error) or '') else 'error'
                self.note(method='BeginAuthentication', cookie=cookie, error=error.message)
            self.note(method='BeginAuthentication', cookie=cookie, outcome=outcome)
            answer = (outcome == 'authorized', False, {'polkit.dismissed': 'true'} if outcome == 'dismissed' else {})
            invocation.return_value(GLib.Variant('((bba{ss}))', (answer,)))

        self.bus.call(self.agent[0], self.agent[1], AGENT_IFACE, 'BeginAuthentication',
                      GLib.Variant('(sssa{ss}sa(sa{sv}))', (action, message, '', agent_details, cookie, identities)),
                      None, Gio.DBusCallFlags.NONE, GLib.MAXINT32, None, done)

    # ---- polkit-agent-helper-1, socket-activated (libpolkit-agent-1 127: PolkitAgentSession) ----
    def listen(self):
        os.makedirs(os.path.dirname(SOCKET), exist_ok=True)
        if os.path.exists(SOCKET):
            os.unlink(SOCKET)
        self.service = Gio.SocketService()
        self.service.add_address(Gio.UnixSocketAddress.new(SOCKET), Gio.SocketType.STREAM, Gio.SocketProtocol.DEFAULT,
                                 None)
        self.service.connect('incoming', self.incoming)
        self.service.start()

    def incoming(self, _service, connection, _source):
        Helper(self, connection)
        return True


class Helper:
    """One PolkitAgentSession: polkit-agent-helper-1's side of the conversation, one password try."""

    def __init__(self, polkitd: Polkitd, connection):
        self.d = polkitd
        self.connection = connection
        self.input = Gio.DataInputStream.new(connection.get_input_stream())
        self.output = connection.get_output_stream()
        self.user = self.cookie = None
        self.read(self.on_user)

    def read(self, then):
        def ready(stream, result):
            try:
                line, _ = stream.read_line_finish_utf8(result)
            except GLib.Error:
                line = None
            then(line)
        self.input.read_line_async(GLib.PRIORITY_DEFAULT, None, ready)

    def write(self, line):
        self.output.write_all((line + '\n').encode(), None)

    def on_user(self, line):
        self.user = line
        self.read(self.on_cookie)

    def on_cookie(self, line):
        self.cookie = line
        state = self.d.pending.get(line or '')
        try:
            uid = pwd.getpwnam(self.user or '').pw_uid
        except KeyError:
            uid = None
        if not state or uid != state['uid']:
            self.d.note(helper='refused', user=self.user, cookie=self.cookie)
            self.finish('FAILURE')
            return
        self.d.note(helper='asks', user=self.user, cookie=self.cookie)
        self.write('PAM_PROMPT_ECHO_OFF Password: ')
        self.read(self.on_answer)

    def on_answer(self, line):
        right = line == self.d.password
        self.d.note(helper='answer', cookie=self.cookie, right=right, empty=not line)
        if right and self.cookie in self.d.pending:
            self.d.pending[self.cookie]['confirmed'] = True
            # polkit-agent-helper-1 tells polkitd (AuthenticationAgentResponse2) before it says SUCCESS
            self.d.note(method='AuthenticationAgentResponse2', helper=True, cookie=self.cookie)
            self.finish('SUCCESS')
        else:
            # pam_unix's delay after a wrong password, shortened
            GLib.timeout_add(400, lambda: (self.finish('FAILURE'), GLib.SOURCE_REMOVE)[1])

    def finish(self, word):
        try:
            self.write(word)
            self.connection.close(None)
        except GLib.Error:
            pass


def in_sandbox() -> bool:
    """PID 1 is bwrap (harness.py guard): /run is then the sandbox's own tmpfs."""
    try:
        with open('/proc/1/comm') as comm:
            return comm.read().strip() == 'bwrap'
    except OSError:
        return False


def display_session() -> None:
    """The user's display session for libpolkit's fallback (sd_uid_get_display), in the sandbox's own /run."""
    path = f'/run/systemd/users/{os.getuid()}'
    if not os.path.lexists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, 'x') as users:
            users.write(f'DISPLAY={SESSION}\n')


def serve(calls: str, password: str) -> None:
    if not in_sandbox():
        sys.exit('fake_polkit.py serve runs only inside the GNOME harness sandbox (PID 1 is not bwrap)')
    display_session()
    polkitd = Polkitd(calls, password)
    polkitd.listen()
    loop = GLib.MainLoop()
    Gio.bus_own_name_on_connection(polkitd.bus, AUTHORITY, Gio.BusNameOwnerFlags.NONE,
                                   lambda *a: print('ready', flush=True), lambda *a: loop.quit())
    loop.run()


def start_time(pid: int) -> int:
    """The subject's start time (field 22 of /proc/PID/stat), as polkit's unix-process subject carries it."""
    with open(f'/proc/{pid}/stat') as stat:
        return int(stat.read().rsplit(')', 1)[1].split()[19])


def pkexec(argv: list[str]) -> int:
    program, command = argv[0], ' '.join(argv)
    details = {'user': 'root', 'user.gecos': 'root', 'user.display': 'root', 'program': program,
               'command_line': command, 'cmdline_short': command,
               'polkit.message': EXEC_MESSAGE, 'polkit.gettext_domain': 'polkit-1'}
    pid = os.getpid()
    subject = ('unix-process', {'pid': GLib.Variant('u', pid), 'start-time': GLib.Variant('t', start_time(pid)),
                                'uid': GLib.Variant('i', os.getuid())})
    bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
    try:
        reply = bus.call_sync(AUTHORITY, PATH, IFACE, 'CheckAuthorization',
                              GLib.Variant('((sa{sv})sa{ss}us)', (subject, EXEC_ACTION, details,
                                                                   ALLOW_USER_INTERACTION, '')),
                              GLib.VariantType('((bba{ss}))'), Gio.DBusCallFlags.ALLOW_INTERACTIVE_AUTHORIZATION,
                              GLib.MAXINT32, None)
    except GLib.Error as error:
        print(json.dumps({'error': error.message}), flush=True)
        return 127
    authorized, _challenge, result = reply.unpack()[0]
    if not authorized:
        dismissed = result.get('polkit.dismissed') == 'true'
        print(json.dumps({'authorized': False, 'dismissed': dismissed}), flush=True)
        return 126 if dismissed else 127
    status = subprocess.call(argv)
    print(json.dumps({'authorized': True, 'status': status}), flush=True)
    return status


if __name__ == '__main__':
    if sys.argv[1:2] == ['serve'] and len(sys.argv) == 4:
        serve(sys.argv[2], sys.argv[3])
    elif sys.argv[1:2] == ['pkexec'] and len(sys.argv) > 2:
        sys.exit(pkexec(sys.argv[2:]))
    else:
        sys.exit(__doc__)
