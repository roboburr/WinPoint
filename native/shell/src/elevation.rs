//! User Account Control for a Hyprland session: the polkit authentication agent that asks for the password.
//!
//! Under GNOME, GNOME Shell is the session's authentication agent. Under Hyprland the agent belongs to the desktop
//! that WinPoint stands in for (Omarchy's quickshell has it, and the WinPoint session stops quickshell), so pkexec
//! and every other request for an administrator's password failed with "No authentication agent found": the
//! update that installs a build package among them. winp-shell registers itself as the agent of its login session
//! (org.freedesktop.PolicyKit1.Authority.RegisterAuthenticationAgent) and asks as Windows' User Account Control
//! does: the screen dims, a dialog asks whether the app may make changes to the device, the password and Yes
//! continue, No cancels.
//!
//! The conversation itself (PAM, polkit's helper and its socket) is libpolkit-agent-1's PolkitAgentSession, loaded
//! at run time as wayland.rs loads gtk4-layer-shell: the build needs no polkit headers, and the password goes from
//! this dialog straight to polkit. Only polkitd's own bus name may ask. One request shows at a time; the others
//! wait in order. WIN11_SHELL_ELEVATION=0 leaves the session without this agent.
use crate::core::Shell;
use gtk::glib::translate::from_glib_full;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

pub const ELEVATION_ID: &str = "io.github.win11shell.Elevation";
const PATH: &str = "/io/github/win11shell/AuthenticationAgent";
const AGENT_IFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const BEGIN_TYPE: &str = "(sssa{ss}sa(sa{sv}))";
/// After a failed registration (Omarchy's own agent can still be quitting): seconds before each next try.
const RETRIES: [u64; 6] = [1, 2, 5, 10, 30, 60];
const AGENT_XML: &str = r#"<node>
  <interface name="org.freedesktop.PolicyKit1.AuthenticationAgent">
    <method name="BeginAuthentication">
      <arg type="s" name="action_id" direction="in"/>
      <arg type="s" name="message" direction="in"/>
      <arg type="s" name="icon_name" direction="in"/>
      <arg type="a{ss}" name="details" direction="in"/>
      <arg type="s" name="cookie" direction="in"/>
      <arg type="a(sa{sv})" name="identities" direction="in"/>
    </method>
    <method name="CancelAuthentication">
      <arg type="s" name="cookie" direction="in"/>
    </method>
  </interface>
</node>"#;

/* ------------------------------------------------------------ libpolkit-agent-1, loaded at run time */

type GObjectPtr = *mut glib::gobject_ffi::GObject;

struct Polkit {
    unix_user_new: unsafe extern "C" fn(libc::c_int) -> GObjectPtr,
    session_new: unsafe extern "C" fn(GObjectPtr, *const libc::c_char) -> GObjectPtr,
    initiate: unsafe extern "C" fn(GObjectPtr),
    response: unsafe extern "C" fn(GObjectPtr, *const libc::c_char),
    cancel: unsafe extern "C" fn(GObjectPtr),
}

