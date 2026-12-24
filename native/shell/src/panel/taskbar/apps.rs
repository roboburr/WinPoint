//! The taskbar's app buttons (taskbar.js computeGroups / render, shell.js app catalogue, pins and window store):
//! pinned apps (taskbar.pinned, the shipped browser pin shows the user's default browser) and running windows,
//! merged by desktop id (aliases: snap names, reverse-DNS tail, icon, name), unpinned running apps in first-seen
//! order. Icons: the catalogue's; for our own apps their desktop entry's (own_entry). Click: launch, focus or
//! minimize the one window, or the window list of a group; middle click: a new instance; right click: the jump
//! list (flyouts::menus). Hover: the window list after 450 ms. Drag: reorder the pins. Too many apps for the
//! room: a "..." button with the rest.
//!
//! Every taskbar (the main one and those of the other monitors, panel/strips.rs) has its own buttons (`Apps`, one
//! per taskbar, `Role`); the catalogue, the window list and the pins being written are shared (`Catalog`).
//!
//! Instellingen › Multitasking's "Op de taakbalk alle geopende vensters weergeven" (taskbar.allDesktops, settings
//! parity amendment 12): Windows' default "Alleen op het bureaublad dat ik gebruik" shows the windows of the desktop
//! (GNOME workspace) in use and those on every desktop, "Op alle bureaubladen" all of them; a pinned app whose windows
//! are all on other desktops stays as a pin. Every taskbar filters alike. Taakweergave (flyouts/menus/taskview.rs)
//! takes the same desktop for taskView.allDesktops (`desktop_in_use`, `shows_on_desktop`).
use super::util;
use crate::core::Shell;
use crate::panel::strips::Mode;
use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

const PITCH: i32 = 44; // 40 px button + 4 px gap
// how long a wider tray keeps its room after it got narrower (layout)
const TRAY_MEMORY: Duration = Duration::from_secs(30);
const PREVIEW_DELAY: u64 = 450;
const DROP_OPEN_DELAY: u64 = 350;
const SHIPPED_TASKBAR: [&[&str]; 2] = [
    &["win11shell-explorer.desktop", "firefox_firefox.desktop", "snap-store_snap-store.desktop", "win11shell-settings.desktop"],
    &["org.gnome.Nautilus.desktop", "firefox_firefox.desktop", "win11shell-settings.desktop"],
];
const SHIPPED_BROWSER: &str = "firefox_firefox.desktop";

#[derive(Clone)]
pub struct Group {
    pub key: String,
    pub app_id: Option<String>,
    pub pinned: bool,
    pub windows: Vec<Value>,
    pub name: String,
    pub icon: String,
}

struct AppButton {
    button: gtk::Button,
    image: gtk::Image,
}

#[derive(Default)]
struct Drag {
    key: String,
    start_x: f64,
    active: bool,
}

/// Which taskbar an `Apps` belongs to: the main one (with Start, the tray and the clock) or the taskbar of another
/// monitor (its index), which has only app buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Main,
    Secondary(i64),
}

/// What every taskbar shares: the catalogue (apps.list + apps.defaults), the extension's window list and the pins
/// that were just written.
struct Catalog {
    shell: Rc<Shell>,
    list: RefCell<Vec<Value>>,
    by_id: RefCell<HashMap<String, Value>>,
    alias: RefCell<HashMap<String, String>>,
    browser: RefCell<Option<String>>,
    ready: Cell<bool>,
    load_seq: Cell<u64>,
    load_timer: RefCell<Option<glib::SourceId>>,
    windows: RefCell<Vec<Value>>,
    /// The extension's `activeWorkspace` with the window list (windows.list, windows.changed), when it reports one.
    active_workspace: Cell<Option<i64>>,
    /// The focus history (window ids, most recent first), for the desktop in use when the extension does not say.
    recent: RefCell<Vec<String>>,
    pending_pins: RefCell<Option<(Vec<String>, Instant)>>,
}

/// The buttons of one taskbar.
pub struct Apps {
    shell: Rc<Shell>,
    cat: Rc<Catalog>,
    role: Role,
    /// The start of its widget names: "tb" for the main taskbar (tb-app-<key>, tb-more, tb-pv-<id>), "tb-m<N>"
    /// for the taskbar of monitor N.
    prefix: String,
    strip: gtk::Widget,
    /// The compositor's logical monitor size, kept current by the owner of the panel window.
    monitor_size: Rc<Cell<(i32, i32)>>,
    pub boxw: gtk::Box,
    group_box: RefCell<Option<gtk::Widget>>,
    tray: RefCell<Option<gtk::Widget>>,
    /// A taskbar of another monitor: its bar and group, which it aligns itself (taskbar.alignment), and the alignment
    /// it has.
    bar: RefCell<Option<(gtk::CenterBox, gtk::Box)>>,
    align: RefCell<String>,
    /// A taskbar of another monitor: its jump list (a popover there) is open, so no window list opens over it (the
    /// main taskbar's open flyout does the same).
    menu_open: Rc<Cell<bool>>,
    running_order: RefCell<Vec<String>>,
    groups: RefCell<Vec<Group>>,
    buttons: RefCell<HashMap<String, Rc<AppButton>>>,
    overflow_btn: gtk::Button,
    overflow_keys: RefCell<Vec<String>>,
    max_apps: Cell<usize>,
    layout_queued: Cell<bool>,
    // the tray's earlier widths, each with the moment it stopped being the width, and the re-check when the
    // widest of the last TRAY_MEMORY runs out
    tray_seen: RefCell<VecDeque<(Instant, i32)>>,
    tray_last: Cell<i32>,
    tray_timer: RefCell<Option<glib::SourceId>>,
    render_timer: RefCell<Option<glib::SourceId>>,
    // where each window's button rests, for GNOME's minimize animation (windows.setIconRects)
    icon_timer: RefCell<Option<glib::SourceId>>,
    icon_key: RefCell<String>,
    drag: RefCell<Option<Drag>>,
    shift: Cell<bool>,
    // window list (hover preview)
    preview: RefCell<Option<gtk::Popover>>,
    preview_key: RefCell<Option<String>>,
    preview_sticky: Cell<bool>,
    preview_sig: RefCell<String>,
    preview_closed: RefCell<(String, Option<Instant>)>,
    preview_thumbs: RefCell<HashMap<String, (u64, gdk::Texture)>>,
    preview_thumb_req: Cell<u64>,
    preview_slots: RefCell<Vec<(String, gtk::Box, gtk::Widget)>>,
    preview_cloned: RefCell<HashSet<String>>,
    preview_clone_seq: Cell<u64>,
    preview_clones_sent: RefCell<String>,
    show_timer: RefCell<Option<glib::SourceId>>,
    hide_timer: RefCell<Option<glib::SourceId>>,
}

thread_local! {
    static CATALOG: RefCell<Option<Rc<Catalog>>> = const { RefCell::new(None) };
    /// Every taskbar's buttons, the main taskbar's first.
    static TASKBARS: RefCell<Vec<Rc<Apps>>> = const { RefCell::new(Vec::new()) };
}

fn catalog() -> Option<Rc<Catalog>> {
    CATALOG.with(|c| c.borrow().clone())
}

/// The main taskbar's buttons.
fn with<R>(f: impl FnOnce(&Rc<Apps>) -> R) -> Option<R> {
    let a = TASKBARS.with(|t| t.borrow().iter().find(|a| a.role == Role::Main).cloned());
    a.map(|a| f(&a))
}

/// Every taskbar's buttons.
fn each(f: impl Fn(&Rc<Apps>)) {
    let all = TASKBARS.with(|t| t.borrow().clone());
    for a in &all {
        f(a);
    }
}

fn cancel(slot: &RefCell<Option<glib::SourceId>>) {
    if let Some(id) = slot.borrow_mut().take() {
        id.remove();
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned()
}

pub fn id_of(v: &Value) -> String {
    match v.get("id") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn norm(s: &str) -> String {
    let l = s.to_lowercase();
    l.strip_suffix(".desktop").map(str::to_owned).unwrap_or(l)
}

/// Our own apps (win11shell-settings.desktop, ...): the name after "win11shell-".
pub fn own_app(id: &str) -> Option<&'static str> {
    let base = id.strip_suffix(".desktop").unwrap_or(id);
    ["settings", "taskmgr", "explorer", "alles", "disks"]
        .into_iter()
        .find(|n| base == format!("win11shell-{n}"))
}

/// The desktop entry of one of our own apps in the catalogue (host/src/apps/catalog.rs: id
/// "win11shell-<kind>.desktop", `entry` the entry scripts/install.py writes for it, io.github.win11shell.<Name>
/// .desktop after the app's GApplication id = its windows' app id and StartupWMClass; the one table is host
/// launch.rs OWN_APP_IDS). Several are NoDisplay; their Icon= is what GNOME shows for those windows.
fn own_entry(app: &Value) -> Option<String> {
    (app["own"] == true).then(|| s(app, "entry")).filter(|entry| !entry.is_empty())
}

thread_local! {
    static ENTRY_ICONS: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
}

/// Icon= of the desktop entry `<id>.desktop` (the first one in the XDG data dirs, the user's own first, as GIO
/// looks it up), NoDisplay entries included: GNOME's window tracker matches those too. None for a missing or
/// Hidden entry or one without an icon. Cached until the catalogue changes (apps.changed).
fn entry_icon(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() || id.contains('/') || id.starts_with('.') {
        return None;
    }
    let file = if id.ends_with(".desktop") { id.to_owned() } else { format!("{id}.desktop") };
    if let Some(known) = ENTRY_ICONS.with(|c| c.borrow().get(&file).cloned()) {
        return known;
    }
    let icon = std::iter::once(glib::user_data_dir())
        .chain(glib::system_data_dirs())
        .map(|dir| dir.join("applications").join(&file))
        .find(|path| path.is_file())
        .and_then(|path| {
            let entry = glib::KeyFile::new();
            entry.load_from_file(&path, glib::KeyFileFlags::NONE).ok()?;
            if entry.boolean("Desktop Entry", "Hidden").unwrap_or(false) {
                return None;
            }
            let icon = entry.string("Desktop Entry", "Icon").ok()?;
            Some(icon.trim().to_owned()).filter(|i| !i.is_empty())
        });
    ENTRY_ICONS.with(|c| c.borrow_mut().insert(file, icon.clone()));
    icon
}

/// The icon of a window's own desktop entry: the extension's (GNOME's window tracker: the entry named by the
/// window's app id or StartupWMClass), else `<app id>.desktop` read here.
fn window_icon(w: &Value) -> Option<String> {
    Some(s(w, "icon")).filter(|i| !i.is_empty()).or_else(|| entry_icon(&s(w, "appId")))
}

/// "firefox_firefox" -> "firefox" (a snap's doubled name).
fn undouble(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 3 && b.len() % 2 == 1 {
        let mid = b.len() / 2;
        if b[mid] == b'_' && b[..mid] == b[mid + 1..] {
            return s[..mid].to_owned();
        }
    }
    s.to_owned()
}

fn guess_name(shell: &Shell, id: &str) -> String {
    if let Some(own) = own_app(id).filter(|_| id.ends_with(".desktop")) {
        return match own {
            "settings" => shell.t("Instellingen", "Settings"),
            "taskmgr" => shell.t("Taakbeheer", "Task Manager"),
            "explorer" => shell.t("Verkenner", "File Explorer"),
            "alles" => "Alles".into(),
            _ => shell.t("Schijven", "Disks"),
        };
    }
    let base = undouble(id.strip_suffix(".desktop").unwrap_or(id));
    let tail = base.rsplit('.').next().unwrap_or(&base).to_owned();
    let mut c = tail.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => tail,
    }
}

