"""WinPoint's graphical installer in Python with PyGObject and GTK 4. Nothing is compiled.

The window opens straight away. The bundled backend owns the install protocol and runs in a
private terminal. This process stays unprivileged throughout. setup.c is the same wizard in C
for systems without PyGObject or the GTK 4 typelib.
Exit status 3 means GTK could not start (no window was shown), so the launcher can use setup.c."""
import fcntl
import importlib.util
import os
from pathlib import Path
import re
import shlex
import signal
import struct
import subprocess
import sys
import termios
import time

PYTHON = "/usr/bin/python3"
APP_ID = "io.github.win11shell.Setup"
USAGE = "WinPoint Setup [--lang nl|en] [--self-test]"
NO_GTK = 3
# Give the backend the terminal as its controlling terminal, as forkpty() does, so sudo and
# pkexec can ask there. subprocess forks in C, so no Python code runs between fork and exec.
TRAMPOLINE = ("import fcntl, os, sys, termios\n"
              "fcntl.ioctl(0, termios.TIOCSCTTY, 0)\n"
              "os.execv(sys.executable, [sys.executable, *sys.argv[1:]])\n")
PROBING, READY, INSTALLING, DENIED, FAILED, DONE = range(6)
UNKNOWN, UBUNTU, HYPRLAND = range(3)
CHECKING, DOWNLOADING, EXTRACTING, BUILDING, APPLYING, COMPLETED = range(6)
STAGE_NAMES = ("checking", "downloading", "extracting", "building", "installing", "completed")
MIGRATION_NONE, MIGRATION_PAUSE, MIGRATION_CLOSE_APPS, MIGRATION_CLOSE_SESSION = range(4)
RELEASE = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")

CSS = (
    "window.setup {background:#fff; color:#19283e; font-size:11pt;}"
    "headerbar {background:#fff; color:#132947; padding:6px 12px; box-shadow:none; border:none;}"
    ".brand {font-size:15pt; font-weight:700; color:#142846;}"
    ".steps {background:linear-gradient(110deg,#0b4aab,#0b69c8 67%,#087cd2); padding:22px 34px;}"
    ".steps label {color:#dfecff; font-weight:500; font-size:10.5pt;}"
    ".steps label.number {border:1px solid alpha(white,.7); border-radius:17px;"
    "min-width:30px; min-height:30px; color:white; font-weight:700;}"
    ".steps label.current {color:white; font-weight:700;}"
    ".steps label.number.current {background:white; color:#0851ad;}"
    ".steps separator {background:alpha(white,.38); min-height:1px; margin:0 6px;}"
    ".content {padding:26px 34px 22px;}"
    ".title {font-size:19pt; font-weight:700; color:#132947;}"
    ".body {color:#42536b; font-size:11pt;}"
    ".panel {border-radius:11px; background:#f0f6ff; border:1px solid #d6e5fc; padding:16px; margin-top:5px;}"
    ".panel .summary {font-weight:700; color:#123d74;}"
    ".panel .message {color:#2e4663; font-size:10.5pt;}"
    ".panel image, .panel spinner {color:#096acb;}"
    ".panel .badge {color:white; font-size:12pt; font-weight:700; border-radius:14px; min-width:26px; min-height:26px;}"
    ".success .badge {background:#0b7959;} .error .badge {background:#b23225;}"
    ".panel.success {background:#effaf6; border-color:#c3e8d9;}"
    ".success image, .success .summary {color:#096745;}"
    ".panel.error {background:#fff3f1; border-color:#f5cfca;}"
    ".error image, .error .summary {color:#a1291b;}"
    ".panel.warning {background:#fff8e6; border-color:#edcf82;}"
    ".warning .badge {background:#92600f;} .warning .summary {color:#78500d;}"
    ".footer {background:#f6f8fc; border-top:1px solid #e1e7f0; padding:16px 27px;}"
    ".footer button, .content button {border-radius:7px; color:#1e3551; background:#fff;"
    "box-shadow:none; border:1px solid #c8d3e2; padding:7px 17px; min-height:23px;}"
    ".footer button:hover, .content button:hover {background:#ecf3ff; border-color:#679ada;}"
    ".footer button.primary, .content button.primary {color:white; background:#0865cc;"
    "border-color:#0865cc; font-weight:600; min-width:106px;}"
    ".footer button.primary:hover, .content button.primary:hover {background:#0456b7;}"
    ".footer button.primary:disabled {background:#b4cadf; border-color:#b4cadf; color:#fff;}"
    ".footer button.details {background:none; color:#095fbb; border-color:transparent; padding:6px 8px;}"
    ".footer button.details:hover, .footer button.details:checked {background:#e5eefd;}"
    "button:focus-visible {outline:2px solid #0052b2; outline-offset:2px;}"
    ".command {background:#f3f6fa; padding:7px 10px; border-radius:8px;}"
    ".command label {font:10.5pt monospace; color:#14375c;}"
    ".log {border:1px solid #cad7e7; border-radius:7px;}"
    ".log textview, .log text {font:9.5pt monospace; background:#f9fbfe; color:#273c55;}"
    "progressbar trough {background:#dae6f5; min-height:5px; border-radius:4px;}"
    "progressbar progress {background:#0871ce; min-height:5px; border-radius:4px;}"
)


