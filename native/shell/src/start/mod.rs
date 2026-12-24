//! Native Start (startmenu.js and search.js in GTK): 642 px wide and up to 726 px tall, with the application ID
//! io.github.win11shell.Start, so the extension positions it above the taskbar and blurs it (nativeBackdrop
//! kind "start", the page's 90 % tint). The process owns io.github.win11shell.Start on the session bus with the
//! actions the extension activates over org.gtk.Actions (start-toggle, start-dismiss, start-quit) and
//! org.freedesktop.Application.Activate (panel.toggleStart of a resident Start).
//!
//! Contents: the search box (typing turns Start into the search view in place), Vastgemaakt (6 x 3 pages, dots,
//! wheel paging, drag to reorder), Alle apps (letter headers and the letter grid), Aanbevolen (recent files and new
//! apps, Meer) and the footer with the user menu, folder shortcuts and the power menu. It hides on focus loss, Esc
//! and every launch.
mod alles;
pub mod data;
pub mod menu;
pub mod search;
mod web;

use crate::core::Shell;
use data::{App, FileItem, RecItem, RecKind, User};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use menu::{Anchor, Item, MenuLayer};
use search::clear;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

const PATH: &str = "/io/github/win11shell/Start";
const MAX_HEIGHT: i32 = 726;
pub(crate) const GAP: i32 = 12;
pub(crate) const BOTTOM_MARGIN: i32 = crate::panel::BAR + GAP;

// GDK reports logical pixels. A bottom-anchored layer with exclusive zone -1
// uses the entire output, so leave room for the taskbar and both gaps here.
fn start_height(logical_height: i32) -> i32 {
    if logical_height <= 0 {
        return MAX_HEIGHT; // Monitor geometry is not available yet.
    }
    (logical_height - BOTTOM_MARGIN - GAP).clamp(1, MAX_HEIGHT)
}

const COLS: usize = 6;
const TILE_W: i32 = 96;
const TILE_H: i32 = 96;
const LETTERS: &str = "&#ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Two wrapped caption lines, a fixed 32px icon and the existing padding/spacing.
fn pinned_tile_height(text_scale: f64) -> i32 {
    TILE_H + ((text_scale.clamp(0.5, 3.0) - 1.0).max(0.0) * 40.0).ceil() as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Home,
    All,
    Rec,
    Search,
}

#[cfg(test)]
mod query_tests {
    use super::{BOTTOM_MARGIN, View, pinned_tile_height, query_view, start_height, top_search_mode};
    use serde_json::json;

    #[test]
    fn start_height_fits_logical_monitor_above_taskbar() {
        assert_eq!(BOTTOM_MARGIN, 60);
        for (physical, scale, expected) in [
            (720, 1.0, 648), (1440, 2.0, 648), (1080, 1.5, 648), (768, 1.0, 696),
            (1200, 2.0, 528), (798, 1.0, 726), (1080, 1.0, 726), (2160, 2.0, 726),
        ] {
            let logical = (f64::from(physical) / scale).round() as i32;
            let height = start_height(logical);
            assert_eq!(height, expected);
            assert!(logical - BOTTOM_MARGIN - height >= 12);
        }
        assert_eq!(start_height(0), 726);
        assert_eq!(start_height(64), 1);
    }

    #[test]
    fn pinned_rows_fit_two_scaled_label_lines_without_changing_the_six_columns() {
        for scale in [0.5, 1.0, 1.5, 2.0, 3.0] {
            // 32px icon + 8px gap + 15px top padding + borders + two 12px lines.
            let footprint = 57.0 + 2.0 * (15.0_f64 * scale).ceil();
            assert!(f64::from(pinned_tile_height(scale)) >= footprint);
        }
        assert_eq!(pinned_tile_height(1.0), 96);
        assert_eq!(pinned_tile_height(2.0), 136);
    }

    #[test]
    fn taskbar_search_keeps_its_dedicated_view_with_an_empty_or_cleared_query() {
        for current in [View::Home, View::All, View::Rec, View::Search] {
            for query in ["", " ", "calculator"] {
                assert_eq!(query_view(true, query, current), View::Search);
            }
        }
    }

    #[test]
    fn normal_start_type_to_search_and_clear_keep_the_original_home_navigation() {
        for current in [View::Home, View::All, View::Rec, View::Search] {
            assert_eq!(query_view(false, "calculator", current), View::Search);
        }
        assert_eq!(query_view(false, "", View::Search), View::Home);
        assert_eq!(query_view(false, " ", View::Search), View::Home);
        for current in [View::Home, View::All, View::Rec] {
            assert_eq!(query_view(false, "", current), current);
        }
    }

    #[test]
    fn start_hides_its_own_search_bar_when_the_taskbar_shows_one() {
        for mode in [json!(null), json!("box"), json!("iconLabel"), json!("label")] {
            assert!(!top_search_mode(&mode), "mode {mode} should hide Start's search bar");
        }
        for mode in [json!(false), json!("hidden"), json!("icon")] {
            assert!(top_search_mode(&mode), "mode {mode} should keep Start's search bar");
        }
    }
}

/// Show the Start window's own search bar only when the taskbar does not render one (icon-only or hidden).
fn top_search_mode(setting: &Value) -> bool {
    match setting {
        Value::Bool(false) => true,
        Value::String(s) => matches!(s.as_str(), "hidden" | "icon"),
        _ => false,
    }
}

impl View {
    fn name(self) -> &'static str {
        match self {
            View::Home => "home",
            View::All => "all",
            View::Rec => "rec",
            View::Search => "search",
        }
    }
}

/// Taskbar Search stays a search view when empty; clearing a type-to-search query returns to Start.
fn query_view(dedicated: bool, query: &str, current: View) -> View {
    if dedicated || !query.trim().is_empty() {
        View::Search
    } else if current == View::Search {
        View::Home
    } else {
        current
    }
}

type Texts = Vec<Box<dyn Fn(&Shell)>>;

pub struct Start {
    shell: Rc<Shell>,
    window: gtk::Window,
    panel: gtk::Box,
    top: gtk::Box,
    pub menu: Rc<MenuLayer>,
    text: gtk::Text,
    clear_btn: gtk::Button,
    stack: gtk::Stack,
    view: Cell<View>,
    dedicated_search: Cell<bool>,
    taskbar_search: Cell<bool>,
    syncing_query: Cell<bool>,
    texts: Texts,
    lang: RefCell<String>,
    // home
    pin_grid: gtk::Grid,
    dots: gtk::Box,
    pinned_area: gtk::Overlay,
    page: Cell<usize>,
    rec_grid: gtk::Grid,
    more_btn: gtk::Button,
    // all apps
    all_list: gtk::Box,
    all_scroll: gtk::ScrolledWindow,
    letters: gtk::Grid,
    all_heads: RefCell<Vec<(char, gtk::Button)>>,
    all_dirty: Cell<bool>,
    // recommended "Meer"
    recmore_grid: gtk::Grid,
    search: Rc<search::Search>,
    // footer
    footer: gtk::Box,
    user_btn: gtk::Button,
    foot_right: gtk::Box,
    power_btn: gtk::Button,
    // data
    apps: RefCell<Vec<App>>,
    browser: RefCell<Option<String>>,
    rec_items: RefCell<Vec<RecItem>>,
    user: RefCell<User>,
    apps_seq: Cell<u64>,
    apps_timer: RefCell<Option<glib::SourceId>>,
    // lifecycle
    open: Cell<bool>,
    epoch: Cell<u64>,
    focus_generation: Cell<u64>,
    focused: Cell<bool>,
    pending_search_focus: Cell<bool>,
    focus_hide_at: Cell<Option<Instant>>,
    glass_known: Cell<bool>,
    /// The extension moves Start (window and glass together) as it opens and closes (its state's startMotion):
    /// the panel does not rise or drop itself then, so the two never part (Robin, 17-12: "start hapert").
    shell_motion: Cell<bool>,
    /// On Hyprland the compositor animates unmapped layer fadeouts (CLayerFadeout), so hiding immediately starts
    /// the 167 ms drop without a dead wait first.
    shell_close_immediate: Cell<bool>,
    wheel_at: Cell<Option<Instant>>,
    // a setting Start shows changed while it was open: the footer renders when it opens next (the pins and the
    // recommendations render on every open)
    stale: Cell<bool>,
}

thread_local! {
    static START: RefCell<Option<Rc<Start>>> = const { RefCell::new(None) };
    static BUS: RefCell<Option<gio::OwnerId>> = const { RefCell::new(None) };
}

pub(crate) fn get() -> Option<Rc<Start>> {
    START.with(|s| s.borrow().clone())
}

pub fn install(shell: &Rc<Shell>) {
    let start = Start::build(shell);
    START.with(|s| *s.borrow_mut() = Some(start.clone()));
    start.connect();
    export_bus();
    crate::theme::refresh(shell);
    start.apply_surface();
    start.relabel();
    start.load_apps();
    start.load_user();
    start.configure_backdrop();
    start.sync_top_search();
    start.render_footer();

    shell.on("apps.changed", |_, _| {
        if let Some(s) = get() {
            s.load_apps_soon();
        }
    });
    shell.on("settings.changed", |_, data| {
        if let Some(s) = get() {
            s.on_settings(data);
        }
    });
    shell.on("nativeBackdrop.changed", |_, data| {
        if let Some(s) = get() {
            // the extension started anew (the backend's "reset", e.g. after the lock screen) and no longer knows
            // Start: register it again now, or at the next open when the extension is not back yet
            if data["reset"] == true {
                s.glass_known.set(false);
                if data["available"] == true {
                    s.configure_backdrop();
                    return;
                }
            }
            s.apply_backdrop(data);
        }
    });
    // Resident: the surface exists before the first open, so it opens at once.
    WidgetExt::realize(&start.window);
}

/// The taskbar's Start button (and the extension's panel.toggleStart through Activate): open or close Start.
pub fn toggle() {
    match get() {
        Some(s) => s.toggle(),
        None => crate::core::shell().gnome.send("panel.toggleStart", json!({})),
    }
}