unsafe fn open(name: &[u8]) -> Option<*mut libc::c_void> {
    // SAFETY (caller): `name` ends in NUL; the library stays loaded for the life of the process
    let handle = unsafe { libc::dlopen(name.as_ptr().cast(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    (!handle.is_null()).then_some(handle)
}

fn polkit() -> Option<&'static Polkit> {
    static FNS: OnceLock<Option<Polkit>> = OnceLock::new();
    FNS.get_or_init(|| {
        use crate::wayland::sym;
        // SAFETY: polkit's own client libraries and their documented functions, with these C signatures
        unsafe {
            let identities = open(b"libpolkit-gobject-1.so.0\0")?;
            let agent = open(b"libpolkit-agent-1.so.0\0")?;
            Some(Polkit {
                unix_user_new: sym(identities, b"polkit_unix_user_new\0")?,
                session_new: sym(agent, b"polkit_agent_session_new\0")?,
                initiate: sym(agent, b"polkit_agent_session_initiate\0")?,
                response: sym(agent, b"polkit_agent_session_response\0")?,
                cancel: sym(agent, b"polkit_agent_session_cancel\0")?,
            })
        }
    })
    .as_ref()
}

/// A PolkitAgentSession for `uid` and polkitd's `cookie`: one try at the password.
fn new_session(fns: &Polkit, uid: u32, cookie: &str) -> Option<glib::Object> {
    let cookie = CString::new(cookie).ok()?;
    let uid = libc::c_int::try_from(uid).ok()?;
    // SAFETY: both functions return a new reference or NULL; the session takes its own reference to the identity
    unsafe {
        let identity = (fns.unix_user_new)(uid);
        if identity.is_null() {
            return None;
        }
        let identity: glib::Object = from_glib_full(identity);
        let session = (fns.session_new)(identity.as_ptr(), cookie.as_ptr());
        (!session.is_null()).then(|| from_glib_full(session))
    }
}

/// Hand PAM's question its answer, then wipe our copy (GTK's entry buffer is cleared by the caller).
fn respond(fns: &Polkit, session: &glib::Object, answer: &str) {
    let Ok(text) = CString::new(answer) else { return };
    // SAFETY: a live PolkitAgentSession and a NUL-terminated string that outlives the call
    unsafe { (fns.response)(session.as_ptr(), text.as_ptr()) };
    let mut bytes = text.into_bytes_with_nul();
    for byte in bytes.iter_mut() {
        // SAFETY: a valid, aligned element of the vector; volatile so the wipe is not optimised away
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

/* ------------------------------------------------------------ what polkitd asks */

/// BeginAuthentication's arguments.
#[derive(Debug)]
struct Request {
    action: String,
    message: String,
    icon: String,
    details: Vec<(String, String)>,
    cookie: String,
    uids: Vec<u32>,
}

fn parse(params: &glib::Variant) -> Option<Request> {
    if params.type_().as_str() != BEGIN_TYPE {
        return None;
    }
    let text = |i: usize| params.child_value(i).str().map(str::to_owned);
    let details = params
        .child_value(3)
        .iter()
        .filter_map(|pair| Some((pair.child_value(0).str()?.to_owned(), pair.child_value(1).str()?.to_owned())))
        .collect();
    Some(Request {
        action: text(0)?,
        message: text(1)?,
        icon: text(2)?,
        details,
        cookie: text(4)?,
        uids: uids(&params.child_value(5)),
    })
}

/// The users polkit accepts (polkitd already expands groups into their members).
fn uids(identities: &glib::Variant) -> Vec<u32> {
    identities
        .iter()
        .filter(|identity| identity.child_value(0).str() == Some("unix-user"))
        .filter_map(|identity| {
            let value = glib::VariantDict::new(Some(&identity.child_value(1))).lookup_value("uid", None)?;
            value.get::<u32>().or_else(|| value.get::<i32>().and_then(|uid| u32::try_from(uid).ok()))
        })
        .collect()
}

/// Whose password: the user's own when polkit accepts it (an administrator, as in Windows' consent prompt),
/// otherwise the first administrator polkit names.
fn choose(uids: &[u32], me: u32) -> Option<u32> {
    if uids.contains(&me) { Some(me) } else { uids.first().copied() }
}

fn detail<'a>(details: &'a [(String, String)], key: &str) -> Option<&'a str> {
    details.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

/// The app that asks, by its file name (pkexec names its program); None when polkit names no program.
fn program_name(details: &[(String, String)]) -> Option<String> {
    let program = detail(details, "program")?;
    std::path::Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned())
}

/// The locale polkitd translates its messages into: the session's own when it speaks the shell's language.
fn locale(lang: &str, env: Option<&str>) -> String {
    match env.filter(|value| value.split(['_', '.', '@']).next() == Some(lang)) {
        Some(value) => value.to_owned(),
        None if lang == "nl" => "nl_NL.UTF-8".to_owned(),
        None => "en_US.UTF-8".to_owned(),
    }
}

/// RegisterAuthenticationAgent's subject: the login session.
fn subject(session: &str) -> glib::Variant {
    let details = glib::VariantDict::new(None);
    details.insert_value("session-id", &session.to_variant());
    glib::Variant::tuple_from_iter(["unix-session".to_variant(), details.end()])
}

/// The name Windows shows on the account: the full name from the user database when there is one.
fn display_name(gecos: &str, login: &str) -> String {
    let full = gecos.split(',').next().unwrap_or("").trim();
    if full.is_empty() { login.to_owned() } else { full.to_owned() }
}

fn user_name(uid: u32) -> String {
    // SAFETY: getpwuid_r with a zeroed record and a buffer of our own; the strings are read before both go
    unsafe {
        let mut record: libc::passwd = std::mem::zeroed();
        let mut buffer = vec![0 as libc::c_char; 16384];
        let mut found = std::ptr::null_mut();
        if libc::getpwuid_r(uid, &mut record, buffer.as_mut_ptr(), buffer.len(), &mut found) != 0 || found.is_null() {
            return uid.to_string();
        }
        let read = |p: *const libc::c_char| if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
        display_name(&read(record.pw_gecos), &read(record.pw_name))
    }
}

/* ------------------------------------------------------------ the agent */

thread_local! {
    static AGENT: RefCell<Option<Rc<Agent>>> = const { RefCell::new(None) };
}

struct Agent {
    shell: Rc<Shell>,
    /// polkitd's unique bus name: the only caller allowed.
    authority: RefCell<Option<String>>,
    queue: RefCell<VecDeque<(Request, gio::DBusMethodInvocation)>>,
    current: RefCell<Option<Rc<Prompt>>>,
    /// Bumped by every registration round, so an older round stops retrying.
    round: Cell<u64>,
}

fn agent() -> Option<Rc<Agent>> {
    AGENT.with(|agent| agent.borrow().clone())
}

pub fn install(shell: &Rc<Shell>) {
    if !crate::wayland::is_hyprland() || std::env::var("WIN11_SHELL_ELEVATION").as_deref() == Ok("0") {
        return;
    }
    if polkit().is_none() {
        eprintln!("winp-shell: elevation: libpolkit-agent-1 is missing, so nothing can ask for a password");
        return;
    }
    let state = Rc::new(Agent {
        shell: shell.clone(),
        authority: RefCell::new(None),
        queue: RefCell::new(VecDeque::new()),
        current: RefCell::new(None),
        round: Cell::new(0),
    });
    AGENT.with(|slot| *slot.borrow_mut() = Some(state));
    glib::spawn_future_local(async {
        let bus = match gio::bus_get_future(gio::BusType::System).await {
            Ok(bus) => bus,
            Err(error) => {
                eprintln!("winp-shell: elevation: system bus: {error}");
                return;
            }
        };
        let info = gio::DBusNodeInfo::for_xml(AGENT_XML).ok().and_then(|node| node.lookup_interface(AGENT_IFACE));
        let Some(info) = info else { return };
        let registered = bus
            .register_object(PATH, &info)
            .method_call(|_, sender, _, _, method, params, invocation| on_call(sender, method, &params, invocation))
            .build();
        if let Err(error) = registered {
            eprintln!("winp-shell: elevation: {error}");
            return;
        }
        // polkitd (again, after a restart of its own): register with it.
        // The watch lasts as long as the shell: its ID is never unwatched.
        let _watch = gio::bus_watch_name_on_connection(
            &bus,
            AUTHORITY,
            gio::BusNameWatcherFlags::NONE,
            |bus, _, owner| {
                let Some(agent) = agent() else { return };
                *agent.authority.borrow_mut() = Some(owner.to_owned());
                agent.round.set(agent.round.get() + 1);
                glib::spawn_future_local(register(bus, agent.round.get()));
            },
            |_, _| {
                if let Some(agent) = agent() {
                    agent.authority.borrow_mut().take();
                }
            },
        );
    });
}

/// The sessions to register for: the one this process started in, then logind's graphical session of the user
/// (polkitd's own choice for a process outside every session, as a systemd user service is).
async fn sessions(bus: &gio::DBusConnection) -> Vec<String> {
    let mut found: Vec<String> = std::env::var("XDG_SESSION_ID").ok().filter(|id| !id.is_empty()).into_iter().collect();
    let display = bus
        .call_future(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/user/self",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.freedesktop.login1.User", "Display").to_variant()),
            glib::VariantTy::new("(v)").ok(),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .ok()
        .and_then(|reply| reply.child_value(0).as_variant())
        .and_then(|session| session.child_value(0).str().map(str::to_owned))
        .filter(|id| !id.is_empty());
    found.extend(display.filter(|id| !found.contains(id)));
    found
}

async fn register(bus: gio::DBusConnection, round: u64) {
    let Some(agent) = agent() else { return };
    let candidates = sessions(&bus).await;
    if candidates.is_empty() {
        eprintln!("winp-shell: elevation: no login session to ask passwords for");
        return;
    }
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()));
    let locale = locale(agent.shell.lang(), env.as_deref());
    for delay in std::iter::once(0).chain(RETRIES) {
        if delay > 0 {
            glib::timeout_future(Duration::from_secs(delay)).await;
        }
        if agent.round.get() != round {
            return;
        }
        let mut last = String::new();
        for session in &candidates {
            let params = glib::Variant::tuple_from_iter([subject(session), locale.to_variant(), PATH.to_variant()]);
            match bus
                .call_future(
                    Some(AUTHORITY),
                    "/org/freedesktop/PolicyKit1/Authority",
                    "org.freedesktop.PolicyKit1.Authority",
                    "RegisterAuthenticationAgent",
                    Some(&params),
                    None,
                    gio::DBusCallFlags::NONE,
                    -1,
                )
                .await
            {
                Ok(_) => return,
                Err(error) => last = format!("session {session}: {error}"),
            }
        }
        eprintln!("winp-shell: elevation: {last}");
    }
}