fn guess_icon(id: &str) -> String {
    undouble(id.strip_suffix(".desktop").unwrap_or(id))
}

fn name_from_window(shell: &Shell, w: &Value) -> String {
    let title = s(w, "title");
    let mut tail: Option<&str> = None;
    for sep in [" \u{2014} ", " \u{2013} ", " - "] {
        if let Some(i) = title.rfind(sep) {
            let t = &title[i + sep.len()..];
            if tail.is_none_or(|old| t.len() < old.len()) {
                tail = Some(t);
            }
        }
    }
    if let Some(t) = tail
        && t != title
        && t.chars().count() < 32
        && !t.trim().is_empty()
    {
        return t.trim().to_owned();
    }
    let app_id = s(w, "appId");
    if app_id == "io.github.win11shell.DesktopDialog" && !title.is_empty() {
        return title;
    }
    let seed = if !app_id.is_empty() { app_id } else if !title.is_empty() { title } else { "App".into() };
    guess_name(shell, &seed)
}

/// "Recept - Mozilla Firefox" -> "Recept" when the group already says Firefox.
fn clean_title(title: &str, app_name: &str) -> String {
    let name = app_name.trim();
    if name.is_empty() {
        return title.to_owned();
    }
    let pattern = format!("\\s+[\u{2014}\u{2013}-]\\s+(?:mozilla\\s+)?{}$", glib::Regex::escape_string(name));
    let out = glib::Regex::new(&pattern, glib::RegexCompileFlags::CASELESS, glib::RegexMatchFlags::empty())
        .ok()
        .flatten()
        .and_then(|re| re.replace(title, 0, "", glib::RegexMatchFlags::empty()).ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    if out.is_empty() { title.to_owned() } else { out }
}

/// What the window list shows of a group (it is rebuilt only when this changes).
fn preview_sig(g: &Group) -> String {
    let mut out = format!("{}|{}", g.name, g.icon);
    for w in &g.windows {
        out.push_str(&format!("|{}:{}:{}:{}", id_of(w), s(w, "title"), is_focused(w), w["minimized"] == true));
    }
    out
}

/// How many buttons (including "...") fit after reserving the fixed controls and the actual tray on the right.
/// CenterBox keeps a small group centered and shifts a wider group left before it needs overflow.
fn fits(width: i32, monitor_width: i32, tray: i32, fixed: i32) -> usize {
    // GTK may temporarily enlarge a full window when search expands. Its allocated width must not create room
    // beyond the monitor, or the enlarged window and the excess buttons would keep each other in place.
    let width = width.min(monitor_width);
    ((width - tray - 8 - 16 - fixed + 4) / PITCH).max(1) as usize
}

/// The cap after a layout: fewer at once when `old` no longer fits (`now`: next to the tray as it is), more only
/// as far as they fit next to the widest tray of the last TRAY_MEMORY (`widest`).
fn next_cap(old: usize, now: usize, widest: usize) -> usize {
    if old > now { now } else { old.max(widest) }
}

fn is_focused(w: &Value) -> bool {
    w["focused"] == true && w["minimized"] != true
}

/// Whether the taskbar `role` shows a window on `monitor` (None: unknown, the extension's -1). `strips` are the
/// monitors with a taskbar of their own; without any, the main taskbar shows every window, as on one monitor. Windows
/// 11: "Alle taakbalken" shows every window everywhere; "Hoofdtaakbalk en taakbalk waar het venster is geopend" every
/// window on the main taskbar and a monitor's own on its taskbar; "Taakbalk waar het venster is geopend" each
/// taskbar its own monitor's (the main taskbar also a window on a monitor without a taskbar).
pub fn shows(role: Role, mode: Mode, primary: i64, strips: &[i64], monitor: Option<i64>) -> bool {
    match role {
        Role::Main => {
            strips.is_empty()
                || mode != Mode::Window
                || monitor.is_none_or(|m| m == primary || !strips.contains(&m))
        }
        Role::Secondary(n) => mode == Mode::All || monitor == Some(n),
    }
}

/// The pins are on the main taskbar, and with "Alle taakbalken" on every taskbar.
pub fn shows_pins(role: Role, mode: Mode) -> bool {
    role == Role::Main || mode == Mode::All
}

/// A window's monitor in the extension's window JSON (None for -1 or none).
fn monitor_of(w: &Value) -> Option<i64> {
    w["monitor"].as_i64().filter(|m| *m >= 0)
}

/// The desktop (GNOME workspace index) in use: the extension's `activeWorkspace` when it reports one, else that of
/// the window with the focus, else that of the most recently used window (`recent`, ids; the taskbar or Taakweergave
/// may have the focus itself); a window on every desktop (`pinned`) or without one (-1) says nothing. None: nothing
/// to go by.
pub(crate) fn desktop_in_use(windows: &[Value], reported: Option<i64>, recent: &[String]) -> Option<i64> {
    if let Some(n) = reported.filter(|n| *n >= 0) {
        return Some(n);
    }
    let desktop = |w: &Value| (w["pinned"] != true).then(|| w["workspace"].as_i64()).flatten().filter(|n| *n >= 0);
    if let Some(n) = windows.iter().filter(|w| is_focused(w)).find_map(desktop) {
        return Some(n);
    }
    recent.iter().find_map(|id| windows.iter().find(|w| id_of(w) == *id).and_then(desktop))
}

/// Whether a window shows on desktop `active`: one on it, on every desktop (`pinned`, GNOME's sticky window) or on
/// none known; every window when the desktop is not known (None).
pub(crate) fn shows_on_desktop(w: &Value, active: Option<i64>) -> bool {
    active.is_none_or(|a| w["pinned"] == true || w["onActiveOutputWorkspace"].as_bool()
        .unwrap_or_else(|| w["workspace"].as_i64().is_none_or(|n| n < 0 || n == a)))
}

/// The desktop whose windows the taskbars show: None (every window) with taskbar.allDesktops on, else the desktop
/// in use.
fn taskbar_desktop(all_desktops: &Value, windows: &[Value], reported: Option<i64>, recent: &[String]) -> Option<i64> {
    if *all_desktops == true { None } else { desktop_in_use(windows, reported, recent) }
}

/// The extension's window list and its `activeWorkspace` (windows.list: `{windows, activeWorkspace?}`, or a bare
/// array from an old extension).
fn window_list(answer: &Value) -> (Vec<Value>, Option<i64>) {
    let windows = answer
        .get("windows")
        .and_then(|w| w.as_array().cloned())
        .or_else(|| answer.as_array().cloned())
        .unwrap_or_default();
    (windows, answer.get("activeWorkspace").and_then(Value::as_i64))
}

pub fn build(shell: &Rc<Shell>, strip: &gtk::Widget, monitor_size: Rc<Cell<(i32, i32)>>) -> gtk::Box {
    build_for(shell, strip, Role::Main, monitor_size).0
}

/// The app buttons of a taskbar (`strip` its root): the main one's (`build`) or another monitor's. The first one
/// loads the catalogue and follows the window list for all.
pub fn build_for(shell: &Rc<Shell>, strip: &gtk::Widget, role: Role, monitor_size: Rc<Cell<(i32, i32)>>) -> (gtk::Box, Rc<Apps>) {
    let cat = catalog().unwrap_or_else(|| Catalog::install(shell));
    let prefix = match role {
        Role::Main => "tb".to_owned(),
        Role::Secondary(n) => format!("tb-m{n}"),
    };
    let boxw = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    boxw.add_css_class("w11-tb-apps");
    boxw.set_valign(gtk::Align::Center);

    let overflow_btn = super::edge::button();
    overflow_btn.add_css_class("w11-tb-btn");
    overflow_btn.add_css_class("w11-tb-overflow");
    overflow_btn.add_css_class("w11-tb-hit");
    overflow_btn.set_widget_name(&format!("{prefix}-more"));
    overflow_btn.set_child(Some(&crate::icons::glyph("more", 20)));
    overflow_btn.set_visible(false);

    let apps = Rc::new(Apps {
        shell: shell.clone(),
        cat: cat.clone(),
        role,
        prefix,
        strip: strip.clone(),
        monitor_size,
        boxw: boxw.clone(),
        group_box: RefCell::new(None),
        tray: RefCell::new(None),
        bar: RefCell::new(None),
        align: RefCell::new(String::new()),
        menu_open: Rc::new(Cell::new(false)),
        running_order: RefCell::new(Vec::new()),
        groups: RefCell::new(Vec::new()),
        buttons: RefCell::new(HashMap::new()),
        overflow_btn,
        overflow_keys: RefCell::new(Vec::new()),
        max_apps: Cell::new(usize::MAX),
        layout_queued: Cell::new(false),
        tray_seen: RefCell::new(VecDeque::new()),
        tray_last: Cell::new(0),
        tray_timer: RefCell::new(None),
        render_timer: RefCell::new(None),
        icon_timer: RefCell::new(None),
        icon_key: RefCell::new(String::new()),
        drag: RefCell::new(None),
        shift: Cell::new(false),
        preview: RefCell::new(None),
        preview_key: RefCell::new(None),
        preview_sticky: Cell::new(false),
        preview_sig: RefCell::new(String::new()),
        preview_closed: RefCell::new((String::new(), None)),
        preview_thumbs: RefCell::new(HashMap::new()),
        preview_thumb_req: Cell::new(0),
        preview_slots: RefCell::new(Vec::new()),
        preview_cloned: RefCell::new(HashSet::new()),
        preview_clone_seq: Cell::new(0),
        preview_clones_sent: RefCell::new(String::new()),
        show_timer: RefCell::new(None),
        hide_timer: RefCell::new(None),
    });
    let weak = Rc::downgrade(&apps);
    apps.overflow_btn.connect_clicked(move |b| {
        if let Some(a) = weak.upgrade() {
            a.open_overflow(b);
        }
    });
    TASKBARS.with(|t| {
        let mut t = t.borrow_mut();
        t.retain(|a| a.role != role);
        if role == Role::Main { t.insert(0, apps.clone()) } else { t.push(apps.clone()) }
    });
    apps.update_texts();
    if cat.ready.get() {
        apps.render();
    }
    (boxw, apps)
}

/// The taskbar of monitor `monitor` went (panel/strips.rs): its buttons are no longer updated.
pub fn unregister(monitor: i64) {
    let gone: Vec<Rc<Apps>> = TASKBARS.with(|t| {
        let mut t = t.borrow_mut();
        let (gone, keep): (Vec<_>, Vec<_>) = t.drain(..).partition(|a| a.role == Role::Secondary(monitor));
        *t = keep;
        gone
    });
    for a in gone {
        a.hide_preview();
        for timer in [&a.tray_timer, &a.render_timer, &a.icon_timer] {
            cancel(timer);
        }
    }
}

/// Render every taskbar again (which taskbars exist decides what the main one shows, panel/strips.rs).
pub fn render_all() {
    each(|a| a.render());
}

/// The centre group and the tray, for the room the buttons have (taskbar.js layout()).
pub fn set_layout_widgets(group: &gtk::Widget, tray: &gtk::Widget) {
    with(|a| {
        *a.group_box.borrow_mut() = Some(group.clone());
        *a.tray.borrow_mut() = Some(tray.clone());
    });
}

/// The strip's width changed, or the tray's allocation did: check how many buttons fit.
pub fn queue_layout() {
    with(|a| a.queue_layout());
}

/// A monitor changed size; recalculate before GTK can maintain the old minimum allocation.
pub fn queue_all_layouts() {
    each(|a| a.queue_layout());
}

/// The tray's icons changed: check now (the layout measures, so it need not wait for GTK's allocation).
pub fn layout_now() {
    with(|a| a.layout());
}

/// Settings changed (`data`, core::touches): the buttons render for the pins, taskbar.allDesktops and the language only.
pub fn settings_changed(data: &Value, lang_changed: bool) {
    let Some(cat) = catalog() else { return };
    let done = {
        let pending = cat.pending_pins.borrow();
        pending.as_ref().is_some_and(|(ids, at)| {
            let now = cat.shell.setting("taskbar.pinned");
            let raw: Vec<String> =
                now.as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            &raw == ids || at.elapsed() > Duration::from_secs(3)
        })
    };
    if done {
        *cat.pending_pins.borrow_mut() = None;
    }
    if lang_changed {
        each(|a| a.update_texts());
        cat.load();
    }
    if done || lang_changed || crate::core::touches(data, &["taskbar.pinned", "taskbar.allDesktops"]) {
        render_all();
    }
    if lang_changed || crate::core::touches(data, &["taskbar.alignment"]) {
        each(|a| a.apply_alignment());
    }
}

pub fn flyout_opened() {
    each(|a| a.hide_preview());
}

/// Win+1…9 (Windows): the button at `index` (from 0) of the main taskbar, counted left to right as Windows counts.
/// False when there is no such button.
pub fn activate_index(index: usize) -> bool {
    with(|a| {
        let key = a.groups.borrow().get(index).map(|g| g.key.clone());
        key.map(|key| a.activate_from_keyboard(&key)).is_some()
    })
    .unwrap_or(false)
}

/// The extension adopted the panel again (its enable after the lock screen): it starts without any taskbar's
/// rectangles, while each taskbar sends its own only when they changed in its window. So every one sends again.
pub fn resend_icon_rects() {
    each(|a| {
        a.icon_key.borrow_mut().clear();
        a.icon_rects_soon();
    });
}

impl Catalog {
    /// The shared part, once: the catalogue (windows group under their app once it is there, or after 1.5 s) and
    /// the extension's window list (windows.list, windows.changed, windows.focused).
    fn install(shell: &Rc<Shell>) -> Rc<Catalog> {
        let cat = Rc::new(Catalog {
            shell: shell.clone(),
            list: RefCell::new(Vec::new()),
            by_id: RefCell::new(HashMap::new()),
            alias: RefCell::new(HashMap::new()),
            browser: RefCell::new(None),
            ready: Cell::new(false),
            load_seq: Cell::new(0),
            load_timer: RefCell::new(None),
            windows: RefCell::new(Vec::new()),
            active_workspace: Cell::new(None),
            recent: RefCell::new(Vec::new()),
            pending_pins: RefCell::new(None),
        });
        CATALOG.with(|c| *c.borrow_mut() = Some(cat.clone()));
        cat.load();
        glib::timeout_add_local_once(Duration::from_millis(1500), || {
            if let Some(c) = catalog()
                && !c.ready.get()
            {
                c.ready.set(true);
                render_all();
            }
        });
        shell.on("apps.changed", |_, _| {
            ENTRY_ICONS.with(|c| c.borrow_mut().clear());
            let Some(c) = catalog() else { return };
            cancel(&c.load_timer);
            *c.load_timer.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(400), || {
                if let Some(c) = catalog() {
                    *c.load_timer.borrow_mut() = None;
                    c.load();
                }
            }));
        });
        let (windows, active) = window_list(&shell.gnome.call("windows.list", &json!({})).unwrap_or(Value::Null));
        cat.set_windows(windows, active);
        shell.on("windows.changed", |_, data| {
            let Some(c) = catalog() else { return };
            c.set_windows(data["windows"].as_array().cloned().unwrap_or_default(), data["activeWorkspace"].as_i64());
            each(|a| a.render_soon());
        });
        shell.on("windows.focused", |_, data| {
            let focused = match &data["id"] {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            let Some(c) = catalog() else { return };
            for w in c.windows.borrow_mut().iter_mut() {
                let on = focused.as_deref().is_some_and(|f| f == id_of(w));
                w["focused"] = Value::Bool(on);
            }
            if let Some(id) = focused {
                c.touch(&id);
            }
            each(|a| a.render_soon());
        });
        cat
    }

    /// A new window list from the extension, with its `activeWorkspace` (None: it did not say).
    fn set_windows(&self, windows: Vec<Value>, active: Option<i64>) {
        if let Some(id) = windows.iter().find(|w| is_focused(w)).map(id_of) {
            self.touch(&id);
        }
        *self.windows.borrow_mut() = windows;
        self.active_workspace.set(active);
    }

    /// The window `id` has the focus: first in the focus history.
    fn touch(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let mut recent = self.recent.borrow_mut();
        if recent.first().map(String::as_str) == Some(id) {
            return;
        }
        recent.retain(|x| x != id);
        recent.insert(0, id.to_owned());
        recent.truncate(200);
    }

    /// The desktop whose windows the taskbars show (taskbar.allDesktops; None: every window).
    fn desktop(&self) -> Option<i64> {
        let windows = self.windows.borrow();
        taskbar_desktop(&self.shell.setting("taskbar.allDesktops"), &windows, self.active_workspace.get(), &self.recent.borrow())
    }

    fn load(self: &Rc<Self>) {
        self.load_seq.set(self.load_seq.get() + 1);
        let seq = self.load_seq.get();
        let shell = self.shell.clone();
        shell.backend.set_lang(shell.lang());
        let s2 = shell.clone();
        let weak = Rc::downgrade(self);
        shell.call("apps.defaults", json!({}), move |defaults| {
            s2.call("apps.list", json!({}), move |list| {
                let Some(c) = weak.upgrade() else { return };
                if c.load_seq.get() != seq {
                    return;
                }
                if let Ok(d) = &defaults {
                    *c.browser.borrow_mut() = d["browser"]["id"].as_str().map(str::to_owned);
                }
                match list {
                    Ok(Value::Array(l)) => {
                        let l: Vec<Value> = l
                            .into_iter()
                            .filter(|x| x.get("id").and_then(|i| i.as_str()).is_some_and(|i| !i.is_empty()) && x["noDisplay"] != true)
                            .collect();
                        *c.list.borrow_mut() = l;
                    }
                    Ok(_) => *c.list.borrow_mut() = Vec::new(),
                    Err(e) => eprintln!("winp-shell: apps.list: {e}"),
                }
                c.index();
                c.ready.set(true);
                render_all();
            });
        });
    }

    fn index(&self) {
        let list = self.list.borrow();
        let mut by_id = HashMap::new();
        let mut alias: HashMap<String, String> = HashMap::new();
        let mut put = |k: String, id: &str| {
            if !k.is_empty() && !alias.contains_key(&k) {
                alias.insert(k, id.to_owned());
            }
        };
        for a in list.iter() {
            let id = s(a, "id");
            by_id.insert(id.clone(), a.clone());
            put(norm(&id), &id);
        }
        for a in list.iter() {
            let id = s(a, "id");
            let n = norm(&id);
            if let Some((x, y)) = n.split_once('_')
                && !x.is_empty()
                && !y.is_empty()
            {
                put(x.to_owned(), &id);
                put(y.to_owned(), &id);
            }
            put(n.rsplit('.').next().unwrap_or("").to_owned(), &id);
            for p in ["org.", "com.", "io.", "net.", "dev."] {
                if let Some(rest) = n.strip_prefix(p)
                    && let Some((_, tail)) = rest.split_once('.')
                {
                    put(tail.to_owned(), &id);
                }
            }
            let icon = norm(&s(a, "icon"));
            put(icon.rsplit('/').next().unwrap_or("").to_owned(), &id);
            put(s(a, "name").to_lowercase(), &id);
        }
        drop(list);
        *self.by_id.borrow_mut() = by_id;
        *self.alias.borrow_mut() = alias;
    }

    fn app(&self, id: &str) -> Option<Value> {
        self.by_id.borrow().get(id).cloned()
    }

    /// Best app for a window: exact desktop id, then aliases.
    fn resolve(&self, desktop_id: &str, app_id: &str) -> Option<Value> {
        if !desktop_id.is_empty()
            && let Some(a) = self.app(desktop_id)
        {
            return Some(a);
        }
        let alias = self.alias.borrow();
        for k in [desktop_id, app_id] {
            if k.is_empty() {
                continue;
            }
            let n = norm(k);
            if let Some(id) = alias.get(&n) {
                return self.app(id);
            }
            let tail = n.rsplit('.').next().unwrap_or("");
            if let Some(id) = alias.get(tail) {
                return self.app(id);
            }
        }
        None
    }

    fn default_browser(&self) -> Option<String> {
        self.browser.borrow().clone().filter(|b| self.by_id.borrow().contains_key(b))
    }

    /// taskbar.pinned as shown: while it is the shipped list, the browser pin is the user's default browser.
    pub fn pins(&self) -> Vec<String> {
        if let Some((ids, _)) = self.pending_pins.borrow().as_ref() {
            return ids.clone();
        }
        let v = self.shell.setting("taskbar.pinned");
        let ids: Vec<String> = v.as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        if !SHIPPED_TASKBAR.iter().any(|d| d.len() == ids.len() && d.iter().zip(&ids).all(|(a, b)| a == b)) {
            return ids;
        }
        let Some(b) = self.default_browser().filter(|b| b != SHIPPED_BROWSER) else { return ids };
        if ids.contains(&b) {
            ids.into_iter().filter(|x| x != SHIPPED_BROWSER).collect()
        } else {
            ids.into_iter().map(|x| if x == SHIPPED_BROWSER { b.clone() } else { x }).collect()
        }
    }

    fn set_pins(&self, ids: Vec<String>) {
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<String> = ids.into_iter().filter(|x| seen.insert(x.clone())).collect();
        self.shell.set_setting("taskbar.pinned", json!(ids));
        *self.pending_pins.borrow_mut() = Some((ids, Instant::now()));
        render_all();
    }
}