/// The taskbar's search box or Win+S: focus the taskbar search pill if active, else open Start's own search box.
pub fn open_search(query: &str) {
    if get().is_some_and(|s| !s.top.is_visible()) && crate::panel::taskbar::focus_search_with(query) {
        return;
    }
    match get() {
        Some(s) => s.show(Some(query)),
        None => toggle(),
    }
}

/// The taskbar owns the text input; Start only mirrors the query and shows its results.
pub(crate) fn taskbar_search(query: &str) {
    show_taskbar_query(query, false);
}

/// A deliberate taskbar click/focus transfer may take the keyboard back from Start; query mirroring never does.
pub(crate) fn activate_taskbar_search(query: &str) {
    show_taskbar_query(query, true);
}

fn show_taskbar_query(query: &str, activate: bool) {
    if let Some(s) = get() {
        let entering = !s.taskbar_search.replace(true);
        if entering {
            s.shell.flyouts().close();
        }
        if entering || activate {
            crate::panel::taskbar::set_search_expanded(true);
            crate::panel::set_layer_keyboard(true);
            let _ = s.shell.gnome.call("panel.keyboard", &json!({"exclusive": true, "search": true}));
        }
        s.show_query(Some(query), true);
    }
}

pub(crate) fn dismiss_taskbar_search(restore_focus: bool) {
    if let Some(s) = get() && s.taskbar_search.get() {
        s.dismiss_with_restore(restore_focus);
    }
}

/// Navigation keys operate the same result selection while ordinary editing stays in GtkText on the panel.
pub(crate) fn taskbar_search_key(key: gdk::Key, state: gdk::ModifierType) -> bool {
    let Some(s) = get().filter(|s| s.open.get() && s.taskbar_search.get()) else { return false };
    if key == gdk::Key::Escape {
        s.dismiss_with_restore(true);
        return true;
    }
    if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
        s.enter();
        return true;
    }
    if key == gdk::Key::Tab && !state.contains(gdk::ModifierType::CONTROL_MASK) {
        // Tab is an explicit handoff into Start's result actions, not a background focus request.
        s.window.present();
    }
    s.search.handle_key(key, state, true)
}

/// The harness's view of Start's Web tab (dev.rs "start-web").
pub(crate) fn web_dev(v: &Value) -> Value {
    get().map_or_else(|| json!({"error": "no Start"}), |s| s.search.web_dev(v))
}

/// Close Start (a launch, a result, a menu action).
pub(crate) fn dismiss() {
    if let Some(s) = get() {
        s.dismiss();
    }
}

pub(crate) fn start_pins() -> Vec<String> {
    get().map(|s| s.pins()).unwrap_or_default()
}

pub(crate) fn pin_start(id: &str) {
    if let Some(s) = get() {
        let mut l: Vec<String> = s.pins().into_iter().filter(|x| x != id).collect();
        l.push(id.to_owned());
        data::set_start_pins(&s.shell, l);
    }
}

pub(crate) fn unpin_start(id: &str) {
    if let Some(s) = get() {
        data::set_start_pins(&s.shell, s.pins().into_iter().filter(|x| x != id).collect());
    }
}

/* ===================================================================== bus */

fn export_bus() {
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, f: fn()| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        group.add_action(&a);
    };
    add("start-toggle", toggle);
    add("start-close", || {
        if let Some(s) = get() && s.open.get() {
            s.dismiss();
        }
    });
    add("start-dismiss", || {
        if let Some(s) = get() {
            s.dismiss_after_focus_loss();
        }
    });
    add("start-search-dismiss", || {
        if let Some(s) = get() && s.taskbar_search.get() {
            // A delayed bridge request must not close a newer, valid taskbar search interaction.
            s.dismiss_after_focus_loss();
        }
    });
    // The extension stops Start when it is disabled: the menu goes, the shell (and the taskbar's process) stays.
    add("start-quit", || {
        if let Some(s) = get() {
            s.hide_now();
        }
    });
    let id = gio::bus_own_name(
        gio::BusType::Session,
        crate::START_ID,
        gio::BusNameOwnerFlags::REPLACE,
        move |conn, _| {
            if let Err(e) = conn.export_action_group(PATH, &group) {
                eprintln!("winp-shell: Start actions: {e}");
            }
            register_application(&conn, &group);
        },
        |_, _| {},
        |_, name| eprintln!("winp-shell: lost the bus name {name}"),
    );
    BUS.with(|b| *b.borrow_mut() = Some(id));
}

const APPLICATION_XML: &str = r#"<node>
  <interface name="org.freedesktop.Application">
    <method name="Activate"><arg type="a{sv}" name="platform_data" direction="in"/></method>
    <method name="Open"><arg type="as" name="uris" direction="in"/><arg type="s" name="hint" direction="in"/><arg type="a{sv}" name="platform_data" direction="in"/></method>
    <method name="ActivateAction"><arg type="s" name="action_name" direction="in"/><arg type="av" name="parameter" direction="in"/><arg type="a{sv}" name="platform_data" direction="in"/></method>
  </interface>
</node>"#;

/// org.freedesktop.Application at /io/github/win11shell/Start: the extension's _activateStart (Activate) toggles.
fn register_application(conn: &gio::DBusConnection, group: &gio::SimpleActionGroup) {
    let Ok(node) = gio::DBusNodeInfo::for_xml(APPLICATION_XML) else { return };
    let Some(iface) = node.lookup_interface("org.freedesktop.Application") else { return };
    let group = group.clone();
    let result = conn
        .register_object(PATH, &iface)
        .method_call(move |_, _, _, _, method, params, invocation| {
            let token = |i: usize| {
                let pd = params.try_child_value(i)?;
                glib::VariantDict::new(Some(&pd))
                    .lookup_value("activation-token", Some(glib::VariantTy::STRING))
                    .and_then(|v| v.str().map(str::to_owned))
            };
            match method {
                "Activate" | "Open" => {
                    if let Some(s) = get() {
                        if let Some(t) = token(if method == "Open" { 2 } else { 0 }) {
                            s.window.set_startup_id(&t);
                        }
                        s.toggle();
                    }
                }
                "ActivateAction" => {
                    if let Some(name) = params.try_child_value(0).and_then(|v| v.str().map(str::to_owned))
                        && let Some(action) = group.lookup_action(&name)
                    {
                        action.activate(None);
                    }
                }
                _ => {}
            }
            invocation.return_value(None);
        })
        .build();
    match result {
        Ok(id) => std::mem::forget(id),
        Err(e) => eprintln!("winp-shell: Start application object: {e}"),
    }
}

/* ================================================================ helpers */

fn tlabel(texts: &mut Texts, nl: &'static str, en: &'static str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(None);
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l.set_xalign(0.0);
    let c = l.clone();
    texts.push(Box::new(move |s| c.set_label(&s.t(nl, en))));
    l
}

/// A pill button ("Alle apps >", "< Terug").
fn pill(texts: &mut Texts, nl: &'static str, en: &'static str, glyph: &str, after: bool) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("w11-pillbtn");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = tlabel(texts, nl, en, "");
    if !after {
        b.add_css_class("is-back");
        row.append(&crate::icons::glyph(glyph, 12));
    }
    row.append(&l);
    if after {
        row.append(&crate::icons::glyph(glyph, 12));
    }
    b.set_child(Some(&row));
    b
}

fn head(texts: &mut Texts, nl: &'static str, en: &'static str, button: &gtk::Button) -> gtk::Box {
    let h = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    h.add_css_class("w11-start-head");
    let title = tlabel(texts, nl, en, "w11-start-title");
    title.set_hexpand(true);
    button.set_valign(gtk::Align::Center);
    h.append(&title);
    h.append(button);
    h
}

fn ellipsized(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l.set_xalign(0.0);
    l
}

/// Restart a CSS animation: switch between "<base>-a" and "<base>-b" (same keyframes, different names).
fn play(w: &impl IsA<gtk::Widget>, base: &str) {
    let (a, b) = (format!("{base}-a"), format!("{base}-b"));
    if w.has_css_class(&a) {
        w.remove_css_class(&a);
        w.add_css_class(&b);
    } else {
        w.remove_css_class(&b);
        w.add_css_class(&a);
    }
}

fn stop(w: &impl IsA<gtk::Widget>, base: &str) {
    w.remove_css_class(&format!("{base}-a"));
    w.remove_css_class(&format!("{base}-b"));
}

fn avatar(name: &str, image: Option<&str>, size: i32) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.add_css_class("w11-avatar");
    b.set_size_request(size, size);
    b.set_overflow(gtk::Overflow::Hidden);
    b.set_hexpand(false);
    b.set_vexpand(false);
    b.set_halign(gtk::Align::Center);
    b.set_valign(gtk::Align::Center);
    if let Some(path) = image.filter(|p| std::path::Path::new(p).is_file()) {
        let p = gtk::Picture::for_filename(path);
        p.set_content_fit(gtk::ContentFit::Cover);
        p.set_can_shrink(true);
        // A Picture's natural size follows the source photo; size_request is only a minimum.
        // Measure the empty fixed-size base, then cover-crop the photo into that allocation.
        let frame = gtk::Overlay::new();
        b.remove_css_class("w11-avatar");
        frame.add_css_class("w11-avatar");
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.set_halign(gtk::Align::Center);
        frame.set_valign(gtk::Align::Center);
        frame.set_hexpand(false);
        frame.set_vexpand(false);
        frame.set_child(Some(&b));
        frame.add_overlay(&p);
        frame.set_measure_overlay(&p, false);
        frame.set_clip_overlay(&p, true);
        return frame.upcast();
    }
    let initials: Vec<char> = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(|c| c.is_alphanumeric())
        .collect();
    if let Some(first) = initials.first() {
        let mut s: String = first.to_uppercase().collect();
        if initials.len() > 1
            && let Some(last) = initials.last()
        {
            s.extend(last.to_uppercase());
        }
        let l = gtk::Label::new(Some(&s));
        l.add_css_class("w11-avatar-initials");
        l.set_vexpand(true);
        b.append(&l);
    } else {
        let g = crate::icons::glyph("user", size / 2);
        g.set_vexpand(true);
        b.append(&g);
    }
    b.upcast()
}