def parse(args, nl):
    """Return (nl, self_test), or an exit status for --help and invalid arguments."""
    self_test = False
    args = list(args)
    while args:
        arg = args.pop(0)
        if arg in ("-h", "--help"):
            print(USAGE)
            return 0
        if arg == "--self-test":
            self_test = True
        elif arg == "--lang" and args and args[0] in ("nl", "en"):
            nl = args.pop(0) == "nl"
        else:
            return 2
    return nl, self_test


def python_complete():
    """python3-minimal can lack the HTTP, TLS or archive modules the backend needs."""
    try:
        return sys.version_info >= (3, 11) and all(importlib.util.find_spec(name) for name in
                                                    ("http.client", "ssl", "tarfile", "urllib.request"))
    except (ImportError, ValueError):
        return False


def session_launcher():
    prefix = os.environ.get("WIN11_INSTALL_PREFIX", "")
    base = Path(prefix) if os.path.isabs(prefix) else Path.home() / ".local"
    return str(base / "bin" / "winpoint-hyprland")


class Wizard:
    def __init__(self, gi, nl, here):
        self.Gtk, self.Gdk, self.Gio, self.GLib, self.Pango = gi
        self.nl = nl
        self.backend = str(here / "backend.py")
        self.icon = str(here.parent.parent.parent / "winpoint.png")
        self.session_launcher = session_launcher()
        self.page = PROBING
        self.stage = CHECKING
        self.platform = UNKNOWN
        self.migration = MIGRATION_NONE
        self.migration_programs = None
        self.cancelling = self.structured_notice = self.session_starting = False
        self.reason = self.release = self.notice = self.warning = None
        self.child = None
        self.refreshing = None  # Gio.Cancellable while PackageKit refreshes the package lists
        self.terminal = -1
        self.line = bytearray()
        self.last_input = 0.0
        self.window = None

    def T(self, nl_text, en_text):
        return nl_text if self.nl else en_text

    # Widgets -------------------------------------------------------------------------------
    def add(self, box, item, name=None):
        if name:
            item.add_css_class(name)
        box.append(item)
        return item

    def label(self, box, name=None, wrap=False):
        Gtk = self.Gtk
        w = self.add(box, Gtk.Label(), name)
        w.set_xalign(0)
        if wrap:
            w.set_wrap(True)
            w.set_wrap_mode(self.Pango.WrapMode.WORD_CHAR)
            w.set_max_width_chars(56)
            w.set_hexpand(True)
            w.set_halign(Gtk.Align.FILL)
        return w

    @staticmethod
    def style(widget, name, on):
        if on:
            widget.add_css_class(name)
        else:
            widget.remove_css_class(name)

    def log_line(self, text, mirror=False):
        if mirror:  # backend lines are copied in handle_line already
            try:
                print(text, file=sys.stderr, flush=True)
            except (OSError, ValueError):
                pass
        buffer = self.log_buffer
        buffer.insert(buffer.get_end_iter(), text + "\n")
        excess = buffer.get_char_count() - 65536
        if excess > 0:
            buffer.delete(buffer.get_start_iter(), buffer.get_iter_at_offset(excess))
        self.log_view.scroll_to_iter(buffer.get_end_iter(), 0, True, 0, 1)

    def toggle_details(self, *_):
        is_open = self.details.get_active()
        self.log_box.set_visible(is_open)
        self.details.set_label(self.T("Details verbergen", "Hide details") if is_open
                               else self.T("Details tonen", "Show details"))

    def build(self, app):
        Gtk, Gdk = self.Gtk, self.Gdk
        T = self.T
        window = self.window = Gtk.ApplicationWindow(application=app)
        window.set_default_size(726, 462)
        window.add_css_class("setup")
        window.connect("close-request", lambda *_: self.busy_for_close())
        keys = Gtk.EventControllerKey()
        keys.connect("key-pressed", self.escape)
        window.add_controller(keys)
        provider = Gtk.CssProvider()
        provider.load_from_string(CSS)
        Gtk.StyleContext.add_provider_for_display(window.get_display(), provider,
                                                  Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        bar = Gtk.HeaderBar()
        bar.set_decoration_layout(":close")
        bar.set_title_widget(Gtk.Box())
        window.set_titlebar(bar)
        logo = Gtk.Image.new_from_file(self.icon)
        logo.set_pixel_size(35)
        bar.pack_start(logo)
        brand = Gtk.Label(label="WinPoint")
        brand.add_css_class("brand")
        bar.pack_start(brand)
        self.language = Gtk.DropDown.new_from_strings(["Nederlands", "English"])
        self.language.set_selected(0 if self.nl else 1)
        bar.pack_end(self.language)
        self.language.connect("notify::selected", self.change_language)

        page_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        window.set_child(page_box)
        strip = self.add(page_box, Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12), "steps")
        self.steps, self.numbers = [], []
        for i in range(3):
            if i:
                rule = self.add(strip, Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
                rule.set_valign(Gtk.Align.CENTER)
                rule.set_hexpand(True)
            number = self.label(strip, "number")
            number.set_xalign(.5)
            self.numbers.append(number)
            self.steps.append(self.label(strip))
        content = self.add(page_box, Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12), "content")
        content.set_vexpand(True)
        self.title = self.label(content, "title", True)
        self.body = self.label(content, "body", True)
        self.panel = self.add(content, Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=14), "panel")
        self.spinner = self.add(self.panel, Gtk.Spinner())
        self.spinner.set_size_request(24, 24)
        self.spinner.set_valign(Gtk.Align.START)
        self.symbol = self.label(self.panel, "badge")
        self.symbol.set_xalign(.5)
        self.symbol.set_valign(Gtk.Align.START)
        status = self.add(self.panel, Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6))
        self.summary = self.label(status, "summary", True)
        self.message = self.label(status, "message", True)
        self.message.set_selectable(True)
        self.progress = self.add(content, Gtk.ProgressBar())
        self.command = self.add(content, Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10), "command")
        self.command_text = self.label(self.command, None, True)
        self.command_text.set_selectable(True)
        self.command_text.set_text(shlex.quote(self.session_launcher) + " --session-on")
        self.copy = self.add(self.command, Gtk.Button())
        self.copy.connect("clicked", self.copy_command)

        self.auth = self.add(content, Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10))
        self.password = self.add(self.auth, Gtk.PasswordEntry())
        self.password.set_hexpand(True)
        self.skip_button = self.add(self.auth, Gtk.Button())
        self.send_button = self.add(self.auth, Gtk.Button(), "primary")
        self.password.connect("activate", self.send_secret)
        self.skip_button.connect("clicked", self.send_secret)
        self.send_button.connect("clicked", self.send_secret)

        self.log_box = self.add(content, Gtk.ScrolledWindow(), "log")
        self.log_box.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.log_box.set_min_content_height(112)
        self.log_view = Gtk.TextView(editable=False, wrap_mode=Gtk.WrapMode.WORD_CHAR, left_margin=10,
                                     right_margin=10, top_margin=8, bottom_margin=8)
        self.log_buffer = self.log_view.get_buffer()
        self.log_box.set_child(self.log_view)

        footer = self.add(page_box, Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10), "footer")
        self.details = self.add(footer, Gtk.ToggleButton(), "details")
        self.details.connect("toggled", self.toggle_details)
        space = self.add(footer, Gtk.Box())
        space.set_hexpand(True)
        self.cancel_button = self.add(footer, Gtk.Button())
        self.primary = self.add(footer, Gtk.Button(), "primary")
        self.cancel_button.connect("clicked", self.action)
        self.primary.connect("clicked", self.action)
        # Show the window first. The system check runs in the background.
        self.show_page(PROBING)
        window.present()
        self.run_backend(True)

    # Pages ---------------------------------------------------------------------------------
    def update_stage(self, next_stage):
        T = self.T
        stages = (T("Systeem en nieuwste versie controleren", "Checking the system and latest release"),
                  T("Broncode downloaden", "Downloading source code"),
                  T("Download controleren en uitpakken", "Verifying and unpacking the download"),
                  T("WinPoint op deze computer bouwen", "Building WinPoint on this computer"),
                  T("WinPoint installeren", "Installing WinPoint"),
                  T("Installatie afronden", "Finishing installation"))
        self.stage = next_stage
        if next_stage >= APPLYING:
            self.cancelling = False
        self.cancel_button.set_visible(next_stage < APPLYING)
        self.cancel_button.set_sensitive(not self.cancelling)
        self.summary.set_text(stages[next_stage])
        self.message.set_text(
            T("De eerste keer kan dit lang duren. Bij Details zie je de voortgang. Geef zo nodig toestemming voor ontbrekende bouwpakketten.",
              "The first build can take a while. See Details for progress. Approve the system prompt for missing build tools if needed.")
            if next_stage == BUILDING else
            T("Bevestig zo nodig de systeemvraag om toestemming.", "Approve the system prompt if it appears.")
            if next_stage == APPLYING else
            T("Houd dit venster open tot de installatie klaar is.", "Keep this window open until setup finishes."))
        self.progress.set_fraction((next_stage + 1.0) / (COMPLETED + 1.0))
        self.log_line(stages[next_stage])

    def can_start_session(self):
        return os.access(self.session_launcher, os.X_OK)

    def show_page(self, page):
        T = self.T
        self.page = page
        busy = page in (PROBING, INSTALLING)
        error = page in (FAILED, DENIED)
        hypr = self.platform == HYPRLAND
        advisory = (page == DONE and self.warning is not None) or (page == READY and self.migration != MIGRATION_NONE)
        graphical_start = page == DONE and hypr and self.can_start_session()
        current = 2 if page == DONE else 1 if page in (INSTALLING, FAILED) else 0
        names = (T("Systeemcontrole", "System check"), T("Installatie", "Installation"), T("Voltooien", "Finish"))
        self.window.set_title(T("WinPoint installeren", "WinPoint Setup"))
        self.window.set_deletable(not busy)
        self.language.set_sensitive(not busy)
        for i in range(3):
            self.steps[i].set_text(names[i])
            self.numbers[i].set_text("✓" if i < current or page == DONE else str(i + 1))
            self.style(self.steps[i], "current", current == i)
            self.style(self.numbers[i], "current", current == i)
        self.style(self.panel, "error", error)
        self.style(self.panel, "success", page in (READY, DONE) and not advisory)
        self.style(self.panel, "warning", advisory)
        self.spinner.set_visible(busy)
        self.spinner.set_spinning(busy)
        self.symbol.set_visible(not busy)
        self.symbol.set_text("!" if error or advisory else "✓")
        self.progress.set_visible(page == INSTALLING)
        self.command.set_visible(page == DONE and hypr and not graphical_start)
        self.auth.set_visible(False)
        self.password.set_text("")
        self.primary.set_sensitive(not busy)
        self.cancel_button.set_visible(page not in (DONE, INSTALLING) or graphical_start)
        self.cancel_button.set_sensitive(not busy)
        self.cancel_button.set_label(T("Sluiten", "Close") if error else T("Later", "Later") if graphical_start
                                     else T("Annuleren", "Cancel"))
        closing = self.migration in (MIGRATION_CLOSE_APPS, MIGRATION_CLOSE_SESSION)
        self.primary.set_label(
            T("Opnieuw proberen", "Try again") if error else
            T("WinPoint starten", "Start WinPoint") if graphical_start else
            T("Voltooien", "Finish") if page == DONE else
            T("Bezig…", "Installing…") if page == INSTALLING else
            T("Opnieuw controleren", "Check again") if page == READY and closing else
            T("WinPoint pauzeren en installeren", "Pause WinPoint and install") if page == READY and self.migration == MIGRATION_PAUSE else
            T("Installeren", "Install"))
        self.copy.set_label(T("Kopiëren", "Copy"))
        self.send_button.set_label(T("Bevestigen", "Submit"))
        self.skip_button.set_label(T("Annuleren", "Cancel"))
        self.password.set_show_peek_icon(False)
        self.password.set_property("placeholder-text", T("Wachtwoord", "Password"))
        self.toggle_details()

        if page in (PROBING, READY):
            self.title.set_text(T("Welkom bij WinPoint", "Welcome to WinPoint"))
            self.body.set_text(T("De wizard controleert de nieuwste broncode en bouwt WinPoint op deze computer. De eerste keer kan dit lang duren.",
                                 "Setup verifies the latest source code and builds WinPoint on this computer. The first build can take a while."))
            if page == PROBING:
                self.summary.set_text(T("Je systeem wordt gecontroleerd…", "Checking your system…"))
                self.message.set_text(T("We controleren welke installatie bij dit systeem past.",
                                        "Checking which installation is available for this system."))
            elif self.migration == MIGRATION_CLOSE_APPS:
                self.summary.set_text(T("Sluit eerst de WinPoint-apps", "First close the WinPoint apps"))
                apps = self.migration_programs or "WinPoint"
                self.message.set_text(T(f"Sla je werk op en sluit deze apps: {apps}. Klik daarna op Opnieuw controleren.",
                                        f"Save your work and close these apps: {apps}. Then select Check again."))
            elif self.migration == MIGRATION_CLOSE_SESSION:
                self.summary.set_text(T("WinPoint moet eerst worden afgesloten", "WinPoint must be stopped first"))
                self.message.set_text(T("WinPoint kan in deze sessie niet automatisch worden gepauzeerd. Meld je af en aan in Ubuntu of schakel WinPoint op Omarchy uit. Klik daarna op Opnieuw controleren.",
                                        "WinPoint cannot be paused automatically in this session. Sign out and into Ubuntu or stop WinPoint on Omarchy. Then select Check again."))
            elif self.migration == MIGRATION_PAUSE:
                self.summary.set_text(T("WinPoint is nog actief", "WinPoint is still running"))
                self.message.set_text(T("De taakbalk wordt tijdens de installatie tijdelijk gepauzeerd. Je bureaubladsessie blijft actief. Als de installatie mislukt of wordt geannuleerd, wordt de vorige taakbalk hersteld. Meld je na een geslaagde installatie af en weer aan.",
                                        "Your taskbar will be paused during installation. Your desktop session stays active. If setup is cancelled or fails, the previous taskbar will be restored. Sign out and back in after a successful installation."))
            else:
                self.summary.set_text(T("Klaar voor installatie op Hyprland", "Ready to install on Hyprland") if hypr
                                      else T("Klaar voor installatie op Ubuntu", "Ready to install on Ubuntu"))
                self.message.set_text(
                    T("Je kiest na de installatie zelf wanneer je WinPoint start. Bouwpakketten en extra onderdelen vragen om je wachtwoord.",
                      "You choose when to start WinPoint after setup. Build packages and extra components ask for your password.")
                    if hypr else
                    T("Na Installeren vraagt Ubuntu één keer toestemming voor de bouwpakketten. WinPoint wordt je voorkeur bij het aanmelden en Ubuntu blijft beschikbaar.",
                      "After Install, Ubuntu asks once for permission to add the build packages. WinPoint becomes your preferred login session and Ubuntu stays available."))
        elif page == INSTALLING:
            self.title.set_text(T("WinPoint wordt geïnstalleerd", "Installing WinPoint"))
            self.body.set_text(T("De wizard downloadt en controleert de broncode. Bij Details kun je de bouw en installatie volgen.",
                                 "Setup downloads and verifies the source code. Open Details to follow the build and installation."))
            self.update_stage(CHECKING)
        elif error:
            self.title.set_text(T("Installatie niet mogelijk", "Cannot start installation") if page == DENIED
                                else T("Installatie geannuleerd", "Installation cancelled") if self.cancelling
                                else T("Installatie niet voltooid", "Installation did not finish"))
            self.body.set_text(T("De systeemcontrole is gestopt. Los het onderstaande probleem op en probeer het opnieuw.",
                                 "The system check stopped. Resolve the issue below and try again.") if page == DENIED
                               else T("Bekijk de melding en de details. Je kunt de systeemcontrole opnieuw uitvoeren.",
                                      "Review the message and details below. You can run the system check again."))
            self.summary.set_text(T("Systeemcontrole", "System check") if page == DENIED
                                  else T("Installatie gestopt", "Setup stopped") if self.cancelling
                                  else T("Fout bij de installatie", "Installation error"))
            reason = self.reason or ""
            excerpt = reason[:255] + "…" if len(reason) > 260 else None
            self.message.set_text(excerpt or reason)
            self.details.set_active(page == FAILED or excerpt is not None)
        else:
            self.title.set_text(T("WinPoint is geïnstalleerd", "WinPoint is installed"))
            self.body.set_text(
                T("Start WinPoint nu vanuit de wizard. WinPoint wordt dan ook bij je volgende aanmeldingen automatisch gestart.",
                  "Start WinPoint from setup now. WinPoint will also start automatically at future sign-ins.") if graphical_start else
                T("Je huidige sessie blijft actief. Wil je WinPoint nu en bij de volgende aanmelding starten? Voer dan deze opdracht uit in een Hyprland-terminal.",
                  "Your current session stays active. To start WinPoint now and at future logins, run this command in a Hyprland terminal.") if hypr else
                T("Meld je af en weer aan. Kies zo nodig WinPoint via het tandwiel nadat je je naam hebt geselecteerd.",
                  "Sign out and back in. If needed, select your name and choose WinPoint from the gear menu."))
            self.summary.set_text(self.release or T("Installatie voltooid", "Installation complete"))
            plugin_result = None
            if hypr and self.structured_notice and self.notice and not advisory:
                plugin_result = self.notice + "\n" + T("Meld je na een update eerst af en weer aan.",
                                                       "After an update, sign out and back in first.")
            self.message.set_text(
                self.warning if advisory else plugin_result if plugin_result else
                T("Meld je na een update eerst af en weer aan. Kijk bij Details of er meldingen zijn over de optionele Hyprland-plug-in.",
                  "After an update, sign out and back in first. Check Details for messages about the optional Hyprland plugin.") if hypr else
                T("Via hetzelfde tandwiel kun je altijd weer Ubuntu kiezen.", "Use the same gear menu to choose Ubuntu again."))
            if advisory:
                self.details.set_active(True)
        if not busy:
            self.primary.grab_focus()

    # Backend protocol ----------------------------------------------------------------------
    def report_notice(self, text, problem):
        self.notice = text
        if problem:
            self.warning = text
            self.style(self.panel, "warning", True)
        if not self.cancelling and not self.auth.get_visible():
            self.message.set_text(text)
        self.log_line(text)

    def handle_line(self):
        data = self.line.decode("utf-8", "replace").rstrip()
        self.line.clear()
        if not data:
            return
        # Keep a copy of Details after the window closes. The launcher points stderr at a
        # private file in $XDG_RUNTIME_DIR. Passwords never reach this output: the terminal
        # does not echo them.
        try:
            print(data, file=sys.stderr, flush=True)
        except (OSError, ValueError):
            pass
        probing, installing = self.page == PROBING, self.page == INSTALLING
        if probing and data == "WINPOINT_PROBE_OK ubuntu":
            self.platform = UBUNTU
        elif probing and data == "WINPOINT_PROBE_OK hyprland":
            self.platform = HYPRLAND
        elif probing and data.startswith("WINPOINT_MIGRATION "):
            fields = data[len("WINPOINT_MIGRATION "):].split(" ", 1)
            mode = {"pause": MIGRATION_PAUSE, "blocked": MIGRATION_CLOSE_APPS,
                    "session": MIGRATION_CLOSE_SESSION}.get(fields[0])
            if mode is not None:
                self.migration = mode
                self.migration_programs = fields[1] if len(fields) > 1 else None
        elif probing and data.startswith("WINPOINT_MIGRATION_DETAILS "):
            self.log_line(data[len("WINPOINT_MIGRATION_DETAILS "):])
        elif data.startswith("WINPOINT_ERROR "):
            self.reason = data[len("WINPOINT_ERROR "):]
            self.log_line(self.reason)
        elif installing and data.startswith(("WINPOINT_NOTICE ", "WINPOINT_WARNING ")):
            self.structured_notice = self.stage == APPLYING
            problem = data.startswith("WINPOINT_WARNING ")
            self.report_notice(data.split(" ", 1)[1], problem)
        elif installing and data.startswith("WINPOINT_RELEASE "):
            fields = data[len("WINPOINT_RELEASE "):].split(" ")
            if len(fields) != 2 or not RELEASE.fullmatch(fields[0]) or not fields[1].isdigit() or not int(fields[1]):
                return
            self.release = f"WinPoint {fields[0]}  ·  {self.GLib.format_size(int(fields[1]))}"
            self.body.set_text(self.release)
            self.log_line(self.release)
        elif installing and data.startswith("WINPOINT_STAGE "):
            name = data[len("WINPOINT_STAGE "):]
            if name in STAGE_NAMES and self.stage < STAGE_NAMES.index(name):
                self.update_stage(STAGE_NAMES.index(name))
        else:
            self.log_line(data)

    def protected_prompt(self):
        """Never forward a password while the terminal echoes or after the child has exited."""
        if not (self.child and self.page == INSTALLING and self.stage in (BUILDING, APPLYING) and self.terminal >= 0):
            return False
        try:
            mode = termios.tcgetattr(self.terminal)
        except termios.error:
            return False
        # sudo's raw relay during pacman is not a password prompt.
        return not mode[3] & termios.ECHO and bool(mode[0] & termios.ICRNL)

    def send_secret(self, sender):
        stop = sender is self.skip_button
        value = self.password.get_text().encode()
        if not stop and not 0 < len(value) <= 4094:
            return
        if self.protected_prompt():
            data = b"\x04" if stop else value + b"\n"
            try:
                if os.write(self.terminal, data) == len(data):
                    self.last_input = time.monotonic()
            except OSError:
                pass
        self.password.set_text("")
        self.auth.set_visible(False)
        self.message.set_text(self.notice or self.T("Wacht tot de installatie klaar is.", "Please wait while setup continues."))

    def drain_output(self):
        for _ in range(64):
            try:
                data = os.read(self.terminal, 4096)
            except InterruptedError:
                continue
            except OSError:  # no pending data (EAGAIN) or the terminal closed (EIO)
                return
            if not data:
                return
            for c in data:
                if c in (10, 13):
                    self.handle_line()
                elif (c >= 32 or c == 9) and len(self.line) < 32768:
                    self.line.append(c)

    def failure(self, text):
        if not self.reason:
            self.reason = text
            self.log_line(text)
        self.show_page(DENIED if self.page == PROBING else FAILED)

    def poll_backend(self):
        T = self.T
        self.drain_output()
        status = self.child.poll()
        if status is None:
            prompt = self.protected_prompt() and time.monotonic() - self.last_input > .9
            if self.auth.get_visible() != prompt:
                self.password.set_text("")
                self.auth.set_visible(prompt)
                if prompt:
                    self.message.set_text(T("Het installatieprogramma vraagt om je systeemwachtwoord.",
                                            "The installer is requesting your system password."))
                    self.password.grab_focus()
            return True
        self.child = None
        self.drain_output()
        if self.line:
            self.handle_line()
        os.close(self.terminal)
        self.terminal = -1
        probe = self.page == PROBING
        if status != 0 or self.reason:
            self.cancelling = not probe and status == 130
            why = (T(f"Het installatieprogramma stopte met foutcode {status}.", f"The installer exited with error code {status}.")
                   if status >= 0 else T("Het installatieprogramma is onverwacht gestopt.", "The installer stopped unexpectedly."))
            self.failure(T("Controleer of de systeemversie van Python 3 en de standaardbibliotheek volledig zijn geïnstalleerd.",
                           "Check that the system version of Python 3 and its standard library are fully installed.")
                         if probe and not self.reason else why)
        elif (probe and self.platform == UNKNOWN) or (not probe and self.stage != COMPLETED):
            self.failure(T("Het installatieprogramma heeft de stap niet bevestigd.", "The installer did not confirm completion."))
        else:
            if probe:
                self.log_line("Hyprland" if self.platform == HYPRLAND else "Ubuntu / GNOME")
            self.show_page(READY if probe else DONE)
        return False

    def run_backend(self, probe):
        T = self.T
        if self.child or self.refreshing or (not probe and self.page != READY):
            return
        self.cancelling = self.structured_notice = False
        self.reason = self.release = self.notice = self.warning = None
        self.line.clear()
        self.details.set_active(False)
        self.log_buffer.set_text("")
        if probe:
            self.platform = UNKNOWN
            self.migration = MIGRATION_NONE
            self.migration_programs = None
        self.show_page(PROBING if probe else INSTALLING)
        if not os.access(self.backend, os.R_OK):
            return self.failure(T("Het installatiebestand ontbreekt. Download WinPoint Setup opnieuw.",
                                  "The installer file is missing. Download WinPoint Setup again."))
        if not python_complete() or not os.access(PYTHON, os.X_OK):
            return self.failure(T("Herstel de systeemversie van Python 3 en probeer het opnieuw.",
                                  "Repair your system Python 3 and try again."))
        if not probe and self.platform == UBUNTU:
            self.refresh_lists(lambda: self.spawn(probe))
        else:
            self.spawn(probe)

    def refresh_lists(self, then):
        """Refresh the APT package lists through PackageKit before the build packages are added.

        A fresh Ubuntu keeps the lists of its installation day: the archive then answers 404 for
        superseded updates. PackageKit refreshes without a password for the active local user,
        like Ubuntu's own updater, so Install still asks for permission only once. Best effort:
        setup continues on any error, after a timeout, or without PackageKit."""
        Gio, GLib = self.Gio, self.GLib
        T = self.T
        cancel = self.refreshing = Gio.Cancellable()
        self.message.set_text(T("De pakketlijsten van Ubuntu worden bijgewerkt.", "Updating Ubuntu's package lists."))
        self.log_line(T("Pakketlijsten bijwerken via PackageKit", "Updating package lists through PackageKit"), True)
        state = {"bus": None, "signal": 0, "timer": 0}

        def finish(note=None):
            if self.refreshing is not cancel:
                return
            self.refreshing = None
            if state["signal"]:
                state["bus"].signal_unsubscribe(state["signal"])
            if state["timer"]:
                GLib.source_remove(state["timer"])
            if note:
                self.log_line(note, True)
            if cancel.is_cancelled():
                return self.run_backend(True)
            then()

        def failed(error):
            finish(T("Pakketlijsten niet bijgewerkt: ", "Package lists not updated: ") + error)

        def timeout():
            state["timer"] = 0
            cancel.cancel()
            finish(T("Pakketlijsten bijwerken duurde te lang. De installatie gaat verder.",
                     "Updating the package lists took too long. Setup continues."))
            return False

        def call(path, interface, method, args, reply, done):
            def answered(bus, result):
                try:
                    value = bus.call_finish(result)
                except GLib.Error as error:
                    return failed(error.message) if not cancel.is_cancelled() else finish()
                done(value)
            state["bus"].call("org.freedesktop.PackageKit", path, interface, method, args,
                              GLib.VariantType(reply) if reply else None, Gio.DBusCallFlags.NONE, 60000,
                              cancel, answered)

        def created(value):
            path = value.unpack()[0]
            transaction = "org.freedesktop.PackageKit.Transaction"
            state["signal"] = state["bus"].signal_subscribe(
                "org.freedesktop.PackageKit", transaction, "Finished", path, None, Gio.DBusSignalFlags.NONE,
                lambda *args: finish(T("Pakketlijsten bijgewerkt", "Package lists updated")
                                     if args[5].unpack()[0] == 1 else
                                     T("Pakketlijsten deels bijgewerkt", "Package lists partly updated")))
            # Never show a password prompt for this: without permission, setup just continues.
            call(path, transaction, "SetHints", GLib.Variant("(as)", (["interactive=false"],)), None,
                 lambda _: call(path, transaction, "RefreshCache", GLib.Variant("(b)", (False,)), None, lambda _: None))

        def connected(_source, result):
            try:
                state["bus"] = Gio.bus_get_finish(result)
            except GLib.Error as error:
                return failed(error.message)
            call("/org/freedesktop/PackageKit", "org.freedesktop.PackageKit", "CreateTransaction", None, "(o)", created)

        state["timer"] = GLib.timeout_add_seconds(240, timeout)
        Gio.bus_get(Gio.BusType.SYSTEM, cancel, connected)

    def spawn(self, probe):
        T = self.T
        args = [PYTHON, "-I", "-B", "-c", TRAMPOLINE, "-I", "-B", self.backend, "probe" if probe else "install",
                "--lang", "nl" if self.nl else "en"]
        if not probe and self.migration == MIGRATION_PAUSE:
            args.append("--pause-winpoint")
        try:
            master, slave = os.openpty()
        except OSError:
            return self.failure(T("Er is geen privéterminal beschikbaar voor de installatie.",
                                  "A private terminal is unavailable for setup."))
        try:
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 95, 0, 0))
            self.child = subprocess.Popen(args, stdin=slave, stdout=slave, stderr=slave,
                                          start_new_session=True, close_fds=True)
        except OSError:
            os.close(master)
            self.child = None
            return self.failure(T("Er is geen privéterminal beschikbaar voor de installatie.",
                                  "A private terminal is unavailable for setup."))
        finally:
            os.close(slave)
        os.set_blocking(master, False)
        self.terminal = master
        self.GLib.timeout_add(65, self.poll_backend)

    # Hyprland session start ----------------------------------------------------------------
    def session_failed(self, error):
        T = self.T
        self.session_starting = False
        self.window.set_deletable(True)
        for widget in (self.language, self.primary, self.cancel_button):
            widget.set_sensitive(True)
        self.primary.set_label(T("Opnieuw starten", "Try again"))
        self.cancel_button.set_label(T("Sluiten", "Close"))
        self.style(self.panel, "success", False)
        self.style(self.panel, "warning", False)
        self.style(self.panel, "error", True)
        self.symbol.set_text("!")
        self.summary.set_text(T("WinPoint kon niet worden gestart", "WinPoint could not start"))
        self.message.set_text(
            T("Automatisch starten kon niet worden ingesteld. Installeer WinPoint opnieuw op Omarchy en probeer het nog eens.",
              "Automatic startup could not be configured. Install WinPoint again on Omarchy and try once more.")
            if error and "session switch" in error else
            T("Je installatie is voltooid. Klik op Opnieuw starten. Als het probleem blijft bestaan, bekijk dan Details.",
              "Setup is complete. Select Try again. If the problem persists, review Details."))
        self.log_line(error or T("De launcher gaf een fout terug.", "The launcher returned an error."))
        self.details.set_active(True)
        self.command.set_visible(True)

    def session_finished(self, process, result):
        try:
            _, output, diagnostic = process.communicate_utf8_finish(result)
        except self.GLib.Error as error:
            return self.session_failed(error.message)
        if not process.get_successful():
            return self.session_failed(diagnostic or output)
        self.session_starting = False
        self.window.set_deletable(True)
        self.window.close()

    def start_session(self):
        Gio = self.Gio
        try:
            process = Gio.Subprocess.new([self.session_launcher, "--session-on"],
                                         Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_PIPE)
        except self.GLib.Error as error:
            return self.session_failed(error.message)
        self.session_starting = True
        self.window.set_deletable(False)
        for widget in (self.language, self.primary, self.cancel_button):
            widget.set_sensitive(False)
        self.primary.set_label(self.T("WinPoint wordt gestart…", "Starting WinPoint…"))
        process.communicate_utf8_async(None, None, self.session_finished)

    # Actions -------------------------------------------------------------------------------
    def action(self, button):
        T = self.T
        if (button is self.cancel_button and self.child and self.page == INSTALLING
                and self.stage < APPLYING and not self.cancelling):
            # Only the Python supervisor receives this signal. During compilation it requests
            # a cooperative stop. The installer cannot be interrupted here.
            try:
                self.child.send_signal(signal.SIGINT)
            except OSError:
                return
            self.cancelling = True
            self.cancel_button.set_sensitive(False)
            self.summary.set_text(T("Annulering aangevraagd…", "Cancellation requested…"))
            if self.stage == BUILDING and not self.auth.get_visible():
                self.message.set_text(T("Een actieve pakketinstallatie wordt eerst afgemaakt.",
                                        "Any package installation in progress will finish first."))
            return
        if self.refreshing:
            if button is self.cancel_button:
                self.refreshing.cancel()
            return
        if self.child or self.session_starting:
            return
        if self.page == DONE and button is self.primary and self.platform == HYPRLAND and self.can_start_session():
            self.start_session()
        elif button is self.cancel_button or self.page == DONE:
            self.window.close()
        else:
            self.run_backend(self.page != READY or self.migration in (MIGRATION_CLOSE_APPS, MIGRATION_CLOSE_SESSION))

    def busy_for_close(self):
        return bool(self.child or self.refreshing) or self.session_starting

    def escape(self, _keys, key, _code, _modifiers):
        if key != self.Gdk.KEY_Escape:
            return False
        if not self.busy_for_close():
            self.window.close()
        return True

    def change_language(self, dropdown, _spec):
        if self.busy_for_close():
            return
        self.nl = dropdown.get_selected() == 0
        if self.page == DONE:
            self.show_page(DONE)
        else:
            self.run_backend(True)

    def copy_command(self, button):
        button.get_clipboard().set(self.command_text.get_text())
        self.copy.set_label(self.T("Gekopieerd", "Copied"))