impl Apps {
    fn update_texts(&self) {
        self.overflow_btn.set_tooltip_text(Some(&self.shell.t("Meer apps", "More apps")));
    }

    /// A taskbar of another monitor: its bar and the group with the buttons, which it aligns as the main taskbar
    /// does (taskbar.alignment: centred, or 8 px from the left edge).
    pub fn set_bar(&self, center: &gtk::CenterBox, group: &gtk::Box) {
        *self.bar.borrow_mut() = Some((center.clone(), group.clone()));
        self.apply_alignment();
    }

    fn apply_alignment(&self) {
        let Some((center, group)) = self.bar.borrow().clone() else { return };
        let align = if self.shell.setting("taskbar.alignment").as_str() == Some("left") { "left" } else { "center" };
        if *self.align.borrow() == align {
            return;
        }
        *self.align.borrow_mut() = align.to_owned();
        center.set_start_widget(None::<&gtk::Widget>);
        center.set_center_widget(None::<&gtk::Widget>);
        if align == "left" {
            group.set_margin_start(8);
            center.set_start_widget(Some(&group));
        } else {
            group.set_margin_start(0);
            center.set_center_widget(Some(&group));
        }
        util::set_class(&self.strip, "is-left", align == "left");
    }

    fn compute_groups(&self) -> Vec<Group> {
        let cat = &self.cat;
        let no_catalog = cat.list.borrow().is_empty();
        let ctx = crate::panel::strips::context();
        let pins = if shows_pins(self.role, ctx.mode) { cat.pins() } else { Vec::new() };
        let desktop = cat.desktop();
        let mut out: Vec<Group> = Vec::new();
        for id in pins {
            if out.iter().any(|g| g.key == id) {
                continue;
            }
            let app = cat.app(&id);
            let own = id.ends_with(".desktop") && own_app(&id).is_some();
            if app.is_none() && (!no_catalog || !own) {
                continue;
            }
            let name = app.as_ref().map(|a| s(a, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| guess_name(&self.shell, &id));
            // our own apps: the icon of their desktop entry, as their windows have it
            let icon = app
                .as_ref()
                .and_then(own_entry)
                .and_then(|entry| entry_icon(&entry))
                .or_else(|| app.as_ref().map(|a| s(a, "icon")).filter(|n| !n.is_empty()))
                .unwrap_or_else(|| guess_icon(&id));
            out.push(Group { key: id.clone(), app_id: Some(id), pinned: true, windows: Vec::new(), name, icon });
        }
        for w in cat.windows.borrow().iter() {
            if !shows(self.role, ctx.mode, ctx.primary, &ctx.strips, monitor_of(w)) || !shows_on_desktop(w, desktop) {
                continue;
            }
            let app = cat.resolve(&s(w, "desktopId"), &s(w, "appId"));
            let key = match &app {
                Some(a) => s(a, "id"),
                None => {
                    let seed = [s(w, "appId"), s(w, "icon"), s(w, "title"), format!("h:{}", id_of(w))]
                        .into_iter()
                        .find(|x| !x.is_empty())
                        .unwrap_or_default();
                    format!("win:{seed}")
                }
            };
            if let Some(g) = out.iter_mut().find(|g| g.key == key) {
                g.windows.push(w.clone());
                continue;
            }
            let name = app.as_ref().map(|a| s(a, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| name_from_window(&self.shell, w));
            let app_icon = app.as_ref().map(|a| s(a, "icon")).filter(|n| !n.is_empty());
            // The window of one of our apps resolves to the catalogue's own app (the extension names it
            // win11shell-<kind>.desktop); the window's own desktop entry (io.github.win11shell.<Name>.desktop,
            // NoDisplay or not, a path icon included) is what GNOME shows for it, and the catalogue's icon only when
            // that entry has none. Other apps: the catalogue's icon, then the window's entry.
            let icon = match app.as_ref().and_then(own_entry) {
                Some(entry) => window_icon(w).or_else(|| entry_icon(&entry)).or(app_icon),
                None => app_icon.or_else(|| window_icon(w)),
            }
            .unwrap_or_else(|| s(w, "appId"));
            out.push(Group {
                key,
                app_id: app.as_ref().map(|a| s(a, "id")),
                pinned: false,
                windows: vec![w.clone()],
                name,
                icon,
            });
        }
        // stable order for unpinned running apps
        let unpinned: Vec<String> = out.iter().filter(|g| !g.pinned).map(|g| g.key.clone()).collect();
        let mut order = self.running_order.borrow_mut();
        order.retain(|k| unpinned.contains(k));
        for k in &unpinned {
            if !order.contains(k) {
                order.push(k.clone());
            }
        }
        let mut ordered: Vec<Group> = out.iter().filter(|g| g.pinned).cloned().collect();
        for k in order.iter() {
            if let Some(g) = out.iter().find(|g| &g.key == k) {
                ordered.push(g.clone());
            }
        }
        ordered
    }

    fn group(&self, key: &str) -> Option<Group> {
        self.groups.borrow().iter().find(|g| g.key == key).cloned()
    }

    fn render_soon(self: &Rc<Self>) {
        if self.render_timer.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        *self.render_timer.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(16), move || {
            if let Some(a) = weak.upgrade() {
                *a.render_timer.borrow_mut() = None;
                a.render();
            }
        }));
    }