fn on_call(sender: Option<&str>, method: &str, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    let Some(agent) = agent() else {
        invocation.return_dbus_error(CANCELLED, "The password prompt has stopped");
        return;
    };
    if sender.is_none() || sender != agent.authority.borrow().as_deref() {
        invocation.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Only polkit asks for passwords here");
        return;
    }
    match method {
        "BeginAuthentication" => match parse(params) {
            Some(request) => {
                agent.queue.borrow_mut().push_back((request, invocation));
                agent.next();
            }
            None => invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", "Unexpected arguments"),
        },
        "CancelAuthentication" => {
            if let Some(cookie) = params.child_value(0).str().filter(|_| params.type_().as_str() == "(s)") {
                agent.cancel(cookie);
            }
            invocation.return_value(None);
        }
        _ => invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method),
    }
}

impl Agent {
    /// Show the next waiting request, if nothing shows.
    fn next(self: &Rc<Self>) {
        if self.current.borrow().is_some() {
            return;
        }
        let Some((request, invocation)) = self.queue.borrow_mut().pop_front() else { return };
        // SAFETY: getuid cannot fail
        let me = unsafe { libc::getuid() };
        let Some(uid) = choose(&request.uids, me) else {
            invocation.return_dbus_error(CANCELLED, "No user to authenticate as");
            self.next();
            return;
        };
        let prompt = Prompt::new(&self.shell, request, invocation, uid, me);
        *self.current.borrow_mut() = Some(prompt.clone());
        prompt.start();
    }