def main(argv):
    here = Path(__file__).resolve().parent
    languages = [os.environ.get(k, "") for k in ("LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG")]
    nl = next((value for value in languages if value), "").lower().startswith("nl")
    parsed = parse(argv, nl)
    if isinstance(parsed, int):
        return parsed
    nl, self_test = parsed
    try:
        import gi
        gi.require_version("Gtk", "4.0")
        gi.require_version("Gdk", "4.0")
        from gi.repository import Gdk, Gio, GLib, Gtk, Pango
    except (ImportError, ValueError):
        print("WinPoint Setup: PyGObject with GTK 4 is unavailable", file=sys.stderr)
        return NO_GTK
    if self_test:
        if not (os.access(here / "backend.py", os.R_OK) and os.access(here.parent.parent.parent / "winpoint.png", os.R_OK)
                and python_complete()):
            return 1
        print("WinPoint Setup OK")
        return 0
    if not Gtk.init_check():
        return NO_GTK
    # One wizard per user: a second start brings the open window to the front.
    app = Gtk.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.DEFAULT_FLAGS)
    wizard = Wizard((Gtk, Gdk, Gio, GLib, Pango), nl, here)

    def activate(application):
        if wizard.window is None:
            wizard.build(application)
        else:
            wizard.window.present()

    app.connect("activate", activate)
    status = app.run([sys.argv[0]])
    if wizard.child:  # never leave a supervisor without its window
        wizard.child.send_signal(signal.SIGINT)
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