    pub fn render(self: &Rc<Self>) {
        if self.drag.borrow().as_ref().is_some_and(|d| d.active) {
            return; // never reshuffle under the pointer
        }
        if !self.cat.ready.get() {
            return; // wait for apps.list so windows group under the right app
        }
        let groups = self.compute_groups();
        let max = self.max_apps.get();
        let (visible, overflow): (Vec<Group>, Vec<String>) = if groups.len() > max {
            let n = max.saturating_sub(1);
            (groups[..n].to_vec(), groups[n..].iter().map(|g| g.key.clone()).collect())
        } else {
            (groups.clone(), Vec::new())
        };
        *self.groups.borrow_mut() = groups;
        *self.overflow_keys.borrow_mut() = overflow.clone();

        // remove stale buttons
        let wanted: Vec<&str> = visible.iter().map(|g| g.key.as_str()).collect();
        let stale: Vec<String> = self.buttons.borrow().keys().filter(|k| !wanted.contains(&k.as_str())).cloned().collect();
        for k in stale {
            let b = self.buttons.borrow_mut().remove(&k);
            if let Some(b) = b {
                self.boxw.remove(&b.button);
            }
        }
        let mut prev: Option<gtk::Widget> = None;
        for g in &visible {
            let existing = self.buttons.borrow().get(&g.key).cloned();
            let btn = match existing {
                Some(b) => b,
                None => {
                    let b = self.make_button(&g.key);
                    self.boxw.append(&b.button);
                    util::flash_class(&b.button, "is-entering", 260);
                    self.buttons.borrow_mut().insert(g.key.clone(), b.clone());
                    b
                }
            };
            self.update_button(&btn, g);
            self.boxw.reorder_child_after(&btn.button, prev.as_ref());
            prev = Some(btn.button.clone().upcast());
        }
        if overflow.is_empty() {
            self.overflow_btn.set_visible(false);
        } else {
            if self.overflow_btn.parent().is_none() {
                self.boxw.append(&self.overflow_btn);
            }
            self.overflow_btn.set_visible(true);
            self.boxw.reorder_child_after(&self.overflow_btn, prev.as_ref());
        }
        // the window list follows its group
        let pk = self.preview_key.borrow().clone();
        if let Some(key) = pk {
            let g = self.group(&key).filter(|g| !g.windows.is_empty());
            let has_button = self.buttons.borrow().contains_key(&key);
            if let Some(g) = g.filter(|_| has_button) {
                if preview_sig(&g) != *self.preview_sig.borrow() {
                    self.fill_preview(&key);
                }
            } else {
                self.hide_preview();
            }
        }
        self.queue_layout();
        self.icon_rects_soon();
    }