fn folder_glyph(f: &str) -> Option<&'static str> {
    Some(match f {
        "settings" => "settings",
        "explorer" => "folder",
        "documents" => "document",
        "downloads" => "download",
        "music" => "music",
        "pictures" => "image",
        "videos" => "video",
        "personal" => "user",
        "home" => "home",
        _ => return None,
    })
}

fn folder_label(shell: &Shell, f: &str) -> String {
    let (nl, en) = match f {
        "settings" => ("Instellingen", "Settings"),
        "explorer" => ("Verkenner", "File Explorer"),
        "documents" => ("Documenten", "Documents"),
        "downloads" => ("Downloads", "Downloads"),
        "music" => ("Muziek", "Music"),
        "pictures" => ("Afbeeldingen", "Pictures"),
        "videos" => ("Video's", "Videos"),
        "network" => ("Netwerk", "Network"),
        _ => ("Persoonlijke map", "Personal folder"),
    };
    shell.t(nl, en)
}

fn on_right_click(w: &impl IsA<gtk::Widget>, f: impl Fn(&gtk::Widget, f64, f64) + 'static) {
    let click = gtk::GestureClick::new();
    click.set_button(3);
    let weak = w.as_ref().downgrade();
    click.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        if let Some(w) = weak.upgrade() {
            f(&w, x, y);
        }
    });
    w.add_controller(click);
}

/// Windows 11 opens Start above the Start button: centred over a centred taskbar, at the left edge over a
/// left-aligned one.
fn taskbar_left(shell: &Shell) -> bool {
    shell.setting("taskbar.alignment").as_str() == Some("left")
}

/* ================================================================== Start */