    /// polkitd withdrew a request (the app that asked has quit, for one).
    fn cancel(self: &Rc<Self>, cookie: &str) {
        let current = self.current.borrow().clone();
        if let Some(prompt) = current.filter(|prompt| prompt.cookie == cookie) {
            prompt.finish(false);
            return;
        }
        let mut queue = self.queue.borrow_mut();
        if let Some(i) = queue.iter().position(|(request, _)| request.cookie == cookie)
            && let Some((_, invocation)) = queue.remove(i)
        {
            invocation.return_dbus_error(CANCELLED, "Cancelled");
        }
    }
}

/* ------------------------------------------------------------ the dialog */

struct Prompt {
    shell: Rc<Shell>,
    cookie: String,
    invocation: RefCell<Option<gio::DBusMethodInvocation>>,
    uid: Cell<u32>,
    session: RefCell<Option<glib::Object>>,
    /// PAM's question that waits for its answer.
    asked: Cell<bool>,
    /// The questions of this session so far: the first is the password, later ones speak for themselves.
    asks: Cell<u32>,
    /// Yes came before PAM's question: answer it as soon as it comes.
    answer: Cell<bool>,
    /// PAM's own words for a failure (a locked account, for one).
    pam_error: RefCell<Option<String>>,
    done: Cell<bool>,
    window: gtk::Window,
    prompt: gtk::Label,
    entry: gtk::PasswordEntry,
    info: gtk::Label,
    error: gtk::Label,
    yes: gtk::Button,
}

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(50);
    label
}