    /// Tell GNOME where each window's button rests once the buttons have settled (300 ms covers the 260 ms
    /// entrance): the extension's windows.setIconRects sets every window's icon geometry, so minimizing goes into
    /// its button and restoring comes out of it, instead of GNOME's default top-left corner (taskbar.js
    /// iconRectsMessage, `git show 418ea594:vendor/ui/js/shell/taskbar.js`).
    fn icon_rects_soon(self: &Rc<Self>) {
        cancel(&self.icon_timer);
        let weak = Rc::downgrade(self);
        *self.icon_timer.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(a) = weak.upgrade() {
                *a.icon_timer.borrow_mut() = None;
                a.send_icon_rects();
            }
        }));
    }

    /// The rects in the panel window's coordinates, which are the primary monitor's logical pixels (the window
    /// covers it, panel/mod.rs); a group in the overflow uses the "…" button. Sent only when they changed.
    fn send_icon_rects(&self) {
        let Some(root) = self.strip.root().map(|r| r.upcast::<gtk::Widget>()) else { return };
        let ids = |key: &str| -> Vec<String> {
            self.groups.borrow().iter().find(|g| g.key == key).map(|g| g.windows.iter().map(id_of).filter(|id| !id.is_empty()).collect()).unwrap_or_default()
        };
        let rect = |widget: &gtk::Widget, ids: Vec<String>| -> Option<Value> {
            if ids.is_empty() || !widget.is_mapped() {
                return None;
            }
            let b = widget.compute_bounds(&root)?;
            (b.width() >= 1.0 && b.height() >= 1.0).then(|| {
                json!({"ids": ids, "x": b.x().round(), "y": b.y().round(), "w": b.width().round(), "h": b.height().round()})
            })
        };
        let mut rects: Vec<Value> = Vec::new();
        for (key, btn) in self.buttons.borrow().iter() {
            rects.extend(rect(btn.button.upcast_ref(), ids(key)));
        }
        let overflow: Vec<String> = self.overflow_keys.borrow().iter().flat_map(|k| ids(k)).collect();
        rects.extend(rect(self.overflow_btn.upcast_ref(), overflow));
        rects.sort_by(|a, b| a["x"].as_f64().unwrap_or(0.0).total_cmp(&b["x"].as_f64().unwrap_or(0.0)));
        let msg = match self.role {
            Role::Main => json!({"layer": "shell", "hidden": false, "rects": rects}),
            // in the coordinates of its own window (the strip is all of it), with its monitor
            Role::Secondary(n) => json!({"layer": "shell", "hidden": false, "monitor": n, "rects": rects}),
        };
        let key = msg.to_string();
        if *self.icon_key.borrow() == key {
            return;
        }
        *self.icon_key.borrow_mut() = key;
        self.shell.gnome.send("windows.setIconRects", msg);
    }

    pub fn queue_layout(self: &Rc<Self>) {
        if self.layout_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(a) = weak.upgrade() {
                a.layout_queued.set(false);
                a.layout();
            }
        });
    }

    /// How many buttons fit between the left edge and the tray; large groups can move away from the screen's centre.
    /// The tray and the group's fixed part (Start, search, Task View) are measured, so a tray that just changed
    /// counts before GTK has allocated it (its last allocation lagged, and the cap with it until an unrelated
    /// render). Fewer buttons the moment they no longer fit; more only when they would fit next to the widest tray
    /// of the last 30 s, so an icon that comes, goes or turns passive every few seconds on a full bar does not move
    /// the whole group 44 px each time.
    fn layout(self: &Rc<Self>) {
        let width = self.strip.width();
        if width <= 0 {
            return;
        }
        let natural = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).1;
        let tray_w = self.tray.borrow().as_ref().map(natural).unwrap_or(0);
        let fixed = self
            .group_box
            .borrow()
            .as_ref()
            .map(|g| natural(g) - g.margin_start() - g.margin_end() - natural(self.boxw.upcast_ref()))
            .unwrap_or(0)
            .max(0);
        let widest = self.tray_widest(tray_w);
        let old = self.max_apps.get();
        let monitor_width = self.monitor_size.get().0;
        let cap = next_cap(old, fits(width, monitor_width, tray_w, fixed), fits(width, monitor_width, widest, fixed));
        let n = self.groups.borrow().len();
        self.max_apps.set(cap);
        if cap != old && (n > cap || old < n) {
            self.render();
        } else {
            self.icon_rects_soon();
        }
    }

    /// The widest the tray has been in the last TRAY_MEMORY, `now` (its width at this moment) included. While an
    /// earlier width is wider, a layout is due when it runs out, so the room comes back by itself and not at the
    /// next unrelated render.
    fn tray_widest(self: &Rc<Self>, now: i32) -> i32 {
        let at = Instant::now();
        let last = self.tray_last.replace(now);
        let mut seen = self.tray_seen.borrow_mut();
        if last != now && last > 0 {
            seen.push_back((at, last));
        }
        while seen.front().is_some_and(|(t, _)| at.duration_since(*t) >= TRAY_MEMORY) {
            seen.pop_front();
        }
        let widest = seen.iter().map(|(_, w)| *w).max().unwrap_or(0).max(now);
        let due = seen.iter().filter(|(_, w)| *w > now).map(|(t, _)| *t + TRAY_MEMORY).min();
        drop(seen);
        cancel(&self.tray_timer);
        if let Some(due) = due {
            let wait = due.saturating_duration_since(at) + Duration::from_millis(50);
            let weak = Rc::downgrade(self);
            *self.tray_timer.borrow_mut() = Some(glib::timeout_add_local_once(wait, move || {
                if let Some(a) = weak.upgrade() {
                    *a.tray_timer.borrow_mut() = None;
                    a.layout();
                }
            }));
        }
        widest
    }

    fn make_button(self: &Rc<Self>, key: &str) -> Rc<AppButton> {
        let button = super::edge::button();
        button.add_css_class("w11-tb-btn");
        button.add_css_class("w11-tb-app");
        button.add_css_class("w11-tb-hit");
        button.set_widget_name(&format!("{}-app-{key}", self.prefix));
        let overlay = gtk::Overlay::new();
        let image = gtk::Image::new();
        image.add_css_class("w11-tb-ico");
        image.set_pixel_size(24);
        image.set_halign(gtk::Align::Center);
        image.set_valign(gtk::Align::Center);
        overlay.set_child(Some(&image));
        let ind = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        ind.add_css_class("w11-tb-ind");
        ind.set_halign(gtk::Align::Center);
        ind.set_valign(gtk::Align::End);
        ind.set_can_target(false);
        overlay.add_overlay(&ind);
        button.set_child(Some(&overlay));

        let me = Rc::downgrade(self);
        let (k, weak) = (key.to_owned(), me.clone());
        button.connect_clicked(move |_| {
            if let Some(a) = weak.upgrade() {
                let shift = a.shift.replace(false);
                a.activate(&k, shift);
            }
        });
        // Shift+click: a new instance (the state of the press)
        let press = gtk::GestureClick::new();
        press.set_button(gdk::BUTTON_PRIMARY);
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = me.clone();
        press.connect_pressed(move |g, _, _, _| {
            crate::start::dismiss();
            if let Some(host) = crate::core::shell().flyouts.borrow().clone().filter(|h| h.current().is_some()) {
                host.close();
            }
            let shift = g.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
            if let Some(a) = weak.upgrade() {
                a.shift.set(shift);
            }
        });
        button.add_controller(press);
        // middle click: a new instance
        let middle = gtk::GestureClick::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        let (k, weak) = (key.to_owned(), me.clone());
        middle.connect_released(move |g, _, _, _| {
            crate::start::dismiss();
            if let Some(host) = crate::core::shell().flyouts.borrow().clone().filter(|h| h.current().is_some()) {
                host.close();
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(a) = weak.upgrade()
                && let Some(id) = a.group(&k).and_then(|g| g.app_id)
            {
                a.launch(&id);
            }
        });
        button.add_controller(middle);
        // right click: the jump list
        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let (k, weak) = (key.to_owned(), me.clone());
        right.connect_pressed(move |g, _, _, _| {
            crate::start::dismiss();
            if let Some(host) = crate::core::shell().flyouts.borrow().clone().filter(|h| h.current().is_some()) {
                host.close();
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(a) = weak.upgrade() {
                a.open_jump_list(&k);
            }
        });
        button.add_controller(right);
        // hover: the window list
        let motion = gtk::EventControllerMotion::new();
        let (k, weak) = (key.to_owned(), me.clone());
        motion.connect_enter(move |_, _, _| {
            if let Some(a) = weak.upgrade() {
                a.schedule_preview(&k);
            }
        });
        let weak = me.clone();
        motion.connect_leave(move |_| {
            if let Some(a) = weak.upgrade() {
                a.schedule_preview_hide();
            }
        });
        button.add_controller(motion);
        // file drag hover: spring-open / raise the app or its multi-window switcher so files can be dropped into it
        let (k_can, w_can) = (key.to_owned(), me.clone());
        let w_leave = me.clone();
        let (k_fire, w_fire) = (key.to_owned(), me.clone());
        add_drop_spring(
            &button,
            DROP_OPEN_DELAY,
            move || {
                w_can.upgrade().is_some_and(|a| {
                    a.drag.borrow().is_none()
                        && a.group(&k_can)
                            .is_some_and(|g| drop_action(g.windows.len(), g.app_id.is_some()) != DropAction::None)
                })
            },
            move || {
                if let Some(a) = w_leave.upgrade()
                    && a.preview.borrow().is_some()
                    && !a.preview_sticky.get()
                {
                    a.schedule_preview_hide();
                }
            },
            move || {
                if let Some(a) = w_fire.upgrade() {
                    a.spring_open(&k_fire);
                }
            },
        );
        // drag: reorder
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (k, weak) = (key.to_owned(), me.clone());
        drag.connect_drag_begin(move |g, x, y| {
            let Some(w) = g.widget() else { return };
            if let Some(a) = weak.upgrade() {
                let start_x = w
                    .compute_point(&a.boxw, &gtk::graphene::Point::new(x as f32, y as f32))
                    .map(|p| p.x() as f64)
                    .unwrap_or(x);
                *a.drag.borrow_mut() = Some(Drag { key: k.clone(), start_x, active: false });
            }
        });
        let weak = me.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            if let Some(a) = weak.upgrade() {
                a.drag_update(g, dx, dy);
            }
        });
        drag.connect_drag_end(move |_, _, _| {
            if let Some(a) = me.upgrade() {
                a.drag_end();
            }
        });
        button.add_controller(drag);

        Rc::new(AppButton { button, image })
    }

    fn update_button(&self, btn: &AppButton, g: &Group) {
        util::set_icon(&self.shell, &btn.image, &g.icon, 24, true);
        let running = !g.windows.is_empty();
        let focused = g.windows.iter().any(is_focused);
        util::set_class(&btn.button, "is-running", running);
        util::set_class(&btn.button, "is-focused", focused);
        util::set_class(&btn.button, "is-multi", g.windows.len() > 1);
        util::set_class(&btn.button, "is-pinned", g.pinned);
        if running {
            let n = g.windows.len();
            let count = if n == 1 {
                self.shell.t("1 venster", "1 window")
            } else {
                self.shell.t(&format!("{n} vensters"), &format!("{n} windows"))
            };
            let label = self.shell.t(&format!("{}, {count} geopend", g.name), &format!("{}, {count} open", g.name));
            btn.button.set_tooltip_text(Some(&label));
            // the window list takes the tooltip's place
            btn.button.set_has_tooltip(false);
        } else {
            btn.button.set_tooltip_text(Some(&g.name));
        }
    }

    /* ----------------------------------------------------------- actions */

    pub fn launch(self: &Rc<Self>, id: &str) {
        if let Some(own) = own_app(id) {
            util::open_app(&self.shell, own);
        } else {
            let id2 = id.to_owned();
            let name = self.cat.app(id).map(|a| s(&a, "name")).unwrap_or_else(|| id.to_owned());
            self.shell.call("apps.launch", json!({"id": id2}), move |r| {
                if let Err(e) = r {
                    eprintln!("winp-shell: {name} kon niet worden gestart: {e}");
                }
            });
        }
        if let Some(b) = self.buttons.borrow().get(id) {
            util::flash_class(&b.image, "is-bounce", 740);
        }
    }

    /// Focus or minimize in the shared window list too, so every taskbar shows it at once.
    fn focus(self: &Rc<Self>, w: &Value) {
        let id = id_of(w);
        for x in self.cat.windows.borrow_mut().iter_mut() {
            let me = id_of(x) == id;
            x["focused"] = Value::Bool(me);
            if me {
                x["minimized"] = Value::Bool(false);
            }
        }
        self.shell.gnome.send("windows.focus", json!({"id": id}));
        render_all();
    }

    fn minimize(self: &Rc<Self>, w: &Value) {
        let id = id_of(w);
        for x in self.cat.windows.borrow_mut().iter_mut() {
            if id_of(x) == id {
                x["minimized"] = Value::Bool(true);
                x["focused"] = Value::Bool(false);
            }
        }
        self.shell.gnome.send("windows.minimize", json!({"id": id}));
        render_all();
    }

    fn close_window(&self, w: &Value) {
        self.shell.gnome.send("windows.close", json!({"id": id_of(w)}));
    }

    fn activate(self: &Rc<Self>, key: &str, shift: bool) {
        let Some(g) = self.group(key) else { return };
        if g.windows.is_empty() {
            self.hide_preview();
            if let Some(id) = &g.app_id {
                self.launch(id);
            }
            return;
        }
        if shift && let Some(id) = &g.app_id {
            self.launch(id);
            return;
        }
        if g.windows.len() == 1 {
            self.hide_preview();
            let w = &g.windows[0];
            if is_focused(w) { self.minimize(w) } else { self.focus(w) }
            return;
        }
        // several windows: the window list
        let open_here = self.preview_key.borrow().as_deref() == Some(key);
        if open_here && self.preview_sticky.get() {
            self.hide_preview();
            return;
        }
        let just_closed = {
            let c = self.preview_closed.borrow();
            c.0 == key && c.1.is_some_and(|t| t.elapsed() < Duration::from_millis(350))
        };
        if just_closed {
            return; // the press that closed the list (autohide) was this click
        }
        self.show_preview(key, true);
    }

    /// Win+number: as a click (start the app, show its window, minimise it when it has the focus), but with several
    /// windows the keyboard steps to the next one instead of opening the window list, as Windows does.
    fn activate_from_keyboard(self: &Rc<Self>, key: &str) {
        let Some(g) = self.group(key) else { return };
        if g.windows.len() < 2 {
            self.activate(key, false);
            return;
        }
        self.hide_preview();
        let next = g.windows.iter().position(is_focused).map_or(0, |i| (i + 1) % g.windows.len());
        self.focus(&g.windows[next]);
    }

    /// Spring-load target when dragging files over an app's taskbar button.
    fn spring_open(self: &Rc<Self>, key: &str) {
        if self.drag.borrow().is_some() {
            return;
        }
        let Some(g) = self.group(key) else { return };
        match drop_action(g.windows.len(), g.app_id.is_some()) {
            DropAction::Launch => {
                self.hide_preview();
                if let Some(id) = &g.app_id {
                    self.launch(id);
                }
            }
            DropAction::FocusSingle => {
                self.hide_preview();
                self.focus(&g.windows[0]);
            }
            DropAction::ShowPreview => {
                self.show_preview(key, false);
            }
            DropAction::None => {}
        }
    }

    fn open_jump_list(self: &Rc<Self>, key: &str) {
        let Some(g) = self.group(key) else { return };
        self.hide_preview();
        if let Role::Secondary(_) = self.role {
            // a taskbar of another monitor has no flyout host: the same menu as a popover above its button
            let x = self.buttons.borrow().get(key).map(|b| util::center_x(&b.button, &self.strip));
            let Some(x) = x else { return };
            let menu = crate::flyouts::menus::jump_list_popover(&self.shell, &self.strip, g.app_id.clone(), g.windows.clone(), x);
            if let Some(menu) = menu {
                self.hold_previews(&menu);
            }
            return;
        }
        let x = self.buttons.borrow().get(key).map(|b| util::window_point(&b.button, b.button.width() as f64 / 2.0, 0.0).0);
        let Some(x) = x else { return };
        crate::flyouts::menus::jump_list(&self.shell, g.app_id.clone(), g.windows.clone(), x);
    }

    /// A menu of a taskbar of another monitor is open as a popover (a jump list, the taskbar's own menu): no window
    /// list opens over it until it closes, as the main taskbar's open flyout keeps them away.
    pub fn hold_previews(&self, menu: &gtk::Popover) {
        self.menu_open.set(true);
        let open = self.menu_open.clone();
        menu.connect_closed(move |_| open.set(false));
    }

    fn open_overflow(self: &Rc<Self>, anchor: &gtk::Button) {
        self.hide_preview();
        let keys = self.overflow_keys.borrow().clone();
        let popover = gtk::Popover::new();
        popover.add_css_class("w11-tb-menu");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        list.add_css_class("w11-tb-overflow-list");
        for k in keys {
            let Some(g) = self.group(&k) else { continue };
            let row = gtk::Button::new();
            row.add_css_class("w11-tb-menu-item");
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let image = gtk::Image::new();
            util::set_icon(&self.shell, &image, &g.icon, 16, true);
            line.append(&image);
            let label = if g.windows.is_empty() { g.name.clone() } else { format!("{} ({})", g.name, g.windows.len()) };
            let l = gtk::Label::new(Some(&label));
            l.set_xalign(0.0);
            line.append(&l);
            row.set_child(Some(&line));
            let p = popover.downgrade();
            let weak = Rc::downgrade(self);
            row.connect_clicked(move |_| {
                if let Some(p) = p.upgrade() {
                    p.popdown();
                }
                if let Some(a) = weak.upgrade() {
                    a.activate(&k, false);
                }
            });
            list.append(&row);
        }
        popover.set_child(Some(&list));
        let x = util::center_x(anchor, &self.strip);
        util::show_popover(&self.strip, &popover, x);
    }

    /* ---------------------------------------------------------- dragging */

    fn drag_update(self: &Rc<Self>, gesture: &gtk::GestureDrag, dx: f64, dy: f64) {
        let (key, start_x, active) = match self.drag.borrow().as_ref() {
            Some(d) => (d.key.clone(), d.start_x, d.active),
            None => return,
        };
        if !active {
            if dx.abs() < 6.0 && dy.abs() < 6.0 {
                return;
            }
            if let Some(d) = self.drag.borrow_mut().as_mut() {
                d.active = true;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            self.hide_preview();
            if let Some(b) = self.buttons.borrow().get(&key) {
                b.button.add_css_class("is-dragging");
            }
        }
        let Some(me) = self.buttons.borrow().get(&key).map(|b| b.button.clone()) else { return };
        let x = start_x + dx;
        let others: Vec<gtk::Button> = self.ordered_buttons().into_iter().filter(|b| b != &me).collect();
        let mut index = others.len();
        for (i, b) in others.iter().enumerate() {
            if let Some(r) = b.compute_bounds(&self.boxw)
                && x < (r.x() + r.width() / 2.0) as f64
            {
                index = i;
                break;
            }
        }
        let current = self.ordered_buttons().iter().position(|b| b == &me).unwrap_or(0);
        if index != current {
            let after = if index == 0 { None } else { others.get(index - 1).cloned() };
            self.boxw.reorder_child_after(&me, after.as_ref());
        }
    }

    fn ordered_buttons(&self) -> Vec<gtk::Button> {
        let map = self.buttons.borrow();
        let mut out = Vec::new();
        let mut child = self.boxw.first_child();
        while let Some(c) = child {
            if let Ok(b) = c.clone().downcast::<gtk::Button>()
                && map.values().any(|x| x.button == b)
            {
                out.push(b);
            }
            child = c.next_sibling();
        }
        out
    }

    fn drag_end(self: &Rc<Self>) {
        let Some(d) = self.drag.borrow_mut().take() else { return };
        if !d.active {
            return;
        }
        if let Some(b) = self.buttons.borrow().get(&d.key) {
            b.button.remove_css_class("is-dragging");
        }
        let keys: Vec<String> = {
            let map = self.buttons.borrow();
            self.ordered_buttons()
                .iter()
                .filter_map(|b| map.iter().find(|(_, x)| &x.button == b).map(|(k, _)| k.clone()))
                .collect()
        };
        let pinned_of = |k: &String| self.group(k).is_some_and(|g| g.pinned);
        let pins = self.cat.pins();
        let visible_pinned: Vec<String> = keys.iter().filter(|k| pinned_of(k)).cloned().collect();
        let hidden_pinned: Vec<String> = pins.iter().filter(|k| !visible_pinned.contains(k)).cloned().collect();
        let next: Vec<String> = visible_pinned.into_iter().chain(hidden_pinned).collect();
        {
            let mut order = self.running_order.borrow_mut();
            let unpinned: Vec<String> = keys.iter().filter(|k| !pinned_of(k)).cloned().collect();
            let rest: Vec<String> = order.iter().filter(|k| !keys.contains(k)).cloned().collect();
            *order = unpinned.into_iter().chain(rest).collect();
        }
        if next != pins { self.cat.set_pins(next) } else { self.render() }
    }

    /* ------------------------------------------------------ window list */

    fn schedule_preview(self: &Rc<Self>, key: &str) {
        cancel(&self.hide_timer);
        if self.drag.borrow().as_ref().is_some_and(|d| d.active) {
            return;
        }
        if self.shell.flyouts.borrow().as_ref().is_some_and(|f| f.current().is_some()) || self.menu_open.get() {
            return;
        }
        let has_windows = self.group(key).is_some_and(|g| !g.windows.is_empty());
        if !has_windows {
            if self.preview.borrow().is_some() && !self.preview_sticky.get() {
                self.hide_preview();
            }
            return;
        }
        if self.preview_key.borrow().as_deref() == Some(key) {
            return;
        }
        cancel(&self.show_timer);
        let delay = if self.preview.borrow().is_some() { 60 } else { PREVIEW_DELAY };
        let (k, weak) = (key.to_owned(), Rc::downgrade(self));
        *self.show_timer.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(delay), move || {
            if let Some(a) = weak.upgrade() {
                *a.show_timer.borrow_mut() = None;
                let sticky = a.preview_sticky.get();
                a.show_preview(&k, sticky);
            }
        }));
    }

    fn schedule_preview_hide(self: &Rc<Self>) {
        cancel(&self.show_timer);
        cancel(&self.hide_timer);
        if self.preview.borrow().is_none() {
            return;
        }
        let ms = if self.preview_sticky.get() { 900 } else { 380 };
        let weak = Rc::downgrade(self);
        *self.hide_timer.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let Some(a) = weak.upgrade() {
                *a.hide_timer.borrow_mut() = None;
                a.hide_preview();
            }
        }));
    }

    fn show_preview(self: &Rc<Self>, key: &str, sticky: bool) {
        let Some(g) = self.group(key) else { return };
        if g.windows.is_empty() {
            return;
        }
        let Some(btn) = self.buttons.borrow().get(key).map(|b| b.button.clone()) else { return };
        cancel(&self.show_timer);
        cancel(&self.hide_timer);
        // a hover list that becomes sticky is opened again with autohide (a click elsewhere closes it)
        let existing = self.preview.borrow().clone();
        let popover = match existing {
            Some(p) if p.is_autohide() == sticky => p,
            other => {
                if let Some(p) = other {
                    p.popdown();
                }
                let p = gtk::Popover::new();
                p.add_css_class("w11-tb-preview");
                p.set_autohide(sticky);
                p.set_has_arrow(false);
                p.set_position(gtk::PositionType::Top);
                p.set_offset(0, -8);
                p.set_parent(&self.strip);
                util::keep_taskbar_visible(&p);
                let weak = p.downgrade();
                let owner = Rc::downgrade(self);
                p.connect_closed(move |p| {
                    if let Some(a) = owner.upgrade() {
                        let is_current = a.preview.borrow().as_ref().is_some_and(|x| x == p);
                        if is_current {
                            let key = a.preview_key.borrow_mut().take().unwrap_or_default();
                            *a.preview_closed.borrow_mut() = (key, Some(Instant::now()));
                            *a.preview.borrow_mut() = None;
                            a.preview_sticky.set(false);
                            a.clear_preview_clones();
                        }
                    }
                    let weak = weak.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(p) = weak.upgrade() {
                            p.unparent();
                        }
                    });
                });
                *self.preview.borrow_mut() = Some(p.clone());
                p
            }
        };
        *self.preview_key.borrow_mut() = Some(key.to_owned());
        self.preview_sticky.set(sticky);
        self.fill_preview(key);
        self.fetch_preview_thumbs(&g);
        if let Some(r) = util::bounds(&btn, &self.strip) {
            popover.set_pointing_to(Some(&gdk::Rectangle::new(r.x(), 0, r.width(), 1)));
        }
        if !popover.is_visible() {
            popover.popup();
        }
        self.schedule_preview_clones();
    }

    fn clear_preview_clones(&self) {
        self.preview_clone_seq.set(self.preview_clone_seq.get().wrapping_add(1));
        self.preview_slots.borrow_mut().clear();
        self.preview_cloned.borrow_mut().clear();
        if !self.preview_clones_sent.borrow().is_empty() {
            self.preview_clones_sent.borrow_mut().clear();
            self.shell.gnome.send("windows.clones", json!({"surface": "taskbar", "slots": []}));
        }
    }

    fn schedule_preview_clones(self: &Rc<Self>) {
        let Some(popover) = self.preview.borrow().clone() else { return };
        let seq = self.preview_clone_seq.get().wrapping_add(1);
        self.preview_clone_seq.set(seq);
        let weak = Rc::downgrade(self);
        let attempts = Cell::new(0u8);
        popover.add_tick_callback(move |p, _| {
            let Some(a) = weak.upgrade() else { return glib::ControlFlow::Break };
            if a.preview_clone_seq.get() != seq || a.preview.borrow().as_ref() != Some(p) {
                return glib::ControlFlow::Break;
            }
            if !p.is_visible() || p.width() <= 0 || p.height() <= 0 {
                let n = attempts.get().saturating_add(1);
                attempts.set(n);
                return if n < 15 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
            }
            let ready = a.preview_slots.borrow().iter().all(|(_, frame, _)| {
                frame.width() > 0
                    && frame.height() > 0
                    && frame
                        .compute_bounds(p)
                        .is_some_and(|b| b.width() >= 16.0 && b.height() >= 12.0)
            });
            if !ready {
                let n = attempts.get().saturating_add(1);
                attempts.set(n);
                return if n < 15 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
            }
            a.send_preview_clones(p, 0);
            glib::ControlFlow::Break
        });
    }

    fn send_preview_clones(self: &Rc<Self>, popover: &gtk::Popover, attempt: u8) {
        let pw = popover.width() as f32;
        let ph = popover.height() as f32;
        if pw <= 0.0 || ph <= 0.0 {
            return;
        }
        let mut slots = Vec::new();
        for (wid, frame, _) in self.preview_slots.borrow().iter() {
            if let Some(b) = frame.compute_bounds(popover)
                && b.width() >= 16.0
                && b.height() >= 12.0
                && b.x() >= -1.0
                && b.x() + b.width() <= pw + 1.0
            {
                let inset = 1.0_f32;
                slots.push(json!({
                    "id": wid,
                    "x": b.x() + inset,
                    "y": b.y() + inset,
                    "w": (b.width() - inset * 2.0).max(1.0),
                    "h": (b.height() - inset * 2.0).max(1.0),
                }));
            }
        }
        if !self.preview_slots.borrow().is_empty() && slots.is_empty() {
            return;
        }
        let has_slots = !slots.is_empty();
        let monitor = match self.role {
            Role::Main => json!("main"),
            Role::Secondary(m) => json!(m),
        };
        let payload = json!({
            "surface": "taskbar",
            "monitor": monitor,
            "size": {"w": pw, "h": ph},
            "slots": slots,
        });
        let sig = payload.to_string();
        if *self.preview_clones_sent.borrow() == sig {
            return;
        }
        let seq = self.preview_clone_seq.get();
        let weak = Rc::downgrade(self);
        let pop_weak = popover.downgrade();
        self.shell.gnome.call_async("windows.clones", &payload, move |res| {
            let Some(a) = weak.upgrade() else { return };
            if a.preview_clone_seq.get() != seq {
                return;
            }
            let Ok(v) = res else { return };
            let cloned: HashSet<String> = v
                .get("cloned")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            if has_slots && cloned.is_empty() && attempt < 10 {
                if let Some(p) = pop_weak.upgrade() {
                    let retry_weak = Rc::downgrade(&a);
                    let retry_pop = p.downgrade();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(45), move || {
                        let (Some(a), Some(p)) = (retry_weak.upgrade(), retry_pop.upgrade()) else {
                            return;
                        };
                        if a.preview_clone_seq.get() == seq
                            && a.preview.borrow().as_ref() == Some(&p)
                            && p.is_visible()
                        {
                            a.send_preview_clones(&p, attempt + 1);
                        }
                    });
                }
                return;
            }
            *a.preview_clones_sent.borrow_mut() = sig;
            *a.preview_cloned.borrow_mut() = cloned.clone();
            for (wid, _, fallback) in a.preview_slots.borrow().iter() {
                fallback.set_visible(!cloned.contains(wid));
            }
        });
    }

    fn fetch_preview_thumbs(self: &Rc<Self>, g: &Group) {
        let ids: Vec<String> = g.windows.iter().map(id_of).filter(|id| !id.is_empty()).collect();
        if ids.is_empty() {
            return;
        }
        let seq = self.preview_thumb_req.get().wrapping_add(1);
        self.preview_thumb_req.set(seq);
        let key = g.key.clone();
        let weak = Rc::downgrade(self);
        self.shell.gnome.call_async(
            "windows.thumbnails",
            &json!({"ids": ids, "width": 320, "height": 192}),
            move |res| {
                let Some(a) = weak.upgrade() else { return };
                let Ok(v) = res else { return };
                let Some(map) = v.get("thumbnails").and_then(Value::as_object) else { return };
                let mut changed = false;
                {
                    let mut cache = a.preview_thumbs.borrow_mut();
                    for (id, entry) in map {
                        let tseq = entry["seq"].as_u64().unwrap_or(0);
                        if cache.get(id).is_some_and(|(old_seq, _)| *old_seq == tseq) {
                            continue;
                        }
                        let Some(path) = entry["path"].as_str() else { continue };
                        if let Ok(tex) = gdk::Texture::from_filename(path) {
                            cache.insert(id.clone(), (tseq, tex));
                            changed = true;
                        }
                    }
                }
                if changed
                    && a.preview_thumb_req.get() == seq
                    && a.preview.borrow().is_some()
                    && a.preview_key.borrow().as_deref() == Some(key.as_str())
                {
                    a.fill_preview(&key);
                }
            },
        );
    }

    fn fill_preview(self: &Rc<Self>, key: &str) {
        let Some(g) = self.group(key) else { return };
        let Some(popover) = self.preview.borrow().clone() else { return };
        *self.preview_sig.borrow_mut() = preview_sig(&g);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.add_css_class("w11-tb-pv");
        let cards = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        cards.add_css_class("w11-tb-pv-cards");
        let close_text = self.shell.t("Sluiten", "Close");
        let thumbs = self.preview_thumbs.borrow();
        let cloned = self.preview_cloned.borrow();
        let mut new_slots = Vec::new();
        for w in &g.windows {
            let wid = id_of(w);
            let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
            card.add_css_class("w11-tb-pv-card");
            card.add_css_class("w11-tb-pv-item");
            card.set_widget_name(&format!("{}-pv-{}", self.prefix, wid));
            if is_focused(w) {
                card.add_css_class("is-current");
            }
            if w["minimized"] == true {
                card.add_css_class("is-minimized");
            }
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            head.add_css_class("w11-tb-pv-head");
            let icon = gtk::Image::new();
            util::set_icon(&self.shell, &icon, &g.icon, 16, true);
            head.append(&icon);
            let raw = s(w, "title");
            let mut title = clean_title(&raw, &g.name);
            if title.is_empty() {
                title = g.name.clone();
            }
            let label = gtk::Label::new(Some(&title));
            label.add_css_class("w11-tb-pv-title");
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(22);
            if !raw.is_empty() {
                label.set_tooltip_text(Some(&raw));
            }
            head.append(&label);
            let close = gtk::Button::new();
            close.add_css_class("w11-tb-pv-close");
            close.set_child(Some(&crate::icons::glyph("close", 12)));
            close.set_tooltip_text(Some(&close_text));
            close.set_focus_on_click(false);
            let (win, weak) = (w.clone(), Rc::downgrade(self));
            close.connect_clicked(move |b| {
                let mut cur = b.parent();
                while let Some(w) = cur {
                    if w.has_css_class("w11-tb-pv-item") {
                        w.add_css_class("is-closing");
                        break;
                    }
                    cur = w.parent();
                }
                if let Some(a) = weak.upgrade() {
                    a.close_window(&win);
                }
            });
            head.append(&close);
            card.append(&head);

            let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
            frame.add_css_class("w11-tb-pv-thumb");
            frame.set_halign(gtk::Align::Fill);
            frame.set_valign(gtk::Align::Fill);
            frame.set_overflow(gtk::Overflow::Hidden);
            // Keep the fallback texture out of size negotiation so hiding it for Clutter.Clone never shifts the popover.
            let overlay = gtk::Overlay::new();
            overlay.set_overflow(gtk::Overflow::Hidden);
            overlay.set_halign(gtk::Align::Fill);
            overlay.set_valign(gtk::Align::Fill);
            let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
            spacer.set_size_request(196, 110);
            overlay.set_child(Some(&spacer));
            let fallback: gtk::Widget = if let Some((_, tex)) = thumbs.get(&wid) {
                let pic = gtk::Picture::for_paintable(tex);
                pic.add_css_class("w11-tb-pv-pic");
                pic.set_content_fit(gtk::ContentFit::Contain);
                pic.set_can_shrink(true);
                pic.set_halign(gtk::Align::Fill);
                pic.set_valign(gtk::Align::Fill);
                pic.upcast()
            } else {
                let empty = gtk::Image::new();
                empty.add_css_class("w11-tb-pv-empty");
                util::set_icon(&self.shell, &empty, &g.icon, 40, true);
                empty.set_halign(gtk::Align::Center);
                empty.set_valign(gtk::Align::Center);
                empty.upcast()
            };
            fallback.set_visible(!cloned.contains(&wid));
            overlay.add_overlay(&fallback);
            frame.append(&overlay);
            new_slots.push((wid.clone(), frame.clone(), fallback));
            card.append(&frame);

            let click = gtk::GestureClick::new();
            click.set_button(0);
            let (win, weak) = (w.clone(), Rc::downgrade(self));
            let close_w = close.clone();
            click.connect_released(move |g, _, x, y| {
                let Some(card) = g.widget() else { return };
                if let Some(hit) = card.pick(x, y, gtk::PickFlags::DEFAULT)
                    && (hit == close_w.clone().upcast::<gtk::Widget>() || hit.is_ancestor(&close_w))
                {
                    return;
                }
                let Some(a) = weak.upgrade() else { return };
                match g.current_button() {
                    gdk::BUTTON_MIDDLE => a.close_window(&win),
                    gdk::BUTTON_PRIMARY => {
                        a.hide_preview();
                        a.focus(&win);
                    }
                    _ => {}
                }
            });
            card.add_controller(click);
            let (win_drop, w_drop) = (w.clone(), Rc::downgrade(self));
            add_drop_spring(
                &card,
                DROP_OPEN_DELAY,
                || true,
                || {},
                move || {
                    if let Some(a) = w_drop.upgrade() {
                        a.hide_preview();
                        a.focus(&win_drop);
                    }
                },
            );
            cards.append(&card);
        }
        drop(thumbs);
        drop(cloned);
        *self.preview_slots.borrow_mut() = new_slots;
        if g.windows.len() > 4 {
            let scroller = gtk::ScrolledWindow::new();
            scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
            scroller.set_propagate_natural_width(true);
            scroller.set_propagate_natural_height(true);
            scroller.set_max_content_width(880);
            scroller.set_child(Some(&cards));
            let weak = Rc::downgrade(self);
            scroller.hadjustment().connect_value_changed(move |_| {
                if let Some(a) = weak.upgrade() {
                    a.schedule_preview_clones();
                }
            });
            content.append(&scroller);
        } else {
            content.append(&cards);
        }
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_enter(move |_, _, _| {
            if let Some(a) = weak.upgrade() {
                cancel(&a.hide_timer);
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(a) = weak.upgrade() {
                a.schedule_preview_hide();
            }
        });
        content.add_controller(motion);
        let drop_motion = gtk::DropControllerMotion::new();
        let weak = Rc::downgrade(self);
        drop_motion.connect_enter(move |_, _, _| {
            if let Some(a) = weak.upgrade() {
                cancel(&a.hide_timer);
            }
        });
        let weak = Rc::downgrade(self);
        drop_motion.connect_leave(move |_| {
            if let Some(a) = weak.upgrade() {
                a.schedule_preview_hide();
            }
        });
        content.add_controller(drop_motion);
        popover.set_child(Some(&content));
        self.schedule_preview_clones();
    }

    pub fn hide_preview(&self) {
        cancel(&self.show_timer);
        cancel(&self.hide_timer);
        self.clear_preview_clones();
        let p = self.preview.borrow_mut().take();
        *self.preview_key.borrow_mut() = None;
        self.preview_sticky.set(false);
        if let Some(p) = p {
            p.popdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tray_icon_that_comes_and_goes_keeps_the_cap() {
        // A tray icon crossing the app capacity boundary must not make the group oscillate.
        let fixed = 92;
        let (narrow, wide) = (fits(1456, 1456, 322, fixed), fits(1456, 1456, 354, fixed));
        assert!(narrow > wide);
        let mut cap = next_cap(usize::MAX, wide, wide);
        assert_eq!(cap, wide);
        for _ in 0..6 {
            // passive: room for more, but the wide tray of the last 30 s still counts
            cap = next_cap(cap, narrow, wide);
            assert_eq!(cap, wide);
            cap = next_cap(cap, wide, wide);
            assert_eq!(cap, wide);
        }
        // 30 s narrow: the room comes back; wider again: fewer at once
        cap = next_cap(cap, narrow, narrow);
        assert_eq!(cap, narrow);
        assert_eq!(next_cap(cap, wide, wide), wide);
    }

    #[test]
    fn app_capacity_uses_the_space_beside_the_only_tray() {
        // A logical 1440 px monitor with a wide system tray still has room for many app buttons.
        assert_eq!(fits(1440, 1440, 354, 92), 22);
        // Search and the task view reduce the app capacity only by their own width.
        assert_eq!(fits(1440, 1440, 354, 224), 19);
        // A second monitor has no system tray, so it gets almost the entire strip.
        assert_eq!(fits(900, 900, 0, 0), 20);
        // Leave at least one overflow control reachable on a very narrow strip.
        assert_eq!(fits(320, 320, 400, 92), 1);
    }

    #[test]
    fn capacity_stays_inside_the_monitor_when_the_search_box_expands() {
        assert_eq!(fits(1540, 1440, 354, 374), fits(1440, 1440, 354, 374));
        assert_eq!(fits(1000, 1440, 354, 374), fits(1000, 1000, 354, 374));
        assert_eq!(fits(1440, 900, 0, 0), 20);
    }

    #[test]
    fn each_taskbar_shows_the_windows_of_its_monitor_by_the_windows_setting() {
        let (main, m1, m2) = (Role::Main, Role::Secondary(1), Role::Secondary(2));
        // one monitor, or no taskbar of another monitor ("Show my taskbar on all displays" off): everything, as before
        for mode in [Mode::All, Mode::MainAndWindow, Mode::Window] {
            for monitor in [None, Some(0), Some(1)] {
                assert!(shows(main, mode, 0, &[], monitor));
            }
        }
        // "Taskbar where window is open" (the default)
        let strips = [1, 2];
        assert!(shows(main, Mode::Window, 0, &strips, Some(0)));
        assert!(!shows(main, Mode::Window, 0, &strips, Some(1)));
        assert!(shows(m1, Mode::Window, 0, &strips, Some(1)));
        assert!(!shows(m1, Mode::Window, 0, &strips, Some(0)));
        assert!(!shows(m2, Mode::Window, 0, &strips, Some(1)));
        // a monitor without a taskbar of its own (not made yet) and an unknown monitor: the main taskbar
        assert!(shows(main, Mode::Window, 0, &[1], Some(2)));
        assert!(shows(main, Mode::Window, 0, &strips, None));
        assert!(!shows(m1, Mode::Window, 0, &strips, None));
        // "Main taskbar and taskbar where window is open"
        assert!(shows(main, Mode::MainAndWindow, 0, &strips, Some(1)));
        assert!(shows(m1, Mode::MainAndWindow, 0, &strips, Some(1)));
        assert!(!shows(m1, Mode::MainAndWindow, 0, &strips, Some(0)));
        // "All taskbars"
        for role in [main, m1, m2] {
            for monitor in [None, Some(0), Some(1), Some(2)] {
                assert!(shows(role, Mode::All, 0, &strips, monitor));
            }
        }
        // another primary: the main taskbar is there
        assert!(shows(main, Mode::Window, 1, &[0], Some(1)));
        assert!(!shows(main, Mode::Window, 1, &[0], Some(0)));
        // the pins: the main taskbar, and every taskbar with "All taskbars"
        assert!(shows_pins(main, Mode::Window) && shows_pins(main, Mode::MainAndWindow));
        assert!(!shows_pins(m1, Mode::Window) && !shows_pins(m1, Mode::MainAndWindow));
        assert!(shows_pins(m1, Mode::All));
    }

    #[test]
    fn visibility_tracks_each_hyprland_output_independently() {
        let other = serde_json::json!({"workspace":10,"onActiveOutputWorkspace":true});
        assert!(shows_on_desktop(&other, Some(0)));
        let away = serde_json::json!({"workspace":2,"onActiveOutputWorkspace":false});
        assert!(!shows_on_desktop(&away, Some(0)));
        assert!(shows_on_desktop(&away, None));
    }

    #[test]
    fn the_taskbar_shows_the_windows_of_the_desktop_in_use_unless_all_desktops_is_chosen() {
        let win = |id: &str, workspace: i64, focused: bool, pinned: bool| {
            json!({"id": id, "workspace": workspace, "focused": focused, "minimized": false, "pinned": pinned})
        };
        // windows 1 on desktop 0, 2 (focused) and 4 on desktop 1, 3 on every desktop
        let list = vec![win("1", 0, false, false), win("2", 1, true, false), win("3", -1, false, true), win("4", 1, false, false)];
        let shown = |active: Option<i64>| list.iter().filter(|w| shows_on_desktop(w, active)).map(id_of).collect::<Vec<_>>();
        let off = json!(false);
        // the extension's activeWorkspace wins over the focus
        let d = taskbar_desktop(&off, &list, Some(0), &[]);
        assert_eq!(d, Some(0));
        assert_eq!(shown(d), ["1", "3"]);
        // without it, the focused window's desktop
        let d = taskbar_desktop(&off, &list, None, &[]);
        assert_eq!(d, Some(1));
        assert_eq!(shown(d), ["2", "3", "4"]);
        // nothing focused (the taskbar has the focus): the most recently used window's desktop; a window on every
        // desktop says nothing
        let mut none_focused = list.clone();
        for w in none_focused.iter_mut() {
            w["focused"] = json!(false);
        }
        assert_eq!(taskbar_desktop(&off, &none_focused, None, &["3".into(), "1".into()]), Some(0));
        // nothing to go by: every window
        let d = taskbar_desktop(&off, &none_focused, None, &[]);
        assert_eq!(d, None);
        assert_eq!(shown(d), ["1", "2", "3", "4"]);
        // a missing setting is Windows' default (only the desktop in use)
        assert_eq!(taskbar_desktop(&Value::Null, &list, Some(1), &[]), Some(1));
        // "Op alle bureaubladen": every window, whatever the extension says
        let on = json!(true);
        assert_eq!(taskbar_desktop(&on, &list, Some(0), &[]), None);
        assert_eq!(shown(taskbar_desktop(&on, &list, Some(0), &[])), ["1", "2", "3", "4"]);
        // a minimized window on desktop 0 belongs to desktop 0; a window without a desktop shows everywhere
        assert!(shows_on_desktop(&json!({"id": "5", "workspace": 0, "minimized": true}), Some(0)));
        assert!(!shows_on_desktop(&json!({"id": "5", "workspace": 0, "minimized": true}), Some(1)));
        assert!(shows_on_desktop(&json!({"id": "6"}), Some(1)));
    }

    #[test]
    fn the_window_list_carries_the_active_desktop_when_the_extension_reports_it() {
        let (w, a) = window_list(&json!({"supported": true, "windows": [{"id": "1"}], "activeWorkspace": 2}));
        assert_eq!((w.len(), a), (1, Some(2)));
        let (w, a) = window_list(&json!({"supported": true, "windows": [{"id": "1"}, {"id": "2"}]}));
        assert_eq!((w.len(), a), (2, None));
        let (w, a) = window_list(&json!([{"id": "1"}]));
        assert_eq!((w.len(), a), (1, None));
        assert_eq!(window_list(&Value::Null), (Vec::new(), None));
    }

    #[test]
    fn other_room_changes_apply_at_once() {
        // a smaller search box or a wider screen: more buttons now, whatever the tray did before
        assert_eq!(next_cap(8, 12, 11), 11);
        assert_eq!(next_cap(8, 8, 8), 8);
        assert_eq!(fits(320, 320, 400, 92), 1);
    }

    #[test]
    fn drop_hover_opens_launches_or_shows_preview_by_window_count() {
        assert_eq!(drop_action(0, true), DropAction::Launch);
        assert_eq!(drop_action(0, false), DropAction::None);
        assert_eq!(drop_action(1, true), DropAction::FocusSingle);
        assert_eq!(drop_action(1, false), DropAction::FocusSingle);
        assert_eq!(drop_action(2, true), DropAction::ShowPreview);
        assert_eq!(drop_action(3, false), DropAction::ShowPreview);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DropAction {
    Launch,
    FocusSingle,
    ShowPreview,
    None,
}

fn drop_action(window_count: usize, has_app_id: bool) -> DropAction {
    match window_count {
        0 if has_app_id => DropAction::Launch,
        0 => DropAction::None,
        1 => DropAction::FocusSingle,
        _ => DropAction::ShowPreview,
    }
}

/// Attach a timed drag-hover spring-load controller with visual `.is-drop-hover` feedback.
fn add_drop_spring(
    widget: &impl IsA<gtk::Widget>,
    delay_ms: u64,
    can_enter: impl Fn() -> bool + 'static,
    on_leave: impl Fn() + 'static,
    on_fire: impl Fn() + 'static,
) {
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let motion = gtk::DropControllerMotion::new();
    let t_enter = timer.clone();
    let w_enter = widget.as_ref().downgrade();
    let fire: Rc<dyn Fn()> = Rc::new(on_fire);
    motion.connect_enter(move |_, _, _| {
        if !can_enter() {
            return;
        }
        if let Some(w) = w_enter.upgrade() {
            w.add_css_class("is-drop-hover");
        }
        cancel(&t_enter);
        let slot = t_enter.clone();
        let w_done = w_enter.clone();
        let fire = fire.clone();
        *t_enter.borrow_mut() = Some(glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
            *slot.borrow_mut() = None;
            if let Some(w) = w_done.upgrade() {
                w.remove_css_class("is-drop-hover");
            }
            fire();
        }));
    });
    let w_leave = widget.as_ref().downgrade();
    motion.connect_leave(move |_| {
        cancel(&timer);
        if let Some(w) = w_leave.upgrade() {
            w.remove_css_class("is-drop-hover");
        }
        on_leave();
    });
    widget.add_controller(motion);
}