impl Start {
    fn build(shell: &Rc<Shell>) -> Rc<Start> {
        let mut texts: Texts = Vec::new();
        let start_mon = crate::panel::primary_monitor(shell);
        let window = gtk::Window::builder()
            .decorated(false)
            .resizable(false)
            .default_width(642)
            .default_height(start_mon.as_ref().map_or(MAX_HEIGHT, |m| start_height(m.geometry().height())))
            .title("Start")
            .hide_on_close(true)
            .build();
        window.set_application(Some(&shell.app));
        window.set_widget_name("start-window");
        window.add_css_class("w11-start-window");
        crate::wayland::set_app_id(&window, crate::START_ID);
        let weak_start = window.downgrade();
        shell.on("panel.geometry", move |_, data| {
            if let Some(w) = weak_start.upgrade()
                && let Some(mon) = crate::panel::monitor_for_geometry(data)
            {
                let height = start_height(mon.geometry().height());
                if w.default_height() != height {
                    w.set_default_height(height);
                    w.queue_resize();
                }
                crate::wayland::bind_monitor(&w, &mon);
            }
        });
        crate::wayland::init_layer(&window, crate::wayland::LayerRole::Start, start_mon.as_ref(), "win11-start");
        crate::wayland::set_start_left(&window, taskbar_left(shell));

        let root = gtk::Overlay::new();
        window.set_child(Some(&root));
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("w11-start");
        panel.set_overflow(gtk::Overflow::Hidden);
        root.set_child(Some(&panel));
        let menu = MenuLayer::new(&root);

        /* search box */
        let top = gtk::Box::new(gtk::Orientation::Vertical, 0);
        top.add_css_class("w11-start-top");
        let sbox = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        sbox.add_css_class("w11-sbox");
        let sicon = crate::icons::glyph("search", 16);
        sicon.add_css_class("w11-sbox-icon");
        sbox.append(&sicon);
        let text = gtk::Text::new();
        text.add_css_class("w11-sbox-input");
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.set_widget_name("start-search");
        let t2 = text.clone();
        texts.push(Box::new(move |s| {
            t2.set_placeholder_text(Some(&s.t(
                "Zoek naar apps, instellingen en documenten",
                "Search for apps, settings and documents",
            )))
        }));
        sbox.append(&text);
        let clear_btn = gtk::Button::new();
        clear_btn.add_css_class("w11-sbox-clear");
        clear_btn.set_child(Some(&crate::icons::glyph("close", 12)));
        clear_btn.set_focusable(false);
        clear_btn.set_visible(false);
        clear_btn.set_valign(gtk::Align::Center);
        clear_btn.set_widget_name("start-search-clear");
        let c2 = clear_btn.clone();
        texts.push(Box::new(move |s| c2.set_tooltip_text(Some(&s.t("Wissen", "Clear")))));
        sbox.append(&clear_btn);
        top.append(&sbox);
        let click = gtk::GestureClick::new();
        let t3 = text.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(t) = t3.upgrade() {
                t.grab_focus();
            }
        });
        sbox.add_controller(click);

        let stack = gtk::Stack::new();
        stack.add_css_class("w11-start-main");
        stack.set_vexpand(true);
        stack.set_transition_type(gtk::StackTransitionType::None);

        /* home */
        let home = gtk::Box::new(gtk::Orientation::Vertical, 0);
        home.add_css_class("w11-start-view");
        home.add_css_class("w11-start-home");
        let all_btn = pill(&mut texts, "Alle apps", "All apps", "chevron-right", true);
        all_btn.set_widget_name("start-all-apps");
        home.append(&head(&mut texts, "Vastgemaakt", "Pinned", &all_btn));
        let pin_grid = gtk::Grid::new();
        pin_grid.add_css_class("w11-pinned-page");
        pin_grid.set_halign(gtk::Align::Center);
        pin_grid.set_valign(gtk::Align::Start);
        let pinned_area = gtk::Overlay::new();
        pinned_area.set_widget_name("start-pinned-area");
        pinned_area.add_css_class("w11-pinned");
        pinned_area.set_child(Some(&pin_grid));
        pinned_area.set_overflow(gtk::Overflow::Hidden);
        let dots = gtk::Box::new(gtk::Orientation::Vertical, 2);
        dots.add_css_class("w11-dots");
        dots.set_halign(gtk::Align::End);
        dots.set_valign(gtk::Align::Center);
        dots.set_margin_end(10);
        pinned_area.add_overlay(&dots);
        home.append(&pinned_area);
        let rec_section = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rec_section.add_css_class("w11-start-rec");
        let more_btn = pill(&mut texts, "Meer", "More", "chevron-right", true);
        more_btn.set_widget_name("start-more");
        rec_section.append(&head(&mut texts, "Aanbevolen", "Recommended", &more_btn));
        let rec_grid = gtk::Grid::new();
        rec_grid.add_css_class("w11-rec-grid");
        rec_grid.set_column_homogeneous(true);
        rec_grid.set_column_spacing(16);
        rec_grid.set_row_spacing(4);
        rec_section.append(&rec_grid);
        home.append(&rec_section);
        // A short screen or larger text scrolls the home content, without growing the window.
        let home_clip = gtk::ScrolledWindow::new();
        home_clip.set_widget_name("start-home-scroll");
        home_clip.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        home_clip.set_child(Some(&home));
        stack.add_named(&home_clip, Some("home"));

        /* all apps */
        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.add_css_class("w11-start-view");
        all.add_css_class("w11-start-all");
        let all_back = pill(&mut texts, "Terug", "Back", "chevron-left", false);
        all_back.set_widget_name("start-all-back");
        all.append(&head(&mut texts, "Alle apps", "All apps", &all_back));
        let all_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        all_list.add_css_class("w11-allapps-list");
        let all_scroll = gtk::ScrolledWindow::new();
        all_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        all_scroll.set_child(Some(&all_list));
        all_scroll.add_css_class("w11-allapps");
        all_scroll.set_vexpand(true);
        let letters = gtk::Grid::new();
        letters.add_css_class("w11-letters");
        letters.set_halign(gtk::Align::Center);
        letters.set_valign(gtk::Align::Center);
        letters.set_column_spacing(4);
        letters.set_row_spacing(4);
        letters.set_visible(false);
        let wrap = gtk::Overlay::new();
        wrap.add_css_class("w11-allapps-wrap");
        wrap.set_vexpand(true);
        wrap.set_child(Some(&all_scroll));
        wrap.add_overlay(&letters);
        all.append(&wrap);
        stack.add_named(&all, Some("all"));

        /* recommended "Meer" */
        let recmore = gtk::Box::new(gtk::Orientation::Vertical, 0);
        recmore.add_css_class("w11-start-view");
        recmore.add_css_class("w11-start-recmore");
        let rm_back = pill(&mut texts, "Terug", "Back", "chevron-left", false);
        rm_back.set_widget_name("start-rec-back");
        recmore.append(&head(&mut texts, "Aanbevolen", "Recommended", &rm_back));
        let recmore_grid = gtk::Grid::new();
        recmore_grid.add_css_class("w11-rec-grid");
        recmore_grid.add_css_class("is-all");
        recmore_grid.set_column_homogeneous(true);
        recmore_grid.set_column_spacing(16);
        recmore_grid.set_row_spacing(4);
        recmore_grid.set_valign(gtk::Align::Start);
        let rm_scroll = gtk::ScrolledWindow::new();
        rm_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        rm_scroll.set_child(Some(&recmore_grid));
        rm_scroll.add_css_class("w11-recmore-scroll");
        rm_scroll.set_vexpand(true);
        recmore.append(&rm_scroll);
        stack.add_named(&recmore, Some("rec"));

        /* search */
        let search = search::Search::new(shell);
        stack.add_named(&search.root, Some("search"));

        /* footer */
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        footer.add_css_class("w11-start-footer");
        let user_btn = gtk::Button::new();
        user_btn.add_css_class("w11-start-user");
        user_btn.set_widget_name("start-user");
        user_btn.set_valign(gtk::Align::Center);
        footer.append(&user_btn);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        footer.append(&spacer);
        let foot_right = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        foot_right.add_css_class("w11-foot-right");
        foot_right.set_valign(gtk::Align::Center);
        footer.append(&foot_right);
        let power_btn = gtk::Button::new();
        power_btn.add_css_class("w11-footbtn");
        power_btn.set_widget_name("start-power");
        power_btn.set_child(Some(&crate::icons::glyph("power", 16)));
        let p2 = power_btn.clone();
        texts.push(Box::new(move |s| p2.set_tooltip_text(Some(&s.t("Aan/uit", "Power")))));

        // Only the middle grows: a vexpand child deep in the footer would otherwise split the spare height.
        top.set_vexpand(false);
        footer.set_vexpand(false);
        panel.append(&top);
        panel.append(&stack);
        panel.append(&footer);

        let start = Rc::new(Start {
            shell: shell.clone(),
            window,
            panel,
            top,
            menu,
            text,
            clear_btn,
            stack,
            view: Cell::new(View::Home),
            dedicated_search: Cell::new(false),
            taskbar_search: Cell::new(false),
            syncing_query: Cell::new(false),
            texts,
            lang: RefCell::new(shell.lang().to_owned()),
            pin_grid,
            dots,
            pinned_area,
            page: Cell::new(0),
            rec_grid,
            more_btn,
            all_list,
            all_scroll,
            letters,
            all_heads: RefCell::new(Vec::new()),
            all_dirty: Cell::new(true),
            recmore_grid,
            search,
            footer,
            user_btn,
            foot_right,
            power_btn,
            apps: RefCell::new(Vec::new()),
            browser: RefCell::new(None),
            rec_items: RefCell::new(Vec::new()),
            user: RefCell::new(User {
                name: glib::user_name().to_string_lossy().into_owned(),
                real_name: glib::real_name().to_string_lossy().into_owned(),
                avatar: None,
            }),
            apps_seq: Cell::new(0),
            apps_timer: RefCell::new(None),
            open: Cell::new(false),
            epoch: Cell::new(0),
            focus_generation: Cell::new(0),
            focused: Cell::new(false),
            pending_search_focus: Cell::new(false),
            focus_hide_at: Cell::new(None),
            glass_known: Cell::new(false),
            shell_motion: Cell::new(false),
            shell_close_immediate: Cell::new(false),
            wheel_at: Cell::new(None),
            stale: Cell::new(false),
        });
        // the buttons that need the Rc
        let w = Rc::downgrade(&start);
        all_btn.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.show_view(View::All, true);
            }
        });
        let w = Rc::downgrade(&start);
        start.more_btn.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.show_view(View::Rec, true);
            }
        });
        for b in [&all_back, &rm_back] {
            let w = Rc::downgrade(&start);
            b.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.show_view(View::Home, true);
                }
            });
        }
        start
    }

    fn connect(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.clear_btn.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.text.set_text("");
                s.text.grab_focus();
            }
        });
        let w = Rc::downgrade(self);
        self.text.connect_changed(move |_| {
            if let Some(s) = w.upgrade() {
                s.on_query();
            }
        });
        let w = Rc::downgrade(self);
        self.text.connect_activate(move |_| {
            if let Some(s) = w.upgrade() {
                s.enter();
            }
        });
        let w = Rc::downgrade(self);
        self.user_btn.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.user_menu();
            }
        });
        let w = Rc::downgrade(self);
        self.power_btn.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.power_menu();
            }
        });

        // keyboard: Esc, typing anywhere searches, the search view's arrows and Enter
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| match w.upgrade() {
            Some(s) => s.key(key, state),
            None => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);

        // focus loss closes (after a short check, as the WebKit host)
        let w = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |win| {
            let Some(s) = w.upgrade() else { return };
            if win.is_active() {
                s.focused.set(true);
                s.focus_search_when_ready();
            } else if s.focused.get() && s.open.get() {
                s.dismiss_after_focus_loss();
            }
        });
        let w = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(s) = w.upgrade() {
                s.dismiss_with_restore(true);
            }
            glib::Propagation::Stop
        });
        let w = Rc::downgrade(self);
        self.window.connect_map(move |win| {
            if let Some(s) = w.upgrade()
                && s.open.get()
            {
                if let Some(surface) = win.surface() {
                    surface.set_input_region(None);
                }
                s.focus_search_when_ready();
            }
        });

        // wheel paging over the pinned grid
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let w = Rc::downgrade(self);
        scroll.connect_scroll(move |c, _, dy| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            let threshold = if c.unit() == gdk::ScrollUnit::Surface { 4.0 } else { 0.01 };
            if dy.abs() < threshold {
                return glib::Propagation::Stop;
            }
            if s.wheel_at.get().is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
                return glib::Propagation::Stop;
            }
            s.wheel_at.set(Some(Instant::now()));
            let page = s.page.get();
            s.go_page(if dy > 0.0 { page + 1 } else { page.saturating_sub(1) }, false);
            glib::Propagation::Stop
        });
        self.pinned_area.add_controller(scroll);
    }

    /* -------------------------------------------------------- lifecycle */

    fn toggle(self: &Rc<Self>) {
        if self.open.get() {
            self.dismiss_with_restore(true);
            return;
        }
        // The click on the Start button that took the focus away (and so closed Start) must not reopen it.
        if self.focus_hide_at.get().is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
            return;
        }
        self.show(None);
    }

    fn show(self: &Rc<Self>, query: Option<&str>) {
        self.end_taskbar_search(false);
        self.show_query(query, false);
    }

    fn show_query(self: &Rc<Self>, query: Option<&str>, preserve_taskbar: bool) {
        let opening = !self.open.get();
        self.sync_top_search();
        // An explicit search activation also invalidates an older focus-loss close check.
        self.focus_generation.set(self.focus_generation.get() + 1);
        self.focus_hide_at.set(None);
        if opening {
            self.reset();
            self.open.set(true);
            self.epoch.set(self.epoch.get() + 1);
            self.focused.set(false);
            self.menu.close();
            if let Some(surface) = self.window.surface() {
                surface.set_input_region(None);
            }
            if !self.glass_known.get() {
                self.configure_backdrop();
            }
            self.page.set(0);
            self.render_pinned(0);
            self.load_recommended();
            if self.stale.replace(false) {
                self.render_footer();
            }
            stop(&self.panel, "w11-drop");
            if !self.shell_motion.get() {
                play(&self.panel, "w11-rise");
            }
            if self.top.is_visible() {
                play(&self.top, "w11-fadeup");
            }
            for w in [self.stack.upcast_ref::<gtk::Widget>(), self.footer.upcast_ref()] {
                play(w, "w11-fadeup");
            }
        }
        if let Some(q) = query {
            self.dedicated_search.set(true);
            self.menu.close();
            // GtkText emits changed during deletion as well as insertion. Never
            // mirror an intermediate empty query back into the active edit.
            if self.text.text() != q {
                self.syncing_query.set(true);
                self.text.set_text(q);
                self.syncing_query.set(false);
            }
            self.on_query();
        }
        self.pending_search_focus.set(!preserve_taskbar && self.top.is_visible());
        if preserve_taskbar {
            // Mapping the result surface must not request the keyboard on every keystroke.
            crate::wayland::set_keyboard_mode(&self.window, false, false);
            self.window.set_visible(true);
        } else {
            crate::wayland::set_keyboard_mode(&self.window, true, false);
            if self.top.is_visible() {
                self.text.grab_focus();
                self.text.set_position(-1);
            }
            self.window.present();
            self.focus_search_when_ready();
        }
        if opening {
            self.glass_after_paint();
        }
    }

    fn sync_top_search(&self) {
        let show = top_search_mode(&self.shell.setting("taskbar.search"));
        self.top.set_visible(show);
        if show {
            self.panel.remove_css_class("is-no-top-search");
        } else {
            self.panel.add_css_class("is-no-top-search");
        }
    }

    /// Complete only an explicit opening/activation request, after GTK has mapped and activated the window.
    /// Later focus notifications or result updates must not take focus away from another control.
    fn focus_search_when_ready(&self) {
        if self.pending_search_focus.get()
            && self.open.get()
            && self.window.is_mapped()
            && self.window.is_active()
            && self.top.is_visible()
            && self.text.grab_focus()
        {
            self.pending_search_focus.set(false);
            self.text.set_position(-1);
        }
    }

    fn dismiss(self: &Rc<Self>) {
        self.dismiss_with_restore(false);
    }

    fn end_taskbar_search(&self, restore_focus: bool) {
        if self.taskbar_search.replace(false) {
            crate::panel::taskbar::finish_search_input();
            crate::panel::set_layer_keyboard(false);
            self.shell.gnome.send("panel.keyboard", json!({"exclusive": false, "search": true, "restore": restore_focus}));
        }
    }

    fn dismiss_with_restore(self: &Rc<Self>, restore_focus: bool) {
        if !self.open.replace(false) {
            return;
        }
        self.end_taskbar_search(restore_focus);
        let epoch = self.epoch.get() + 1;
        self.epoch.set(epoch);
        self.pending_search_focus.set(false);
        self.menu.close();
        self.search.cancel_pending();
        self.hide_letters();
        // Clicks and keys belong to what the user chose while the glass slides down.
        if let Some(surface) = self.window.surface() {
            surface.set_input_region(Some(&gtk::cairo::Region::create()));
        }
        self.glass_phase("closing");
        stop(&self.panel, "w11-rise");
        if !self.shell_motion.get() {
            play(&self.panel, "w11-drop");
        }
        if self.shell_close_immediate.get() {
            self.window.set_visible(false);
            crate::wayland::set_keyboard_mode(&self.window, false, false);
            self.glass_phase("hidden");
            let w = Rc::downgrade(self);
            glib::timeout_add_local_once(Duration::from_millis(200), move || {
                if let Some(s) = w.upgrade()
                    && !s.open.get()
                    && s.epoch.get() == epoch
                {
                    s.reset();
                }
            });
            return;
        }
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(170), move || {
            if let Some(s) = w.upgrade()
                && !s.open.get()
                && s.epoch.get() == epoch
            {
                s.window.set_visible(false);
                crate::wayland::set_keyboard_mode(&s.window, false, false);
                s.glass_phase("hidden");
                s.reset();
            }
        });
    }

    fn hide_now(self: &Rc<Self>) {
        self.end_taskbar_search(false);
        self.open.set(false);
        self.pending_search_focus.set(false);
        self.epoch.set(self.epoch.get() + 1);
        self.menu.close();
        crate::wayland::set_keyboard_mode(&self.window, false, false);
        self.window.set_visible(false);
        self.glass_phase("hidden");
        self.reset();
    }

    /// After closing (startmenu.js onClose): empty box, home view, first page.
    fn reset(self: &Rc<Self>) {
        self.dedicated_search.set(false);
        self.pending_search_focus.set(false);
        self.text.set_text("");
        self.clear_btn.set_visible(false);
        self.search.reset();
        self.page.set(0);
        if self.view.get() != View::Home {
            self.show_view(View::Home, false);
        }
        // Start shown by the taskbar search maps in the search view, where GTK's initial focus lands on the
        // "All" tab. Back on Home that tab is unmapped but stayed the window's focus widget, and GTK sent every
        // key to it: the next Start took no letters, Tab or Esc until a click moved the focus. Without a focus
        // widget the keys reach the window's own controller (key) again.
        gtk::prelude::GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
    }

    fn dismiss_after_focus_loss(self: &Rc<Self>) {
        if !self.open.get() {
            return;
        }
        let epoch = self.epoch.get();
        let focus_generation = self.focus_generation.get();
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(120), move || {
            let Some(s) = w.upgrade() else { return };
            if !s.open.get() || s.epoch.get() != epoch || s.focus_generation.get() != focus_generation
                || !s.window.is_visible() || s.window.is_active()
            {
                return;
            }
            // GTK's focus can lag the compositor during a quick remap: ask the extension first.
            let info = s.shell.gnome.call("shell.info", &json!({})).unwrap_or(Value::Null);
            let focused = info["startFocused"] == true;
            let taskbar_focused = s.taskbar_search.get() && info["panelFocused"] == true && info["panelSearch"] == true;
            if !focused && !taskbar_focused {
                s.focus_hide_at.set(Some(Instant::now()));
                s.dismiss();
            }
        });
    }

    /* ---------------------------------------------------------- backdrop */

    /// The last hidden buffer can still be fully transparent after the close animation.
    /// Publish the glass only after GTK has painted and submitted this opening's new frame.
    fn glass_after_paint(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let epoch = self.epoch.get();
        self.window.add_tick_callback(move |_, clock| {
            let handler = Rc::new(RefCell::new(None));
            let once = handler.clone();
            let weak = weak.clone();
            *handler.borrow_mut() = Some(clock.connect_after_paint(move |clock| {
                if let Some(id) = once.borrow_mut().take() {
                    clock.disconnect(id);
                }
                if let Some(s) = weak.upgrade()
                    && s.open.get() && s.epoch.get() == epoch
                {
                    s.glass_phase("open");
                }
            }));
            glib::ControlFlow::Break
        });
        self.window.queue_draw();
    }

    /// Tell the extension where Start is (open after its first picture, closing, hidden); with shell motion also
    /// whether it moves Start now (not with reduce motion).
    fn glass_phase(&self, phase: &str) {
        let mut args = json!({"pid": std::process::id(), "phase": phase});
        if self.shell_motion.get() {
            args["motion"] = json!(!crate::theme::look().reduce_motion);
        }
        self.shell.gnome.send("nativeBackdrop.start", args);
    }

    fn configure_backdrop(&self) {
        let settings = self.shell.settings();
        let args = json!({
            "pid": std::process::id(), "kind": "start",
            "transparency": settings["theme"]["transparency"] != false,
            "highContrast": settings["accessibility"]["highContrast"] == true,
            "autoHide": settings["taskbar"]["autoHide"] == true,
            "layerShell": crate::wayland::layer_available(),
        });
        match self.shell.gnome.call("nativeBackdrop.configure", &args) {
            Ok(state) => {
                self.glass_known.set(true);
                self.apply_backdrop(&state);
            }
            Err(_) => self.panel.remove_css_class("w11-glass"),
        }
    }

    fn apply_backdrop(&self, state: &Value) {
        self.shell_motion.set(state["startMotion"] == true);
        self.shell_close_immediate.set(state["startCloseImmediate"] == true);
        let pid = std::process::id() as u64;
        let blur = state["available"] == true
            && state["windows"]
                .as_array()
                .is_some_and(|ws| ws.iter().any(|w| w["pid"].as_u64() == Some(pid) && w["kind"] == "start" && w["blur"] == true));
        let on = blur && self.shell.setting("theme.transparency") != false && self.shell.setting("accessibility.highContrast") != true;
        if on { self.panel.add_css_class("w11-glass") } else { self.panel.remove_css_class("w11-glass") }
    }

    /// "Accentkleur weergeven op Start en taakbalk" (dark mode only) and high contrast.
    fn apply_surface(&self) {
        let accent = self.shell.setting("theme.accentOnTaskbar") == true && self.shell.dark();
        if accent { self.panel.add_css_class("w11-accent-surface") } else { self.panel.remove_css_class("w11-accent-surface") }
        let hc = self.shell.setting("accessibility.highContrast") == true;
        if hc { self.panel.add_css_class("w11-hc") } else { self.panel.remove_css_class("w11-hc") }
    }

    /// A settings.changed (`data`, core::touches). Start renders only for what it shows: its own settings (pins,
    /// layout, folders, recommendations), the language and the look (theme icons, high contrast); a write of
    /// another key (the host's taskbar.tray.known for a new tray icon) leaves it alone. Never under the user's
    /// pointer while it is open: a change of the pins (their own pin, unpin or move) refreshes the pinned page in
    /// place, the rest waits for the next open.
    fn on_settings(self: &Rc<Self>, data: &Value) {
        let touches = |keys: &[&str]| crate::core::touches(data, keys);
        let lang = self.shell.lang().to_owned();
        let lang_changed = *self.lang.borrow() != lang;
        if lang_changed {
            *self.lang.borrow_mut() = lang;
            self.relabel();
            self.load_apps();
        }
        if touches(&["theme", "accessibility", "taskbar.search"]) {
            self.apply_surface();
            self.sync_top_search();
        }
        // a blocking call to the extension: only for what it is told
        if touches(&["theme.transparency", "accessibility.highContrast", "taskbar.autoHide"]) {
            self.configure_backdrop();
        }
        if lang_changed || touches(&["start", "theme", "accessibility"]) {
            self.all_dirty.set(true);
            if self.open.get() {
                if touches(&["start.pinned", "accessibility.textScale"]) {
                    self.render_pinned(0);
                }
                self.stale.set(true);
            } else {
                self.render_pinned(0);
                self.render_recommended();
                self.render_footer();
            }
        }
        if lang_changed || touches(&["theme", "notifications.dnd", "taskbar.alignment", "search"]) {
            self.search.refresh();
        }
        if touches(&["taskbar.alignment"]) {
            crate::wayland::set_start_left(&self.window, taskbar_left(&self.shell));
        }
    }

    fn relabel(&self) {
        for f in &self.texts {
            f(&self.shell);
        }
    }

    /* -------------------------------------------------------------- data */

    fn app(&self, id: &str) -> Option<App> {
        self.apps.borrow().iter().find(|a| a.id == id).cloned()
    }

    fn pins(&self) -> Vec<String> {
        data::start_pins(&self.shell, &self.apps.borrow(), self.browser.borrow().as_deref())
    }

    fn pinned_apps(&self) -> Vec<App> {
        let apps = self.apps.borrow();
        self.pins().iter().filter_map(|id| apps.iter().find(|a| &a.id == id).cloned()).collect()
    }

    fn load_apps_soon(self: &Rc<Self>) {
        if let Some(id) = self.apps_timer.borrow_mut().take() {
            id.remove();
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(400), move || {
            if let Some(s) = w.upgrade() {
                // The source has run: forget its id without removing it.
                if let Some(id) = s.apps_timer.borrow_mut().take() {
                    std::mem::forget(id);
                }
                s.load_apps();
            }
        });
        *self.apps_timer.borrow_mut() = Some(id);
    }

    fn load_apps(self: &Rc<Self>) {
        self.shell.backend.set_lang(self.shell.lang());
        let seq = self.apps_seq.get() + 1;
        self.apps_seq.set(seq);
        let w = Rc::downgrade(self);
        self.shell.call("apps.list", json!({}), move |result| {
            let Some(s) = w.upgrade() else { return };
            if s.apps_seq.get() != seq {
                return;
            }
            match result {
                Ok(v) => {
                    let list: Vec<App> = v.as_array().map(|a| a.iter().filter_map(App::from_json).collect()).unwrap_or_default();
                    s.search.set_apps(&list);
                    *s.apps.borrow_mut() = list;
                }
                Err(e) => eprintln!("winp-shell: apps.list: {e}"),
            }
            s.all_dirty.set(true);
            s.render_pinned(0);
            if s.view.get() == View::All {
                s.render_all();
            }
            if s.open.get() {
                s.load_recommended();
            }
            s.search.refresh();
        });
        let w = Rc::downgrade(self);
        self.shell.call("apps.defaults", json!({}), move |result| {
            let Some(s) = w.upgrade() else { return };
            let Ok(d) = result else { return };
            *s.browser.borrow_mut() = d["browser"]["id"].as_str().filter(|x| !x.is_empty()).map(str::to_owned);
            let ids: HashSet<String> = d
                .as_object()
                .map(|o| o.values().filter_map(|x| x["id"].as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            *s.search.default_ids.borrow_mut() = ids;
            s.render_pinned(0);
        });
    }

    fn load_user(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.shell.call("system.info", json!({}), move |result| {
            let Some(s) = w.upgrade() else { return };
            let Ok(info) = result else { return };
            let u = &info["user"];
            {
                let mut user = s.user.borrow_mut();
                if let Some(n) = u["name"].as_str().filter(|x| !x.is_empty()) {
                    user.name = n.to_owned();
                }
                if let Some(n) = u["realName"].as_str().filter(|x| !x.is_empty()) {
                    user.real_name = n.to_owned();
                }
                user.avatar = u["avatar"].as_str().filter(|x| !x.is_empty()).map(str::to_owned);
            }
            s.render_footer();
        });
    }

    fn load_recommended(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.shell.call("apps.recent", json!({"limit": 24}), move |result| {
            let Some(s) = w.upgrade() else { return };
            let files: Vec<FileItem> =
                result.ok().and_then(|v| v.as_array().map(|a| a.iter().filter_map(FileItem::from_json).collect())).unwrap_or_default();
            let since = data::now_ms() - 14 * 86_400_000;
            let mut fresh: Vec<App> = s.apps.borrow().iter().filter(|a| a.installed_at > since).cloned().collect();
            fresh.sort_by(|a, b| b.installed_at.cmp(&a.installed_at));
            let mut items: Vec<RecItem> = fresh
                .into_iter()
                .take(4)
                .map(|a| RecItem { key: format!("app:{}", a.id), title: a.name.clone(), time: a.installed_at, kind: RecKind::App(a) })
                .collect();
            items.extend(
                files
                    .into_iter()
                    .map(|f| RecItem { key: format!("file:{}", f.path), title: f.name.clone(), time: f.modified, kind: RecKind::File(f) }),
            );
            items.sort_by(|a, b| b.time.cmp(&a.time));
            *s.rec_items.borrow_mut() = items;
            s.render_recommended();
        });
    }

    /// start.layout: rows of pins and of recommendations; start.showRecommended. Every layout fits Start's 726 px
    /// at text scale 100 % without scrolling: a row of pins (96 px) takes more room than one of recommendations
    /// (54 px + 4), so "More pins" keeps one row of recommendations, as in Windows 11 and the picture of that
    /// layout in Settings (with two, Start scrolled by 32 px; Robin, 17-12).
    fn layout(&self) -> (usize, usize, bool) {
        let (pin, rec) = match self.shell.setting("start.layout").as_str() {
            Some("morePins" | "more-pins") => (4, 1),
            Some("moreRecommendations" | "more-recommendations") => (2, 4),
            _ => (3, 3),
        };
        (pin, rec, self.shell.setting("start.showRecommended") != false)
    }

    /* ------------------------------------------------------------ views */

    fn show_view(self: &Rc<Self>, next: View, animate: bool) {
        let prev = self.view.get();
        if next == prev {
            return;
        }
        self.view.set(next);
        self.hide_letters();
        self.menu.close();
        if next == View::All {
            if self.all_dirty.get() {
                self.render_all();
            }
            self.all_scroll.vadjustment().set_value(0.0);
        }
        self.footer.set_visible(next != View::Search);
        if next == View::Search { self.panel.add_css_class("is-searching") } else { self.panel.remove_css_class("is-searching") }
        self.stack.set_visible_child_name(next.name());
        if let Some(child) = self.stack.visible_child() {
            for base in ["w11-from-right", "w11-from-left", "w11-fade"] {
                stop(&child, base);
            }
            if animate {
                if next != View::Search && prev != View::Search {
                    play(&child, if next == View::Home { "w11-from-left" } else { "w11-from-right" });
                } else {
                    play(&child, "w11-fade");
                }
            }
        }
        if animate && next != View::Search && !self.text.has_focus() {
            let first = match next {
                View::All => self.all_list.first_child().and_then(|h| h.next_sibling()),
                View::Rec => self.recmore_grid.first_child(),
                _ => None,
            };
            if let Some(f) = first {
                f.grab_focus();
            }
        }
    }

    fn on_query(self: &Rc<Self>) {
        if self.syncing_query.get() { return; }
        let q = self.text.text().to_string();
        if self.taskbar_search.get() {
            crate::panel::taskbar::mirror_search_query(&q);
        }
        self.clear_btn.set_visible(!q.is_empty());
        let next = query_view(self.dedicated_search.get(), &q, self.view.get());
        if next != self.view.get() {
            self.show_view(next, true);
        }
        if next == View::Search {
            self.search.set_query(&q);
        } else {
            self.search.set_query("");
        }
    }

    fn enter(self: &Rc<Self>) {
        if self.text.text().trim().is_empty() {
            return;
        }
        if self.view.get() != View::Search {
            self.on_query();
        }
        self.search.activate();
    }

    fn key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let in_text = focus.as_ref().is_some_and(|f| f == self.text.upcast_ref::<gtk::Widget>());
        if key == gdk::Key::Escape {
            if self.menu.close() {
                return Stop;
            }
            if self.hide_letters() {
                if let Some((_, h)) = self.all_heads.borrow().first() {
                    h.grab_focus();
                }
                return Stop;
            }
            self.dismiss_with_restore(true);
            return Stop;
        }
        if self.menu.is_open() {
            return Proceed;
        }
        let in_search = focus.as_ref().is_some_and(|f| f.is_ancestor(&self.search.root));
        if self.view.get() == View::Search
            && (in_text || in_search)
            && !(in_text && matches!(key, gdk::Key::Return | gdk::Key::KP_Enter))
            && self.search.handle_key(key, state, in_text)
        {
            return Stop;
        }
        if in_text {
            if matches!(key, gdk::Key::Down | gdk::Key::KP_Down) && self.text.text().is_empty() {
                let first = match self.view.get() {
                    View::Home => self.pin_grid.first_child(),
                    View::All => self.all_list.first_child().and_then(|h| h.next_sibling()),
                    View::Rec => self.recmore_grid.first_child(),
                    View::Search => None,
                };
                if let Some(f) = first {
                    f.grab_focus();
                    return Stop;
                }
            }
            return Proceed;
        }
        let name = focus.as_ref().map(|f| f.widget_name().to_string()).unwrap_or_default();
        let menu_key = key == gdk::Key::Menu || (key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK));
        if let Some(id) = name.strip_prefix("start-pin-") {
            match key {
                gdk::Key::Page_Down => {
                    self.go_page(self.page.get() + 1, true);
                    return Stop;
                }
                gdk::Key::Page_Up => {
                    self.go_page(self.page.get().saturating_sub(1), true);
                    return Stop;
                }
                _ if menu_key => {
                    if let (Some(app), Some(f)) = (self.app(id), focus.clone()) {
                        self.tile_menu(&app, Anchor::Over(f));
                    }
                    return Stop;
                }
                _ => {}
            }
        }
        if menu_key && let Some(id) = name.strip_prefix("start-app-") {
            if let (Some(app), Some(f)) = (self.app(id), focus.clone()) {
                self.all_menu(&app, Anchor::Over(f));
            }
            return Stop;
        }
        if menu_key && let Some(i) = name.strip_prefix("start-rec-").and_then(|i| i.parse::<usize>().ok()) {
            let item = self.rec_items.borrow().get(i).cloned();
            if let (Some(item), Some(f)) = (item, focus.clone()) {
                self.rec_menu(&item, Anchor::Over(f));
            }
            return Stop;
        }
        if key == gdk::Key::BackSpace && self.view.get() == View::All && (name.starts_with("start-app-") || name.starts_with("start-letter-")) {
            self.show_view(View::Home, true);
            return Stop;
        }
        // typing anywhere starts a search (Win11)
        let plain = !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK);
        if plain
            && let Some(c) = key.to_unicode()
            && !c.is_control()
            && c != ' '
        {
            let mut s = self.text.text().to_string();
            s.push(c);
            if !self.top.is_visible() && crate::panel::taskbar::focus_search_with(&s) {
                return Stop;
            }
            self.text.grab_focus();
            self.text.set_text(&s);
            self.text.set_position(-1);
            return Stop;
        }
        if key == gdk::Key::BackSpace && self.view.get() == View::Search {
            if !self.top.is_visible() {
                let _ = crate::panel::taskbar::focus_search_with(&self.text.text());
            } else {
                self.text.grab_focus();
            }
        }
        Proceed
    }

    /* ------------------------------------------------------------ pinned */

    fn render_pinned(self: &Rc<Self>, dir: i32) {
        let (rows, _, _) = self.layout();
        let per = COLS * rows;
        let apps = self.pinned_apps();
        let pages = apps.len().div_ceil(per).max(1);
        let page = self.page.get().min(pages - 1);
        self.page.set(page);
        clear(&self.pin_grid);
        for (i, app) in apps.iter().skip(page * per).take(per).enumerate() {
            let tile = self.tile(app, page * per + i);
            self.pin_grid.attach(&tile, (i % COLS) as i32, (i / COLS) as i32, 1, 1);
        }
        if apps.is_empty() && !self.apps.borrow().is_empty() {
            let l = gtk::Label::new(Some(&self.shell.t(
                "Maak apps vast door in Alle apps met de rechtermuisknop te klikken.",
                "Pin apps by right-clicking them in All apps.",
            )));
            l.add_css_class("w11-pinned-empty");
            l.set_wrap(true);
            l.set_justify(gtk::Justification::Center);
            l.set_size_request(COLS as i32 * TILE_W, -1);
            self.pin_grid.attach(&l, 0, 0, COLS as i32, 1);
        }
        self.pinned_area.set_size_request(-1, rows as i32 * pinned_tile_height(crate::theme::look().text_scale));
        clear(&self.dots);
        self.dots.set_visible(pages > 1);
        for i in 0..pages {
            let d = gtk::Button::new();
            d.add_css_class("w11-dot");
            d.set_focusable(false);
            d.set_size_request(12, 12);
            if i == page {
                d.add_css_class("is-active");
            }
            let mark = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            mark.add_css_class("w11-dot-mark");
            mark.set_halign(gtk::Align::Center);
            mark.set_valign(gtk::Align::Center);
            d.set_child(Some(&mark));
            d.set_tooltip_text(Some(&self.shell.t(&format!("Pagina {}", i + 1), &format!("Page {}", i + 1))));
            let w = Rc::downgrade(self);
            d.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.go_page(i, false);
                }
            });
            self.dots.append(&d);
        }
        if dir != 0 {
            play(&self.pin_grid, if dir > 0 { "w11-page-next" } else { "w11-page-prev" });
        }
    }

    fn go_page(self: &Rc<Self>, i: usize, focus_first: bool) -> bool {
        let (rows, _, _) = self.layout();
        let pages = self.pinned_apps().len().div_ceil(COLS * rows).max(1);
        let next = i.min(pages - 1);
        let page = self.page.get();
        if next == page {
            return false;
        }
        self.page.set(next);
        self.render_pinned(if next > page { 1 } else { -1 });
        if focus_first && let Some(f) = self.pin_grid.first_child() {
            f.grab_focus();
        }
        true
    }

    fn tile(self: &Rc<Self>, app: &App, index: usize) -> gtk::Button {
        let b = gtk::Button::new();
        b.add_css_class("w11-tile");
        b.set_widget_name(&format!("start-pin-{}", app.id));
        b.set_size_request(TILE_W, pinned_tile_height(crate::theme::look().text_scale));
        let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let icon = crate::icons::app_icon(&app.icon, 32);
        icon.add_css_class("w11-tile-icon");
        col.append(&icon);
        let l = ellipsized(&app.name, "w11-tile-label");
        l.set_xalign(0.5);
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_lines(2);
        col.append(&l);
        b.set_child(Some(&col));
        b.set_tooltip_text(Some(&app.name));
        let id = app.id.clone();
        let w = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.launch(&id);
            }
        });
        let a = app.clone();
        let w = Rc::downgrade(self);
        on_right_click(&b, move |widget, x, y| {
            if let Some(s) = w.upgrade() {
                s.tile_menu(&a, Anchor::At(widget.clone(), x, y));
            }
        });
        // drag a tile onto another position
        let src = gtk::DragSource::new();
        src.set_actions(gdk::DragAction::MOVE);
        let id = app.id.clone();
        src.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&id.to_value())));
        src.connect_drag_begin(|src, _| {
            if let Some(w) = src.widget() {
                w.add_css_class("is-dragging");
                let paintable = gtk::WidgetPaintable::new(Some(&w));
                src.set_icon(Some(&paintable), w.width() / 2, w.height() / 2);
            }
        });
        src.connect_drag_end(|src, _, _| {
            if let Some(w) = src.widget() {
                w.remove_css_class("is-dragging");
            }
        });
        b.add_controller(src);
        let drop = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
        let w = Rc::downgrade(self);
        drop.connect_drop(move |_, value, _, _| {
            let (Some(s), Ok(id)) = (w.upgrade(), value.get::<String>()) else { return false };
            s.move_pin(&id, index);
            true
        });
        b.add_controller(drop);
        b
    }

    fn move_pin(&self, id: &str, index: usize) {
        let mut l: Vec<String> = self.pins().into_iter().filter(|x| x != id).collect();
        l.insert(index.min(l.len()), id.to_owned());
        data::set_start_pins(&self.shell, l);
    }

    fn launch(self: &Rc<Self>, id: &str) {
        self.dismiss();
        data::launch(&self.shell, id);
    }

    /* ------------------------------------------------------------- menus */

    fn pin_items(self: &Rc<Self>, app: &App, front: bool) -> Vec<Item> {
        let t = |nl: &str, en: &str| self.shell.t(nl, en);
        let pins = self.pins();
        let mut items = Vec::new();
        let id = app.id.clone();
        if front && pins.iter().position(|x| *x == id).is_some_and(|i| i > 0) {
            let w = Rc::downgrade(self);
            let i = id.clone();
            items.push(Item::action(t("Naar voren verplaatsen", "Move to front"), "arrow-up", "start-menu-front", move || {
                if let Some(s) = w.upgrade() {
                    s.page.set(0);
                    let mut l: Vec<String> = s.pins().into_iter().filter(|x| *x != i).collect();
                    l.insert(0, i.clone());
                    data::set_start_pins(&s.shell, l);
                }
            }));
        }
        let i = id.clone();
        items.push(if pins.contains(&id) {
            Item::action(t("Losmaken van Start", "Unpin from Start"), "unpin", "start-menu-unpin-start", move || unpin_start(&i))
        } else {
            Item::action(t("Vastmaken aan Start", "Pin to Start"), "pin", "start-menu-pin-start", move || pin_start(&i))
        });
        let shell = self.shell.clone();
        items.push(if data::taskbar_pins(&shell).contains(&id) {
            Item::action(t("Losmaken van taakbalk", "Unpin from taskbar"), "unpin", "start-menu-unpin-taskbar", move || {
                data::set_taskbar_pins(&shell, data::taskbar_pins(&shell).into_iter().filter(|x| *x != id).collect())
            })
        } else {
            Item::action(t("Vastmaken aan taakbalk", "Pin to taskbar"), "pin", "start-menu-pin-taskbar", move || {
                let mut l: Vec<String> = data::taskbar_pins(&shell).into_iter().filter(|x| *x != id).collect();
                l.push(id.clone());
                data::set_taskbar_pins(&shell, l);
            })
        });
        items
    }

    /// An app menu, then "Verwijderen" once software.uninstallInfo answered (core/software.js).
    fn app_menu(self: &Rc<Self>, items: Vec<Item>, app: &App, anchor: Anchor) {
        let menu = self.menu.show(items, anchor);
        let w = Rc::downgrade(self);
        let id = app.id.clone();
        self.shell.call("software.uninstallInfo", json!({"id": app.id}), move |result| {
            let Some(s) = w.upgrade() else { return };
            let t = |nl: &str, en: &str| s.shell.t(nl, en);
            let item = match result {
                Ok(info) => {
                    let label = if info["action"] == "removeShortcut" {
                        t("Snelkoppeling verwijderen", "Remove shortcut")
                    } else {
                        t("Verwijderen", "Uninstall")
                    };
                    if info["supported"] == true {
                        let w = Rc::downgrade(&s);
                        let id = id.clone();
                        Item::action(label, "delete", "start-menu-uninstall", move || {
                            if let Some(s) = w.upgrade() {
                                s.dismiss();
                                data::open_app(&s.shell, "installer", json!({"uninstall": id}));
                            }
                        })
                    } else {
                        let reason = info["reason"].as_str().filter(|r| !r.is_empty()).map(str::to_owned);
                        Item::disabled(label, "delete", "start-menu-uninstall", reason.or_else(|| Some(t("Niet beschikbaar", "Not available"))))
                    }
                }
                Err(e) => Item::disabled(t("Verwijderen", "Uninstall"), "delete", "start-menu-uninstall", Some(e)),
            };
            s.menu.append(&menu, Item::Separator);
            s.menu.append(&menu, item);
        });
    }

    fn tile_menu(self: &Rc<Self>, app: &App, anchor: Anchor) {
        let items = self.pin_items(app, true);
        self.app_menu(items, app, anchor);
    }

    fn all_menu(self: &Rc<Self>, app: &App, anchor: Anchor) {
        let items = self.pin_items(app, false);
        self.app_menu(items, app, anchor);
    }

    fn rec_menu(self: &Rc<Self>, item: &RecItem, anchor: Anchor) {
        let t = |nl: &str, en: &str| self.shell.t(nl, en);
        let w = Rc::downgrade(self);
        let it = item.clone();
        let open = Item::action(t("Openen", "Open"), "open", "start-menu-open", move || {
            if let Some(s) = w.upgrade() {
                s.open_rec(&it);
            }
        });
        match &item.kind {
            RecKind::App(app) => {
                let i = app.id.clone();
                let pin = if self.pins().contains(&app.id) {
                    Item::action(t("Losmaken van Start", "Unpin from Start"), "unpin", "start-menu-unpin-start", move || unpin_start(&i))
                } else {
                    Item::action(t("Vastmaken aan Start", "Pin to Start"), "pin", "start-menu-pin-start", move || pin_start(&i))
                };
                self.app_menu(vec![open, pin], app, anchor);
            }
            RecKind::File(f) => {
                let w = Rc::downgrade(self);
                let (dir, path) = (data::parent_dir(&f.path), f.path.clone());
                let location = Item::action(t("Bestandslocatie openen", "Open file location"), "folder-open", "start-menu-location", move || {
                    if let Some(s) = w.upgrade() {
                        s.dismiss();
                        data::open_app(&s.shell, "explorer", json!({"path": dir, "select": path}));
                    }
                });
                let path = f.path.clone();
                let win = self.window.downgrade();
                let copy = Item::action(t("Pad kopiëren", "Copy path"), "copy", "start-menu-copy", move || {
                    if let Some(win) = win.upgrade() {
                        win.clipboard().set_text(&path);
                    }
                });
                self.menu.show(vec![open, location, copy], anchor);
            }
        }
    }

    fn user_menu(self: &Rc<Self>) {
        let t = |nl: &str, en: &str| self.shell.t(nl, en);
        let name = {
            let u = self.user.borrow().display();
            if u.is_empty() { t("Gebruiker", "User") } else { u }
        };
        let w = Rc::downgrade(self);
        let account = Item::action(t("Accountinstellingen wijzigen", "Change account settings"), "user", "start-menu-account", move || {
            if let Some(s) = w.upgrade() {
                s.dismiss();
                data::open_app(&s.shell, "settings", json!({"page": "accounts"}));
            }
        });
        let w = Rc::downgrade(self);
        let lock = Item::action(t("Vergrendelen", "Lock"), "lock", "start-menu-lock", move || {
            if let Some(s) = w.upgrade() {
                s.power("lock");
            }
        });
        let w = Rc::downgrade(self);
        let logout = Item::action(t("Afmelden", "Sign out"), "signout", "start-menu-logout", move || {
            if let Some(s) = w.upgrade() {
                s.power("logout");
            }
        });
        self.menu.show(vec![Item::Header(name), account, Item::Separator, lock, logout], Anchor::Above(self.user_btn.clone().upcast(), false));
    }

    fn power_menu(self: &Rc<Self>) {
        let t = |nl: &str, en: &str| self.shell.t(nl, en);
        let entry = |label: String, glyph: &'static str, action: &'static str| {
            let w = Rc::downgrade(self);
            Item::action(label, glyph, &format!("start-menu-{action}"), move || {
                if let Some(s) = w.upgrade() {
                    s.power(action);
                }
            })
        };
        let items = vec![
            entry(t("Slaapstand", "Sleep"), "sleep", "suspend"),
            entry(t("Afsluiten", "Shut down"), "power", "shutdown"),
            entry(t("Opnieuw opstarten", "Restart"), "restart", "reboot"),
        ];
        self.menu.show(items, Anchor::Above(self.power_btn.clone().upcast(), true));
    }

    /// A power action: Start closes first, then the panel confirms it full-screen (D-G58).
    fn power(self: &Rc<Self>, action: &'static str) {
        self.dismiss();
        let shell = self.shell.clone();
        glib::idle_add_local_once(move || crate::flyouts::power::confirm(&shell, action));
    }

    /* ------------------------------------------------------- recommended */

    fn render_recommended(self: &Rc<Self>) {
        let (_, rec, show) = self.layout();
        clear(&self.rec_grid);
        clear(&self.recmore_grid);
        let items = self.rec_items.borrow().clone();
        self.more_btn.set_visible(show && items.len() > rec * 2);
        if !show {
            let empty = self.rec_empty(&self.shell.t(
                "Zet aanbevelingen aan om hier je recente bestanden en nieuwe apps te zien.",
                "Turn on recommendations to see your recent files and new apps here.",
            ));
            let link = gtk::Button::with_label(&self.shell.t("Instellingen voor Start", "Start settings"));
            link.add_css_class("w11-linkbtn");
            link.set_halign(gtk::Align::Center);
            link.set_widget_name("start-rec-settings");
            let w = Rc::downgrade(self);
            link.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.dismiss();
                    data::open_app(&s.shell, "settings", json!({"page": "start"}));
                }
            });
            empty.append(&link);
            self.rec_grid.attach(&empty, 0, 0, 2, 1);
            return;
        }
        if items.is_empty() {
            let empty = self.rec_empty(&self.shell.t(
                "Hoe meer je je computer gebruikt, hoe meer recente bestanden en nieuwe apps je hier ziet.",
                "The more you use your computer, the more recent files and new apps you’ll see here.",
            ));
            self.rec_grid.attach(&empty, 0, 0, 2, 1);
            return;
        }
        for (i, item) in items.iter().take(rec * 2).enumerate() {
            self.rec_grid.attach(&self.rec_el(item, i), (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
        for (i, item) in items.iter().enumerate() {
            self.recmore_grid.attach(&self.rec_el(item, i), (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
    }

    fn rec_empty(&self, text: &str) -> gtk::Box {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
        b.add_css_class("w11-rec-empty");
        b.set_size_request(-1, 116);
        b.set_valign(gtk::Align::Center);
        let l = gtk::Label::new(Some(text));
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        l.set_vexpand(true);
        l.set_valign(gtk::Align::End);
        b.append(&l);
        b
    }

    fn rec_el(self: &Rc<Self>, item: &RecItem, i: usize) -> gtk::Button {
        let b = gtk::Button::new();
        b.add_css_class("w11-rec");
        b.set_widget_name(&format!("start-rec-{i}"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let (icon, sub): (gtk::Widget, String) = match &item.kind {
            RecKind::App(a) => (crate::icons::app_icon(&a.icon, 32).upcast(), self.shell.t("Onlangs toegevoegd", "Recently added")),
            RecKind::File(f) => (search::file_icon(f, 32), data::when_label(&self.shell, f.modified)),
        };
        icon.set_valign(gtk::Align::Center);
        row.append(&icon);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        text.append(&ellipsized(&item.title, "w11-rec-title"));
        text.append(&ellipsized(&sub, "w11-rec-sub"));
        row.append(&text);
        b.set_child(Some(&row));
        let it = item.clone();
        let w = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(s) = w.upgrade() {
                s.open_rec(&it);
            }
        });
        let it = item.clone();
        let w = Rc::downgrade(self);
        on_right_click(&b, move |widget, x, y| {
            if let Some(s) = w.upgrade() {
                s.rec_menu(&it, Anchor::At(widget.clone(), x, y));
            }
        });
        b
    }

    fn open_rec(self: &Rc<Self>, item: &RecItem) {
        match &item.kind {
            RecKind::App(a) => self.launch(&a.id),
            RecKind::File(f) => {
                self.dismiss();
                self.shell.fire("files.open", json!({"path": f.path}));
            }
        }
    }

    /* ---------------------------------------------------------- all apps */

    fn render_all(self: &Rc<Self>) {
        self.all_dirty.set(false);
        let mut apps = self.apps.borrow().clone();
        apps.sort_by_cached_key(|a| data::sort_key(&a.name));
        clear(&self.all_list);
        let mut heads = Vec::new();
        let mut has: HashSet<char> = HashSet::new();
        for letter in LETTERS.chars() {
            let group: Vec<&App> = apps.iter().filter(|a| data::letter_of(&a.name) == letter).collect();
            if group.is_empty() {
                continue;
            }
            has.insert(letter);
            let h = gtk::Button::with_label(&letter.to_string());
            h.add_css_class("w11-letter");
            h.set_halign(gtk::Align::Start);
            h.set_widget_name(&format!("start-letter-{letter}"));
            let w = Rc::downgrade(self);
            h.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.show_letters();
                }
            });
            self.all_list.append(&h);
            heads.push((letter, h));
            for app in group {
                let row = gtk::Button::new();
                row.add_css_class("w11-allapp");
                row.set_widget_name(&format!("start-app-{}", app.id));
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 16);
                r.append(&crate::icons::app_icon(&app.icon, 24));
                r.append(&ellipsized(&app.name, "w11-allapp-name"));
                row.set_child(Some(&r));
                let id = app.id.clone();
                let w = Rc::downgrade(self);
                row.connect_clicked(move |_| {
                    if let Some(s) = w.upgrade() {
                        s.launch(&id);
                    }
                });
                let a = app.clone();
                let w = Rc::downgrade(self);
                on_right_click(&row, move |widget, x, y| {
                    if let Some(s) = w.upgrade() {
                        s.all_menu(&a, Anchor::At(widget.clone(), x, y));
                    }
                });
                self.all_list.append(&row);
            }
        }
        *self.all_heads.borrow_mut() = heads;
        clear(&self.letters);
        for (i, letter) in LETTERS.chars().enumerate() {
            let b = gtk::Button::with_label(&letter.to_string());
            b.add_css_class("w11-letters-btn");
            b.set_size_request(64, 52);
            b.set_sensitive(has.contains(&letter));
            b.set_widget_name(&format!("start-jump-{letter}"));
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.jump_to(letter);
                }
            });
            self.letters.attach(&b, (i % 4) as i32, (i / 4) as i32, 1, 1);
        }
    }

    fn show_letters(self: &Rc<Self>) {
        self.letters.set_visible(true);
        self.all_scroll.add_css_class("is-dimmed");
        self.all_scroll.set_can_target(false);
        play(&self.letters, "w11-zoom");
        let mut child = self.letters.first_child();
        while let Some(c) = child {
            if c.is_sensitive() {
                c.grab_focus();
                break;
            }
            child = c.next_sibling();
        }
    }

    fn hide_letters(&self) -> bool {
        if !self.letters.is_visible() {
            return false;
        }
        self.letters.set_visible(false);
        self.all_scroll.remove_css_class("is-dimmed");
        self.all_scroll.set_can_target(true);
        true
    }

    fn jump_to(self: &Rc<Self>, letter: char) {
        self.hide_letters();
        let head = self.all_heads.borrow().iter().find(|(l, _)| *l == letter).map(|(_, h)| h.clone());
        if let Some(h) = head {
            if let Some(p) = h.compute_point(&self.all_list, &gtk::graphene::Point::new(0.0, 0.0)) {
                self.all_scroll.vadjustment().set_value((p.y() as f64 - 4.0).max(0.0));
            }
            h.grab_focus();
        }
    }

    /* ------------------------------------------------------------ footer */

    fn render_footer(self: &Rc<Self>) {
        let user = self.user.borrow().clone();
        let name = {
            let n = user.display();
            if n.is_empty() { self.shell.t("Gebruiker", "User") } else { n }
        };
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.append(&avatar(&name, user.avatar.as_deref(), 32));
        row.append(&ellipsized(&name, "w11-start-user-name"));
        self.user_btn.set_child(Some(&row));
        self.user_btn.set_tooltip_text(Some(&name));
        clear(&self.foot_right);
        let folders = match self.shell.setting("start.folders") {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
            _ => vec!["settings".to_owned(), "explorer".into(), "documents".into(), "downloads".into()],
        };
        for f in folders {
            let Some(glyph) = folder_glyph(&f) else { continue };
            let b = gtk::Button::new();
            b.add_css_class("w11-footbtn");
            b.set_widget_name(&format!("start-folder-{f}"));
            b.set_child(Some(&crate::icons::glyph(glyph, 16)));
            b.set_tooltip_text(Some(&folder_label(&self.shell, &f)));
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.open_folder(&f);
                }
            });
            self.foot_right.append(&b);
        }
        self.foot_right.append(&self.power_btn);
    }

    fn open_folder(self: &Rc<Self>, f: &str) {
        self.dismiss();
        match f {
            "settings" => data::open_app(&self.shell, "settings", json!({})),
            "explorer" => data::open_app(&self.shell, "explorer", json!({})),
            other => data::open_app(&self.shell, "explorer", json!({"place": if other == "personal" { "home" } else { other }})),
        }
    }
}