impl Prompt {
    fn new(shell: &Rc<Shell>, request: Request, invocation: gio::DBusMethodInvocation, uid: u32, me: u32) -> Rc<Prompt> {
        let t = |nl: &str, en: &str| shell.t(nl, en);
        let window = gtk::Window::builder()
            .title(t("Gebruikersaccountbeheer", "User Account Control"))
            .decorated(false)
            .resizable(false)
            .build();
        window.add_css_class("w11-uac");
        crate::theme::style_window(&window);
        // The whole screen, as the desktop's layer: GTK sizes a layer by its default size, not by the anchors.
        let monitor = gdk::Display::default()
            .and_then(|display| display.monitors().item(0))
            .and_then(|monitor| monitor.downcast::<gdk::Monitor>().ok());
        let layered =
            crate::wayland::init_layer(&window, crate::wayland::LayerRole::Secure, monitor.as_ref(), "winpoint-uac");
        match monitor.map(|monitor| monitor.geometry()).filter(|_| layered) {
            Some(area) => {
                window.set_default_size(area.width(), area.height());
                crate::wayland::keep_size(&window, move || (area.width(), area.height()));
            }
            None => crate::wayland::set_app_id(&window, ELEVATION_ID),
        }

        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("uac-card");
        card.set_size_request(456, -1);
        let head = gtk::Box::new(gtk::Orientation::Vertical, 12);
        head.add_css_class("uac-head");
        head.append(&label(&t("Gebruikersaccountbeheer", "User Account Control"), "uac-caption"));
        head.append(&label(
            &t(
                "Wil je toestaan dat deze app wijzigingen aanbrengt op je apparaat?",
                "Do you want to allow this app to make changes to your device?",
            ),
            "uac-question",
        ));
        card.append(&head);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        body.add_css_class("uac-body");
        let app = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let icon = gtk::Image::from_icon_name(if request.icon.is_empty() { "dialog-password" } else { &request.icon });
        icon.set_pixel_size(32);
        icon.set_valign(gtk::Align::Start);
        app.append(&icon);
        let names = gtk::Box::new(gtk::Orientation::Vertical, 2);
        match program_name(&request.details) {
            Some(program) => {
                names.append(&label(&program, "uac-app"));
                names.append(&label(&request.message, "uac-meta"));
            }
            None => names.append(&label(&request.message, "uac-app")),
        }
        app.append(&names);
        body.append(&app);

        let details = gtk::Box::new(gtk::Orientation::Vertical, 4);
        details.add_css_class("uac-details");
        let location = detail(&request.details, "command_line").or(detail(&request.details, "program"));
        if let Some(location) = location {
            details.append(&label(&format!("{}: {location}", t("Programmalocatie", "Program location")), "uac-meta"));
        }
        details.append(&label(&format!("{}: {}", t("Actie", "Action"), request.action), "uac-meta"));
        let revealer = gtk::Revealer::new();
        revealer.set_child(Some(&details));
        let (more, fewer) = (t("Meer details weergeven", "Show more details"), t("Minder details weergeven", "Show fewer details"));
        let toggle = gtk::Button::with_label(&more);
        toggle.add_css_class("uac-link");
        toggle.set_halign(gtk::Align::Start);
        let shown = revealer.clone();
        toggle.connect_clicked(move |button| {
            let open = !shown.reveals_child();
            shown.set_reveal_child(open);
            button.set_label(if open { &fewer } else { &more });
        });
        body.append(&toggle);
        body.append(&revealer);

        let prompt = label("", "uac-prompt");
        body.append(&prompt);
        let others: Vec<u32> = request.uids.iter().copied().filter(|&u| u != me).collect();
        let picker = (!request.uids.contains(&me) && others.len() > 1).then(|| {
            let names: Vec<String> = others.iter().map(|&u| user_name(u)).collect();
            let picker = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
            picker.add_css_class("uac-user");
            body.append(&picker);
            picker
        });
        let entry = gtk::PasswordEntry::builder().show_peek_icon(true).placeholder_text(t("Wachtwoord", "Password")).build();
        entry.add_css_class("w11-entry");
        body.append(&entry);
        let info = label("", "uac-info");
        info.set_visible(false);
        body.append(&info);
        let error = label("", "uac-error");
        error.set_visible(false);
        body.append(&error);
        card.append(&body);

        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.add_css_class("uac-footer");
        footer.set_homogeneous(true);
        let yes = gtk::Button::with_label(&t("Ja", "Yes"));
        yes.add_css_class("dt-btn");
        yes.add_css_class("dt-btn--accent");
        let no = gtk::Button::with_label(&t("Nee", "No"));
        no.add_css_class("dt-btn");
        footer.append(&yes);
        footer.append(&no);
        card.append(&footer);
        window.set_default_widget(Some(&yes));

        if layered {
            let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
            backdrop.add_css_class("uac-backdrop");
            card.set_halign(gtk::Align::Center);
            card.set_valign(gtk::Align::Center);
            card.set_vexpand(true);
            backdrop.append(&card);
            window.set_child(Some(&backdrop));
        } else {
            window.set_child(Some(&card));
        }

        let prompt = Rc::new(Prompt {
            shell: shell.clone(),
            cookie: request.cookie,
            invocation: RefCell::new(Some(invocation)),
            uid: Cell::new(uid),
            session: RefCell::new(None),
            asked: Cell::new(false),
            asks: Cell::new(0),
            answer: Cell::new(false),
            pam_error: RefCell::new(None),
            done: Cell::new(false),
            window,
            prompt,
            entry,
            info,
            error,
            yes,
        });
        prompt.name_user();

        let weak = Rc::downgrade(&prompt);
        prompt.yes.connect_clicked(move |_| {
            if let Some(prompt) = weak.upgrade() {
                prompt.accept();
            }
        });
        let weak = Rc::downgrade(&prompt);
        prompt.entry.connect_activate(move |_| {
            if let Some(prompt) = weak.upgrade() {
                prompt.accept();
            }
        });
        let weak = Rc::downgrade(&prompt);
        no.connect_clicked(move |_| {
            if let Some(prompt) = weak.upgrade() {
                prompt.finish(false);
            }
        });
        let weak = Rc::downgrade(&prompt);
        prompt.window.connect_close_request(move |_| {
            if let Some(prompt) = weak.upgrade() {
                prompt.finish(false);
            }
            glib::Propagation::Stop
        });
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&prompt);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(prompt) = weak.upgrade() {
                prompt.finish(false);
            }
            glib::Propagation::Stop
        });
        prompt.window.add_controller(keys);
        if let Some(picker) = picker {
            let weak = Rc::downgrade(&prompt);
            picker.connect_selected_notify(move |picker| {
                let Some(prompt) = weak.upgrade() else { return };
                let Some(&uid) = others.get(picker.selected() as usize) else { return };
                prompt.uid.set(uid);
                prompt.name_user();
                prompt.restart();
            });
        }
        prompt.window.present();
        prompt.entry.grab_focus();
        prompt
    }

    fn name_user(&self) {
        let name = user_name(self.uid.get());
        self.prompt.set_text(&self.shell.t(
            &format!("Voer het wachtwoord van {name} in om door te gaan."),
            &format!("To continue, enter the password for {name}."),
        ));
    }

    fn set_busy(&self, busy: bool) {
        self.entry.set_sensitive(!busy);
        self.yes.set_sensitive(!busy);
    }

    /// A new PolkitAgentSession for the chosen user; its signals come back on this thread.
    fn start(self: &Rc<Self>) {
        let Some(fns) = polkit() else { return };
        self.asks.set(0);
        self.asked.set(false);
        let Some(session) = new_session(fns, self.uid.get(), &self.cookie) else {
            self.failed(None);
            return;
        };
        let weak = Rc::downgrade(self);
        session.connect_local("request", false, move |values| {
            let (Some(prompt), Ok(text), Ok(echo)) = (weak.upgrade(), values[1].get::<String>(), values[2].get::<bool>()) else {
                return None;
            };
            prompt.on_request(&text, echo);
            None
        });
        let weak = Rc::downgrade(self);
        session.connect_local("show-error", false, move |values| {
            if let (Some(prompt), Ok(text)) = (weak.upgrade(), values[1].get::<String>()) {
                let text = text.trim().to_owned();
                prompt.error.set_text(&text);
                prompt.error.set_visible(!text.is_empty());
                *prompt.pam_error.borrow_mut() = Some(text);
            }
            None
        });
        let weak = Rc::downgrade(self);
        session.connect_local("show-info", false, move |values| {
            if let (Some(prompt), Ok(text)) = (weak.upgrade(), values[1].get::<String>()) {
                prompt.info.set_text(text.trim());
                prompt.info.set_visible(!text.trim().is_empty());
            }
            None
        });
        let weak = Rc::downgrade(self);
        session.connect_local("completed", false, move |values| {
            if let Some(prompt) = weak.upgrade() {
                prompt.on_completed(values[1].get::<bool>().unwrap_or(false));
            }
            None
        });
        *self.session.borrow_mut() = Some(session.clone());
        // SAFETY: a live PolkitAgentSession (our reference); no RefCell borrow is held, so its signals may run now
        unsafe { (fns.initiate)(session.as_ptr()) };
    }

    /// Another user was picked: drop this try and start one for that user.
    fn restart(self: &Rc<Self>) {
        let old = self.session.borrow_mut().take();
        if let (Some(fns), Some(old)) = (polkit(), old) {
            // SAFETY: a live PolkitAgentSession; its "completed" finds no session of ours and does nothing
            unsafe { (fns.cancel)(old.as_ptr()) };
        }
        self.error.set_visible(false);
        self.answer.set(false);
        self.set_busy(false);
        self.start();
    }

    /// Yes (or Enter in the password box).
    fn accept(self: &Rc<Self>) {
        if self.done.get() || !self.yes.is_sensitive() {
            return;
        }
        self.set_busy(true);
        self.error.set_visible(false);
        self.pam_error.borrow_mut().take();
        if self.session.borrow().is_none() {
            self.answer.set(true);
            self.start();
        } else if self.asked.replace(false) {
            self.send();
        } else {
            self.answer.set(true);
        }
    }

    fn send(&self) {
        let session = self.session.borrow().clone();
        if let (Some(fns), Some(session)) = (polkit(), session) {
            respond(fns, &session, &self.entry.text());
        }
        self.entry.set_text("");
    }

    fn on_request(self: &Rc<Self>, text: &str, echo: bool) {
        let n = self.asks.get() + 1;
        self.asks.set(n);
        if n > 1 || echo {
            // Not the password: a code, a second factor. PAM's own words say what it wants.
            self.prompt.set_text(text.trim());
        }
        if self.answer.replace(false) {
            self.send();
        } else {
            self.asked.set(true);
            self.set_busy(false);
            self.entry.grab_focus();
        }
    }

    fn on_completed(self: &Rc<Self>, gained: bool) {
        self.session.borrow_mut().take();
        if self.done.get() {
            return;
        }
        if gained {
            self.finish(true);
        } else {
            let asked = self.asks.get() > 0;
            self.failed(Some(asked));
        }
    }

    /// The try failed: say so and wait for the next Yes, as Windows asks again. `asked` is None when no session
    /// could start, Some(false) when it ended before asking anything.
    fn failed(self: &Rc<Self>, asked: Option<bool>) {
        let t = |nl: &str, en: &str| self.shell.t(nl, en);
        let own = self.pam_error.borrow_mut().take().filter(|text| !text.is_empty());
        let text = own.unwrap_or_else(|| match asked {
            Some(true) => t("Het wachtwoord is onjuist. Probeer het opnieuw.", "The password is incorrect. Try again."),
            _ => t("Er kon niet om het wachtwoord worden gevraagd. Probeer het opnieuw.", "Couldn’t ask for the password. Try again."),
        });
        self.error.set_text(&text);
        self.error.set_visible(true);
        self.info.set_visible(false);
        self.answer.set(false);
        self.asked.set(false);
        self.set_busy(false);
        self.entry.set_text("");
        self.entry.grab_focus();
        if asked.is_some() {
            self.name_user();
        }
    }

    /// Done: tell polkitd (allowed, or cancelled by No, Escape or polkitd itself) and show the next request.
    fn finish(self: &Rc<Self>, allowed: bool) {
        if self.done.replace(true) {
            return;
        }
        let session = self.session.borrow_mut().take();
        if let (Some(fns), Some(session), false) = (polkit(), session, allowed) {
            // SAFETY: a live PolkitAgentSession; its "completed" sees `done` and does nothing
            unsafe { (fns.cancel)(session.as_ptr()) };
        }
        self.entry.set_text("");
        if let Some(invocation) = self.invocation.borrow_mut().take() {
            if allowed {
                invocation.return_value(None);
            } else {
                invocation.return_dbus_error(CANCELLED, "The user said no");
            }
        }
        self.window.destroy();
        if let Some(agent) = agent() {
            agent.current.borrow_mut().take();
            glib::idle_add_local_once(move || agent.next());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(kind: &str, key: &str, id: u32) -> glib::Variant {
        let details = glib::VariantDict::new(None);
        details.insert_value(key, &id.to_variant());
        glib::Variant::tuple_from_iter([kind.to_variant(), details.end()])
    }

    fn identities(list: &[glib::Variant]) -> glib::Variant {
        glib::Variant::array_from_iter_with_type(glib::VariantTy::new("(sa{sv})").unwrap(), list.iter().cloned())
    }

    fn begin(details: &[(&str, &str)], users: &[glib::Variant]) -> glib::Variant {
        let details = glib::Variant::array_from_iter_with_type(
            glib::VariantTy::new("{ss}").unwrap(),
            details.iter().map(|(k, v)| glib::Variant::from_dict_entry(&k.to_variant(), &v.to_variant())),
        );
        glib::Variant::tuple_from_iter([
            "org.freedesktop.policykit.exec".to_variant(),
            "Authentication is required to run `/usr/bin/pacman' as the super user".to_variant(),
            "".to_variant(),
            details,
            "cookie-1".to_variant(),
            identities(users),
        ])
    }

    #[test]
    fn polkits_question_is_read_with_its_users_and_without_groups() {
        let params = begin(
            &[("program", "/usr/bin/pacman"), ("command_line", "/usr/bin/pacman -S webkitgtk-6.0")],
            &[identity("unix-user", "uid", 1000), identity("unix-group", "gid", 998), identity("unix-user", "uid", 1001)],
        );
        let request = parse(&params).expect("BeginAuthentication's arguments");
        assert_eq!(request.action, "org.freedesktop.policykit.exec");
        assert_eq!(request.cookie, "cookie-1");
        assert_eq!(request.uids, [1000, 1001]);
        assert_eq!(program_name(&request.details).as_deref(), Some("pacman"));
        assert_eq!(detail(&request.details, "command_line"), Some("/usr/bin/pacman -S webkitgtk-6.0"));
        assert!(parse(&("only", "two").to_variant()).is_none());
    }

    #[test]
    fn the_users_own_password_answers_when_polkit_accepts_it() {
        assert_eq!(choose(&[0, 1000, 1001], 1000), Some(1000));
        assert_eq!(choose(&[1001, 1002], 1000), Some(1001));
        assert_eq!(choose(&[], 1000), None);
    }

    #[test]
    fn the_app_is_named_by_its_program_and_absent_without_one() {
        let details = vec![("program".to_owned(), "/usr/bin/apt-get".to_owned())];
        assert_eq!(program_name(&details).as_deref(), Some("apt-get"));
        assert_eq!(program_name(&[("polkit.caller-pid".to_owned(), "42".to_owned())]), None);
        assert_eq!(program_name(&[("program".to_owned(), String::new())]), None);
    }

    #[test]
    fn polkit_speaks_the_shells_language() {
        assert_eq!(locale("nl", Some("nl_BE.UTF-8")), "nl_BE.UTF-8");
        assert_eq!(locale("nl", Some("en_US.UTF-8")), "nl_NL.UTF-8");
        assert_eq!(locale("en", Some("en_GB.UTF-8")), "en_GB.UTF-8");
        assert_eq!(locale("en", None), "en_US.UTF-8");
        assert_eq!(locale("nl", Some("nld")), "nl_NL.UTF-8");
    }

    #[test]
    fn the_agent_registers_for_its_login_session() {
        let subject = subject("15");
        assert_eq!(subject.type_().as_str(), "(sa{sv})");
        assert_eq!(subject.child_value(0).str(), Some("unix-session"));
        let details = glib::VariantDict::new(Some(&subject.child_value(1)));
        assert_eq!(details.lookup_value("session-id", None).and_then(|v| v.str().map(str::to_owned)).as_deref(), Some("15"));
    }

    #[test]
    fn the_account_shows_its_full_name_when_it_has_one() {
        assert_eq!(display_name("Robin de Vries,,,", "robin"), "Robin de Vries");
        assert_eq!(display_name("", "winpoint"), "winpoint");
        assert_eq!(display_name(" ,room", "winpoint"), "winpoint");
    }
}
