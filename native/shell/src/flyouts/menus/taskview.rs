//! Taakweergave: full-monitor frosted Windows 11 Task View with live window previews, right-click window actions,
//! virtual desktops strip (switch, create, close, inline rename, drag windows between desktops), and file drag-drop
//! spring-loading onto taskbar/cards/desktops.
use super::menu::{self, Icon, Item};
use super::util;
use crate::core::Shell;
use crate::desktop::wallpaper;
use crate::flyouts::{Flyout, GLASS_CARD, Placement};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

const THUMB_REQ_W: i32 = 380;
const THUMB_REQ_H: i32 = 240;
const DESK_W: i32 = 152;
const DESK_H: i32 = 86;
const SPRING_MS: u64 = 380;

#[derive(Clone)]
struct Thumb {
    seq: u64,
    texture: gdk::Texture,
    w: i32,
    h: i32,
}

#[derive(Clone, PartialEq)]
struct Workspace {
    index: i64,
    active: bool,
    name: String,
}

pub struct TaskView {
    shell: Rc<Shell>,
    root: gtk::Box,
    flow: gtk::FlowBox,
    scroller: gtk::ScrolledWindow,
    empty: gtk::Box,
    strip_row: gtk::Box,
    context: RefCell<Option<gtk::Popover>>,
    wins: RefCell<Vec<Value>>,
    all_wins: RefCell<Vec<Value>>,
    workspaces: RefCell<Vec<Workspace>>,
    active_ws: Cell<i64>,
    cards: RefCell<Vec<gtk::Box>>,
    thumbs: RefCell<HashMap<String, Thumb>>,
    thumb_slots: RefCell<Vec<(String, gtk::Box, gtk::Widget)>>,
    cloned_ids: RefCell<HashSet<String>>,
    clone_seq: Cell<u64>,
    clones_sent: RefCell<String>,
    wp_cache: RefCell<Option<(String, gdk::Texture)>>,
    wp_loading: Cell<bool>,
    thumb_busy: Cell<bool>,
    thumb_timer: RefCell<Option<glib::SourceId>>,
    dragging_card: Cell<bool>,
    sel: Cell<usize>,
    cols: Cell<usize>,
    /// Most recently used first (window ids), from the focus events.
    mru: RefCell<Vec<String>>,
}

thread_local! {
    static TV: RefCell<Option<Rc<TaskView>>> = const { RefCell::new(None) };
}

struct Handle(Rc<TaskView>);

impl Flyout for Handle {
    fn name(&self) -> &'static str {
        "taskview"
    }
    fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
    fn placement(&self) -> Placement {
        Placement::BottomCenter
    }
    fn covers_monitor(&self) -> bool {
        true
    }
    fn opened(&self) {
        let tv = self.0.clone();
        tv.fill_frame();
        tv.close_context();
        tv.sel.set(0);
        tv.reload_all();
        tv.ensure_wallpaper();
        tv.fetch_thumbnails();
        glib::idle_add_local_once(move || {
            tv.root.grab_focus();
        });
    }
    fn closed(&self) {
        self.0.close_context();
        self.0.clear_clones();
        self.0.thumb_slots.borrow_mut().clear();
        if let Some(id) = self.0.thumb_timer.borrow_mut().take() {
            id.remove();
        }
        self.0.dragging_card.set(false);
        self.0.flow.remove_all();
        self.0.cards.borrow_mut().clear();
        util::clear(&self.0.strip_row);
    }
}

fn id_of(w: &Value) -> String {
    match &w["id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// The desktop (GNOME workspace index) in use: see panel/taskbar/mod.rs.
pub(crate) use crate::panel::taskbar::desktop_in_use;

/// The windows Task View shows on desktop `active`: those on it and those on every desktop.
pub(crate) fn on_desktop(windows: Vec<Value>, active: Option<i64>) -> Vec<Value> {
    windows.into_iter().filter(|w| crate::panel::taskbar::shows_on_desktop(w, active)).collect()
}

pub fn desktop_label(shell: &Shell, index: i64, custom: &str) -> String {
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        shell.t(&format!("Bureaublad {}", index + 1), &format!("Desktop {}", index + 1))
    } else {
        trimmed.to_owned()
    }
}

fn parse_workspaces(v: &Value) -> (i64, Vec<Workspace>) {
    let active = v["active"].as_i64().unwrap_or(0);
    let mut list: Vec<Workspace> = v["workspaces"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|w| {
                    let index = w["index"].as_i64()?;
                    Some(Workspace {
                        index,
                        active: w["active"] == true || index == active,
                        name: w["name"].as_str().unwrap_or("").to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        list.push(Workspace { index: 0, active: true, name: String::new() });
    }
    (active, list)
}

// Window coordinates span all outputs. A workspace preview is relative
// to one logical monitor, which may have a nonzero or negative origin.
fn preview_geometry(w: &Value, monitors: &[crate::panel::strips::Monitor], fallback: (f64, f64)) -> (f64, f64, f64, f64, bool) {
    let (ox, oy, width, height) = monitors.iter()
        .find(|m| Some(m.index) == w["monitor"].as_i64() && m.w > 0 && m.h > 0)
        .map(|m| (m.x as f64, m.y as f64, m.w as f64, m.h as f64))
        .unwrap_or((0.0, 0.0, fallback.0.max(1.0), fallback.1.max(1.0)));
    (
        (w["x"].as_f64().unwrap_or(ox) - ox) / width,
        (w["y"].as_f64().unwrap_or(oy) - oy) / height,
        w["w"].as_f64().unwrap_or(width * 0.5) / width,
        w["h"].as_f64().unwrap_or(height * 0.5) / height,
        w["focused"] == true,
    )
}

// Even while a preview is shrinking or a window crosses an output edge,
// never give f64::clamp inverted bounds in a GTK draw callback.
fn preview_axis(pos: f64, size: f64, extent: i32, minimum: f64) -> Option<(f64, f64)> {
    const INSET: f64 = 2.0;
    let room = extent as f64 - 2.0 * INSET;
    if room <= 0.0 || !pos.is_finite() || !size.is_finite() {
        return None;
    }
    let minimum = minimum.min(room);
    let offset = (pos * extent as f64).clamp(0.0, room - minimum);
    let length = (size * extent as f64).max(minimum).min(room - offset);
    Some((INSET + offset, length))
}

fn thumb_ratio(w: &Value) -> f64 {
    let ww = w["w"].as_f64().unwrap_or(0.0);
    let wh = w["h"].as_f64().unwrap_or(0.0);
    if ww > 0.0 && wh > 0.0 {
        (ww / wh).clamp(1.15, 2.05)
    } else {
        1.6
    }
}

pub fn register(shell: &Rc<Shell>) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 16);
    root.add_css_class("w11-taskview");
    root.add_css_class(GLASS_CARD);
    root.set_widget_name("menus-taskview");
    root.set_focusable(true);
    root.set_hexpand(true);
    root.set_vexpand(true);

    let flow = gtk::FlowBox::new();
    flow.add_css_class("w11-tv-grid");
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_column_spacing(22);
    flow.set_row_spacing(22);
    flow.set_halign(gtk::Align::Center);
    flow.set_valign(gtk::Align::Center);
    flow.set_activate_on_single_click(false);
    flow.set_can_focus(false);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
    scroller.set_vexpand(true);
    scroller.set_hexpand(true);
    scroller.set_child(Some(&flow));
    scroller.add_css_class("w11-tv-scroll");

    let empty = gtk::Box::new(gtk::Orientation::Vertical, 6);
    empty.add_css_class("w11-tv-empty");
    empty.set_halign(gtk::Align::Center);
    empty.set_valign(gtk::Align::Center);
    empty.set_vexpand(true);
    let title = gtk::Label::new(Some(&shell.t("Er zijn geen geopende vensters", "There are no open windows")));
    title.add_css_class("w11-tv-empty-title");
    let hint = gtk::Label::new(Some(&shell.t("Apps die je opent, verschijnen hier.", "Apps you open appear here.")));
    hint.add_css_class("w11-tv-empty-hint");
    empty.append(&title);
    empty.append(&hint);
    empty.set_visible(false);

    let strip_scroller = gtk::ScrolledWindow::new();
    strip_scroller.add_css_class("w11-tv-strip-scroll");
    strip_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    strip_scroller.set_halign(gtk::Align::Center);
    strip_scroller.set_valign(gtk::Align::End);
    strip_scroller.set_propagate_natural_width(true);
    strip_scroller.set_propagate_natural_height(true);
    // Reserve the strip's exact height (22 px strip padding/border + 14 px pill padding/border + 22 px head + 6 px gap + 86 px preview)
    // so the centered window cards never jump upward when render_desktops() populates the strip.
    strip_scroller.set_size_request(-1, 150);

    let strip_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    strip_row.add_css_class("w11-tv-strip");
    strip_row.set_widget_name("menus-taskview-desktops");
    strip_scroller.set_child(Some(&strip_row));

    root.append(&scroller);
    root.append(&empty);
    root.append(&strip_scroller);

    let tv = Rc::new(TaskView {
        shell: shell.clone(),
        root: root.clone(),
        flow,
        scroller,
        empty,
        strip_row,
        context: RefCell::new(None),
        wins: RefCell::new(Vec::new()),
        all_wins: RefCell::new(Vec::new()),
        workspaces: RefCell::new(vec![Workspace { index: 0, active: true, name: String::new() }]),
        active_ws: Cell::new(0),
        cards: RefCell::new(Vec::new()),
        thumbs: RefCell::new(HashMap::new()),
        thumb_slots: RefCell::new(Vec::new()),
        cloned_ids: RefCell::new(HashSet::new()),
        clone_seq: Cell::new(0),
        clones_sent: RefCell::new(String::new()),
        wp_cache: RefCell::new(None),
        wp_loading: Cell::new(false),
        thumb_busy: Cell::new(false),
        thumb_timer: RefCell::new(None),
        dragging_card: Cell::new(false),
        sel: Cell::new(0),
        cols: Cell::new(1),
        mru: RefCell::new(Vec::new()),
    });

    let weak = Rc::downgrade(&tv);
    tv.scroller.vadjustment().connect_value_changed(move |_| {
        if let Some(tv) = weak.upgrade()
            && tv.shell.flyouts().is_open("taskview")
        {
            tv.schedule_clone_sync();
        }
    });

    // Click beside cards & desktop pills closes Task View.
    let click = gtk::GestureClick::new();
    let weak = Rc::downgrade(&tv);
    click.connect_released(move |_, _, x, y| {
        let Some(tv) = weak.upgrade() else { return };
        if tv.context.borrow().is_some() {
            tv.close_context();
            return;
        }
        let target = tv.root.pick(x, y, gtk::PickFlags::DEFAULT);
        let interactive = target.is_some_and(|t| {
            let mut w = Some(t);
            while let Some(c) = w {
                if c.has_css_class("w11-tv-card")
                    || c.has_css_class("w11-tv-desk")
                    || c.has_css_class("w11-tv-desk-new")
                {
                    return true;
                }
                w = c.parent();
            }
            false
        });
        if !interactive {
            tv.shell.flyouts().close();
        }
    });
    root.add_controller(click);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&tv);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(tv) = weak.upgrade() else { return glib::Propagation::Proceed };
        // Let inline rename Entry handle its own typing without Task View eating Escape/Enter.
        if tv
            .root
            .root()
            .and_then(|r| r.focus())
            .is_some_and(|w| w.is::<gtk::Entry>() || w.parent().is_some_and(|p| p.is::<gtk::Entry>()))
        {
            return glib::Propagation::Proceed;
        }
        if tv.key(key, state) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
    });
    root.add_controller(keys);

    shell.flyouts().register(Rc::new(Handle(tv.clone())));
    tv.fill_frame();
    TV.with(|t| *t.borrow_mut() = Some(tv));

    shell.on("windows", |event, data| {
        let Some(tv) = TV.with(|t| t.borrow().clone()) else { return };
        if let Some(list) = data["windows"].as_array() {
            tv.touch(list);
        }
        if event == "windows.focused"
            && let Some(id) = data["id"].as_str().map(str::to_owned).or_else(|| data["id"].as_u64().map(|n| n.to_string()))
        {
            tv.touch_id(&id);
        }
        if tv.shell.flyouts().is_open("taskview") {
            tv.refresh();
            tv.schedule_thumbnails();
        }
    });
    shell.on("workspaces.changed", |_, data| {
        let Some(tv) = TV.with(|t| t.borrow().clone()) else { return };
        if tv.shell.flyouts().is_open("taskview") {
            let (active, list) = parse_workspaces(data);
            tv.active_ws.set(active);
            *tv.workspaces.borrow_mut() = list;
            tv.refresh();
            tv.render_desktops();
        }
    });
    shell.on("settings.changed", |_, _| {
        let Some(tv) = TV.with(|t| t.borrow().clone()) else { return };
        if tv.shell.flyouts().is_open("taskview") {
            tv.ensure_wallpaper();
        }
    });
}

fn has_inline_entry_ancestor(w: &gtk::Widget) -> bool {
    let mut cur = Some(w.clone());
    while let Some(c) = cur {
        if c.is::<gtk::Entry>() {
            return true;
        }
        cur = c.parent();
    }
    false
}

impl TaskView {
    /// Task View takes the whole monitor above the taskbar: the host's frame fills the overlay.
    fn fill_frame(&self) {
        if let Some(frame) = self.root.parent() {
            frame.set_halign(gtk::Align::Fill);
            frame.set_valign(gtk::Align::Fill);
            frame.set_margin_start(0);
            frame.set_margin_end(0);
            frame.set_margin_top(0);
            frame.set_margin_bottom(crate::panel::BAR);
        }
    }

    fn reload_all(self: &Rc<Self>) {
        if let Ok(ws) = self.shell.gnome.call("workspaces.list", &json!({})) {
            let (active, list) = parse_workspaces(&ws);
            self.active_ws.set(active);
            *self.workspaces.borrow_mut() = list;
        }
        *self.wins.borrow_mut() = self.gather();
        // Populate the bottom desktop strip before rendering cards so layout heights are final on the first frame.
        self.render_desktops();
        self.render();
    }

    fn ensure_wallpaper(self: &Rc<Self>) {
        let sp = wallpaper::spec(&self.shell);
        if sp.image.is_empty() {
            *self.wp_cache.borrow_mut() = None;
            return;
        }
        let key = format!("{}|{:?}", sp.image, sp.fit);
        if self.wp_cache.borrow().as_ref().is_some_and(|(k, _)| *k == key) || self.wp_loading.get() {
            return;
        }
        self.wp_loading.set(true);
        let backend = self.shell.backend.clone();
        let image = sp.image;
        let fit = sp.fit;
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let tex = gio::spawn_blocking(move || wallpaper::preview_for(&backend, &image, fit, (DESK_W * 2, DESK_H * 2)))
                .await
                .ok()
                .flatten();
            let Some(tv) = weak.upgrade() else { return };
            tv.wp_loading.set(false);
            if let Some(tex) = tex {
                *tv.wp_cache.borrow_mut() = Some((key, tex));
                if tv.shell.flyouts().is_open("taskview") {
                    tv.render_desktops();
                }
            }
        });
    }

    fn schedule_thumbnails(self: &Rc<Self>) {
        if self.thumb_timer.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(280), move || {
            let Some(tv) = weak.upgrade() else { return };
            tv.thumb_timer.borrow_mut().take();
            if tv.shell.flyouts().is_open("taskview") {
                tv.fetch_thumbnails();
            }
        });
        *self.thumb_timer.borrow_mut() = Some(id);
    }

    fn fetch_thumbnails(self: &Rc<Self>) {
        if self.thumb_busy.get() {
            return;
        }
        self.thumb_busy.set(true);
        let weak = Rc::downgrade(self);
        self.shell.gnome.call_async("windows.thumbnails", &json!({"width": THUMB_REQ_W, "height": THUMB_REQ_H}), move |res| {
            let Some(tv) = weak.upgrade() else { return };
            tv.thumb_busy.set(false);
            let Ok(v) = res else { return };
            let Some(map) = v.get("thumbnails").and_then(Value::as_object).cloned() else { return };
            let mut changed = false;
            {
                let mut cache = tv.thumbs.borrow_mut();
                cache.retain(|k, _| map.contains_key(k));
                for (id, entry) in map {
                    let seq = entry["seq"].as_u64().unwrap_or(0);
                    if cache.get(&id).is_some_and(|t| t.seq == seq) {
                        continue;
                    }
                    let Some(path) = entry["path"].as_str() else { continue };
                    if let Ok(tex) = gdk::Texture::from_filename(path) {
                        cache.insert(
                            id,
                            Thumb {
                                seq,
                                texture: tex,
                                w: entry["width"].as_i64().unwrap_or(THUMB_REQ_W as i64) as i32,
                                h: entry["height"].as_i64().unwrap_or(THUMB_REQ_H as i64) as i32,
                            },
                        );
                        changed = true;
                    }
                }
            }
            if changed && tv.shell.flyouts().is_open("taskview") {
                tv.update_thumbnails();
            }
        });
    }

    /// Swap fresh thumbnail textures into existing cards in place without calling flow.remove_all(),
    /// avoiding card flicker and live-clone resets.
    fn update_thumbnails(self: &Rc<Self>) {
        let thumbs = self.thumbs.borrow();
        let cloned = self.cloned_ids.borrow();
        let mut slots = self.thumb_slots.borrow_mut();
        for (wid, thumb, fallback) in slots.iter_mut() {
            let Some(t) = thumbs.get(wid) else { continue };
            if let Some(pic) = fallback.downcast_ref::<gtk::Picture>() {
                pic.set_paintable(Some(&t.texture));
                pic.set_visible(!cloned.contains(wid));
                continue;
            }
            let pic = gtk::Picture::for_paintable(&t.texture);
            pic.add_css_class("w11-tv-thumb-pic");
            pic.set_content_fit(gtk::ContentFit::Contain);
            pic.set_can_shrink(true);
            pic.set_halign(gtk::Align::Fill);
            pic.set_valign(gtk::Align::Fill);
            pic.set_visible(!cloned.contains(wid));
            if let Some(overlay) = thumb.first_child().and_downcast::<gtk::Overlay>() {
                overlay.remove_overlay(fallback);
                overlay.add_overlay(&pic);
            } else {
                thumb.remove(fallback);
                thumb.append(&pic);
            }
            *fallback = pic.upcast();
        }
    }

    fn touch(&self, list: &[Value]) {
        if let Some(f) = list.iter().find(|w| w["focused"] == true && w["minimized"] != true) {
            self.touch_id(&id_of(f));
        }
    }

    fn touch_id(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let mut mru = self.mru.borrow_mut();
        if mru.first().map(String::as_str) == Some(id) {
            return;
        }
        mru.retain(|x| x != id);
        mru.insert(0, id.to_owned());
        mru.truncate(200);
    }

    fn gather(&self) -> Vec<Value> {
        let mut seen = Vec::<String>::new();
        let answer = self.shell.gnome.call("windows.list", &json!({})).unwrap_or(Value::Null);
        let raw_list: Vec<Value> = answer
            .get("windows")
            .and_then(|w| w.as_array().cloned())
            .or_else(|| answer.as_array().cloned())
            .unwrap_or_default();
        if let Some(ws) = answer.get("activeWorkspace").and_then(Value::as_i64) {
            self.active_ws.set(ws);
        }
        *self.all_wins.borrow_mut() = raw_list.clone();
        let listed = if self.shell.setting("taskView.allDesktops") == true {
            raw_list
        } else {
            let active = desktop_in_use(&raw_list, answer.get("activeWorkspace").and_then(Value::as_i64), &self.mru.borrow());
            on_desktop(raw_list, active)
        };
        let all: Vec<Value> = listed
            .into_iter()
            .filter(|w| {
                let id = id_of(w);
                if id.is_empty() || seen.contains(&id) {
                    return false;
                }
                seen.push(id);
                true
            })
            .collect();
        self.touch(&all);
        let mru = self.mru.borrow();
        let rank = |w: &Value| mru.iter().position(|x| *x == id_of(w)).unwrap_or(usize::MAX);
        let active = |w: &Value| w["focused"] == true && w["minimized"] != true;
        let mut indexed: Vec<(usize, Value)> = all.into_iter().enumerate().collect();
        indexed.sort_by(|(ia, a), (ib, b)| active(b).cmp(&active(a)).then(rank(a).cmp(&rank(b))).then(ia.cmp(ib)));
        indexed.into_iter().map(|(_, w)| w).collect()
    }

    /// Columns and card width for n windows so all cards and the virtual desktop strip fit without scrolling.
    fn layout(&self, n: usize) -> (usize, i32) {
        let n = n.max(1);
        let vw = util::monitor_width(&self.root) as f64;
        let vh = util::monitor_height(&self.root) as f64;
        let avail_w = (vw - 96.0).max(320.0);
        let avail_h = (vh - crate::panel::BAR as f64 - 48.0 - 144.0 - 32.0).max(180.0);
        let gap = 22.0;
        let card_chrome_h = 54.0;
        let max_cols = match n {
            1 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            5..=8 => 4,
            9..=15 => 5,
            _ => 6,
        };
        let min_cols = if n <= 3 { n } else { 2 };
        let mut best = (min_cols, 160i32);
        let mut best_w = 0.0f64;
        for cols in min_cols..=max_cols {
            let rows = n.div_ceil(cols) as f64;
            let max_w_x = (avail_w - gap * (cols as f64 - 1.0)) / cols as f64;
            let max_thumb_h = (avail_h - gap * (rows - 1.0)) / rows - card_chrome_h;
            let max_w_y = max_thumb_h * 1.6 + 12.0;
            let w = max_w_x.min(max_w_y).min(360.0);
            if w > best_w {
                best_w = w;
                best = (cols, w.max(120.0).round() as i32);
            }
        }
        best
    }

    fn title_of(&self, w: &Value) -> String {
        let t = util::str_of(w, "title");
        if !t.is_empty() {
            return t;
        }
        let a = util::str_of(w, "appId");
        if !a.is_empty() { a } else { self.shell.t("Venster", "Window") }
    }

    fn icon_of(w: &Value) -> String {
        let icon = util::str_of(w, "icon");
        if !icon.is_empty() {
            return icon;
        }
        let desktop = util::str_of(w, "desktopId");
        if !desktop.is_empty() {
            return desktop.trim_end_matches(".desktop").to_owned();
        }
        let app = util::str_of(w, "appId");
        if app.is_empty() { "application-x-executable".into() } else { app }
    }

    fn render(self: &Rc<Self>) {
        self.flow.remove_all();
        self.cards.borrow_mut().clear();
        self.thumb_slots.borrow_mut().clear();
        let wins = self.wins.borrow().clone();
        self.empty.set_visible(wins.is_empty());
        self.scroller.set_visible(!wins.is_empty());
        if wins.is_empty() {
            self.clear_clones();
            return;
        }
        let (cols, w) = self.layout(wins.len());
        self.cols.set(cols);
        self.flow.set_min_children_per_line(cols as u32);
        self.flow.set_max_children_per_line(cols as u32);
        let rows = wins.len().div_ceil(cols) as f64;
        let est_h = rows * (((w - 12) as f64) / 1.6 + 54.0) + (rows - 1.0) * 22.0;
        let avail_h = (util::monitor_height(&self.root) as f64 - crate::panel::BAR as f64 - 224.0).max(180.0);
        self.scroller.set_policy(
            gtk::PolicyType::Never,
            if est_h > avail_h + 12.0 { gtk::PolicyType::Automatic } else { gtk::PolicyType::Never },
        );
        self.sel.set(self.sel.get().min(wins.len() - 1));
        let mut cards = Vec::new();
        for (i, win) in wins.iter().enumerate() {
            let card = self.card(i, win, w);
            self.flow.insert(&card, -1);
            if let Some(child) = self.flow.child_at_index(i as i32) {
                child.set_focusable(false);
                child.add_css_class("w11-tv-slot");
            }
            cards.push(card);
        }
        *self.cards.borrow_mut() = cards;
        self.sync_sel();
        self.schedule_clone_sync();
    }

    fn clear_clones(&self) {
        self.clone_seq.set(self.clone_seq.get().wrapping_add(1));
        self.cloned_ids.borrow_mut().clear();
        for (_, _, fallback) in self.thumb_slots.borrow().iter() {
            fallback.set_visible(true);
        }
        if !self.clones_sent.borrow().is_empty() {
            self.clones_sent.borrow_mut().clear();
            self.shell.gnome.send("windows.clones", json!({"surface": "taskview", "slots": []}));
        }
    }

    fn schedule_clone_sync(self: &Rc<Self>) {
        if !self.shell.flyouts().is_open("taskview") {
            return;
        }
        let seq = self.clone_seq.get().wrapping_add(1);
        self.clone_seq.set(seq);
        let weak = Rc::downgrade(self);
        let attempts = Cell::new(0u8);
        self.root.add_tick_callback(move |_, _| {
            let Some(tv) = weak.upgrade() else { return glib::ControlFlow::Break };
            if tv.clone_seq.get() != seq || !tv.shell.flyouts().is_open("taskview") {
                return glib::ControlFlow::Break;
            }
            if tv.context.borrow().is_some() || tv.dragging_card.get() {
                tv.clear_clones();
                return glib::ControlFlow::Break;
            }
            let Some(panel_win) = tv.root.root().and_downcast::<gtk::Window>() else {
                let n = attempts.get().saturating_add(1);
                attempts.set(n);
                return if n < 12 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
            };
            if panel_win.width() <= 0 || panel_win.height() <= 0 || tv.scroller.height() <= 0 || tv.strip_row.height() <= 0 {
                let n = attempts.get().saturating_add(1);
                attempts.set(n);
                return if n < 15 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
            }
            let ready = tv.thumb_slots.borrow().iter().all(|(_, thumb, _)| {
                thumb.width() > 0
                    && thumb.height() > 0
                    && thumb
                        .compute_bounds(&panel_win)
                        .is_some_and(|b| b.width() >= 16.0 && b.height() >= 12.0)
            });
            if !ready {
                let n = attempts.get().saturating_add(1);
                attempts.set(n);
                return if n < 15 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
            }
            tv.send_clones(&panel_win);
            glib::ControlFlow::Break
        });
    }

    fn send_clones(self: &Rc<Self>, panel_win: &gtk::Window) {
        let Some(clip) = self.scroller.compute_bounds(panel_win) else { return };
        let pw = panel_win.width() as f32;
        let ph = panel_win.height() as f32;
        let mut slots = Vec::new();
        for (wid, thumb, _) in self.thumb_slots.borrow().iter() {
            if let Some(b) = thumb.compute_bounds(panel_win)
                && b.width() >= 16.0
                && b.height() >= 12.0
                && b.y() >= clip.y() - 1.0
                && b.y() + b.height() <= clip.y() + clip.height() + 1.0
            {
                let inset = 2.0_f32;
                let w = (b.width() - inset * 2.0).max(1.0);
                let h = (b.height() - inset * 2.0).max(1.0);
                slots.push(json!({
                    "id": wid,
                    "x": b.x() + inset,
                    "y": b.y() + inset,
                    "w": w,
                    "h": h,
                }));
            }
        }
        if !self.thumb_slots.borrow().is_empty() && slots.is_empty() {
            return;
        }
        let payload = json!({
            "surface": "taskview",
            "size": {"w": pw, "h": ph},
            "slots": slots,
        });
        let sig = payload.to_string();
        if *self.clones_sent.borrow() == sig {
            return;
        }
        *self.clones_sent.borrow_mut() = sig;
        let seq = self.clone_seq.get();
        let weak = Rc::downgrade(self);
        self.shell.gnome.call_async("windows.clones", &payload, move |res| {
            let Some(tv) = weak.upgrade() else { return };
            if tv.clone_seq.get() != seq {
                return;
            }
            let Ok(v) = res else { return };
            let cloned: HashSet<String> = v
                .get("cloned")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            *tv.cloned_ids.borrow_mut() = cloned.clone();
            for (wid, _, fallback) in tv.thumb_slots.borrow().iter() {
                fallback.set_visible(!cloned.contains(wid));
            }
        });
    }

    fn card(self: &Rc<Self>, i: usize, win: &Value, w: i32) -> gtk::Box {
        let id = id_of(win);
        let title = self.title_of(win);
        let icon = Self::icon_of(win);
        let pinned = win["pinned"] == true;
        let desktop_id = util::str_of(win, "desktopId");

        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("w11-tv-card");
        card.set_widget_name(&format!("menus-taskview-{id}"));
        card.set_size_request(w, -1);
        card.set_tooltip_text(Some(&title));
        if win["minimized"] == true {
            card.add_css_class("is-minimized");
        }
        if pinned {
            card.add_css_class("is-pinned");
        }

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("w11-tv-head");
        head.set_size_request(-1, 24);
        let small = util::icon(&self.shell, &icon, 16);
        small.set_valign(gtk::Align::Center);
        head.append(&small);
        let label = gtk::Label::new(Some(&title));
        label.add_css_class("w11-tv-title");
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_width_chars(1);
        label.set_max_width_chars(1);
        head.append(&label);
        if pinned {
            let pin = gtk::Button::new();
            pin.add_css_class("w11-tv-pin");
            pin.set_child(Some(&crate::icons::glyph("pin", 12)));
            pin.set_focusable(false);
            pin.set_valign(gtk::Align::Center);
            pin.set_size_request(22, 22);
            pin.set_tooltip_text(Some(&self.shell.t("Van alle bureaubladen losmaken", "Unpin from all desktops")));
            let weak = Rc::downgrade(self);
            let wid = win["id"].clone();
            pin.connect_clicked(move |_| {
                if let Some(tv) = weak.upgrade() {
                    tv.shell.gnome.send("windows.setPinned", json!({"id": wid, "pinned": false}));
                }
            });
            head.append(&pin);
        }
        let close = gtk::Button::new();
        close.add_css_class("w11-tv-close");
        close.set_child(Some(&crate::icons::glyph("close", 12)));
        close.set_focusable(false);
        close.set_valign(gtk::Align::Center);
        close.set_size_request(24, 24);
        close.set_tooltip_text(Some(&self.shell.t("Sluiten", "Close")));
        close.set_widget_name(&format!("menus-taskview-close-{id}"));
        let weak = Rc::downgrade(self);
        close.connect_clicked(move |_| {
            if let Some(tv) = weak.upgrade() {
                tv.do_close(i);
            }
        });
        head.append(&close);
        card.append(&head);

        let thumb_w = (w - 12).max(80);
        let thumb_h = (thumb_w as f64 / 1.6).round() as i32;
        let ratio = thumb_ratio(win);
        let thumb = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thumb.add_css_class("w11-tv-thumb");
        thumb.set_overflow(gtk::Overflow::Hidden);
        thumb.set_valign(gtk::Align::Center);
        thumb.set_halign(gtk::Align::Center);
        // Host fallback textures in an unmeasured Overlay over a fixed spacer so GTK4 Picture's natural size
        // never inflates the card before Clutter.Clone hides it (causing clones to stay offset/oversized).
        let overlay = gtk::Overlay::new();
        overlay.set_overflow(gtk::Overflow::Hidden);
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_size_request(thumb_w, thumb_h);
        overlay.set_child(Some(&spacer));

        let cloned = self.cloned_ids.borrow().contains(&id);
        let fallback: gtk::Widget = if let Some(t) = self.thumbs.borrow().get(&id).cloned() {
            let pic = gtk::Picture::for_paintable(&t.texture);
            pic.add_css_class("w11-tv-thumb-pic");
            pic.set_content_fit(gtk::ContentFit::Contain);
            pic.set_can_shrink(true);
            pic.set_halign(gtk::Align::Fill);
            pic.set_valign(gtk::Align::Fill);
            let _ = (t.w, t.h, ratio);
            pic.upcast()
        } else {
            let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            placeholder.set_halign(gtk::Align::Fill);
            placeholder.set_valign(gtk::Align::Fill);
            let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            bar.add_css_class("w11-tv-thumb-bar");
            bar.set_size_request(-1, 18);
            bar.set_halign(gtk::Align::Fill);
            let marks = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            marks.set_halign(gtk::Align::End);
            marks.set_hexpand(true);
            marks.set_valign(gtk::Align::Center);
            for _ in 0..3 {
                let m = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                m.add_css_class("w11-tv-thumb-mark");
                m.set_size_request(7, 2);
                marks.append(&m);
            }
            bar.append(&marks);
            placeholder.append(&bar);
            let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
            body.set_vexpand(true);
            body.set_valign(gtk::Align::Fill);
            let big_px = (88f64.min(w as f64 * 0.24)).round() as i32;
            let big = util::icon(&self.shell, &icon, big_px);
            big.set_halign(gtk::Align::Center);
            big.set_valign(gtk::Align::Center);
            big.set_vexpand(true);
            body.append(&big);
            placeholder.append(&body);
            placeholder.upcast()
        };
        fallback.set_visible(!cloned);
        overlay.add_overlay(&fallback);
        thumb.append(&overlay);
        self.thumb_slots.borrow_mut().push((id.clone(), thumb.clone(), fallback));
        card.append(&thumb);

        // Left-click: focus window (ignoring hits on Close or Pin buttons).
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        let head_weak = head.downgrade();
        click.connect_released(move |g, _, x, y| {
            let Some(tv) = weak.upgrade() else { return };
            if let (Some(card_w), Some(hw)) = (g.widget(), head_weak.upgrade())
                && let Some(hit) = card_w.pick(x, y, gtk::PickFlags::DEFAULT)
            {
                let mut cur = Some(hit);
                while let Some(c) = cur {
                    if c.is::<gtk::Button>() && (c.is_ancestor(&hw) || c == hw.clone().upcast::<gtk::Widget>()) {
                        return;
                    }
                    cur = c.parent();
                }
            }
            tv.activate(i);
        });
        card.add_controller(click);

        // Right-click: open window actions context menu.
        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let weak = Rc::downgrade(self);
        right.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let (Some(tv), Some(w)) = (weak.upgrade(), g.widget()) else { return };
            tv.sel.set(i);
            tv.sync_sel();
            if let Some(p) = w.compute_point(&tv.root, &gtk::graphene::Point::new(x as f32, y as f32)) {
                tv.open_context(i, p.x() as f64, p.y() as f64);
            }
        });
        card.add_controller(right);

        // Middle-click: close window.
        let middle = gtk::GestureClick::new();
        middle.set_button(2);
        let weak = Rc::downgrade(self);
        middle.connect_released(move |_, _, _, _| {
            if let Some(tv) = weak.upgrade() {
                tv.do_close(i);
            }
        });
        card.add_controller(middle);

        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_enter(move |_, _, _| {
            if let Some(tv) = weak.upgrade() {
                tv.sel.set(i);
                tv.sync_sel();
            }
        });
        card.add_controller(motion);

        // Internal drag source: drag window card onto a virtual desktop pill.
        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        let payload = format!("win:{id}");
        drag.set_content(Some(&gdk::ContentProvider::for_value(&payload.to_value())));
        let weak = Rc::downgrade(self);
        let thumb_tex = self.thumbs.borrow().get(&id).map(|t| t.texture.clone());
        drag.connect_drag_begin(move |src, _| {
            if let Some(tv) = weak.upgrade() {
                tv.dragging_card.set(true);
                tv.close_context();
                tv.clear_clones();
            }
            if let Some(tex) = &thumb_tex {
                src.set_icon(Some(tex), tex.width() / 4, tex.height() / 4);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(tv) = weak.upgrade() {
                tv.dragging_card.set(false);
                tv.schedule_clone_sync();
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_cancel(move |_, _, _| {
            if let Some(tv) = weak.upgrade() {
                tv.dragging_card.set(false);
                tv.schedule_clone_sync();
            }
            false
        });
        card.add_controller(drag);

        // External file drag spring-loading: hover files ~380 ms -> close Task View & focus this window.
        let spring_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
        let drop_motion = gtk::DropControllerMotion::new();
        let weak = Rc::downgrade(self);
        let timer_enter = spring_timer.clone();
        let card_weak = card.downgrade();
        let focus_id = win["id"].clone();
        drop_motion.connect_enter(move |_, _, _| {
            let Some(tv) = weak.upgrade() else { return };
            if tv.dragging_card.get() {
                return;
            }
            if let Some(cw) = card_weak.upgrade() {
                cw.add_css_class("is-drop-hover");
            }
            if let Some(old) = timer_enter.borrow_mut().take() {
                old.remove();
            }
            let weak2 = Rc::downgrade(&tv);
            let slot = timer_enter.clone();
            let cw = card_weak.clone();
            let wid = focus_id.clone();
            let source = glib::timeout_add_local_once(Duration::from_millis(SPRING_MS), move || {
                slot.borrow_mut().take();
                if let Some(c) = cw.upgrade() {
                    c.remove_css_class("is-drop-hover");
                }
                if let Some(tv) = weak2.upgrade()
                    && tv.shell.flyouts().is_open("taskview")
                    && !tv.dragging_card.get()
                {
                    tv.shell.flyouts().close();
                    tv.shell.gnome.send("windows.focus", json!({"id": wid}));
                }
            });
            *timer_enter.borrow_mut() = Some(source);
        });
        let timer_leave = spring_timer.clone();
        let card_weak = card.downgrade();
        drop_motion.connect_leave(move |_| {
            if let Some(old) = timer_leave.borrow_mut().take() {
                old.remove();
            }
            if let Some(cw) = card_weak.upgrade() {
                cw.remove_css_class("is-drop-hover");
            }
        });
        card.add_controller(drop_motion);

        // Quick-drop fallback: dropping files directly on the card before the timer launches with that app.
        let file_drop = gtk::DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE | gdk::DragAction::LINK,
        );
        let timer_drop = spring_timer;
        let weak = Rc::downgrade(self);
        let focus_id = win["id"].clone();
        let card_weak = card.downgrade();
        file_drop.connect_drop(move |_, value, _, _| {
            if let Some(old) = timer_drop.borrow_mut().take() {
                old.remove();
            }
            if let Some(cw) = card_weak.upgrade() {
                cw.remove_css_class("is-drop-hover");
            }
            let Ok(list) = value.get::<gdk::FileList>() else { return false };
            let uris: Vec<String> = list.files().into_iter().map(|f| f.uri().to_string()).collect();
            if uris.is_empty() {
                return false;
            }
            let Some(tv) = weak.upgrade() else { return false };
            tv.shell.flyouts().close();
            if !desktop_id.is_empty() {
                tv.shell.fire("apps.launch", json!({"id": desktop_id, "uris": uris}));
            } else {
                tv.shell.gnome.send("windows.focus", json!({"id": focus_id}));
            }
            true
        });
        card.add_controller(file_drop);

        card
    }

    fn render_desktops(self: &Rc<Self>) {
        util::clear(&self.strip_row);
        let workspaces = self.workspaces.borrow().clone();
        let can_close = workspaces.len() > 1;
        let sp = wallpaper::spec(&self.shell);
        let wp_tex = self.wp_cache.borrow().as_ref().map(|(_, t)| t.clone());
        let all_wins = self.all_wins.borrow().clone();
        let mon_w = util::monitor_width(&self.root).max(1) as f64;
        let mon_h = util::monitor_height(&self.root).max(1) as f64;
        let monitors = crate::panel::strips::monitors();

        for ws in workspaces {
            let idx = ws.index;
            let title = desktop_label(&self.shell, idx, &ws.name);
            let pill = gtk::Box::new(gtk::Orientation::Vertical, 6);
            pill.add_css_class("w11-tv-desk");
            pill.set_widget_name(&format!("menus-taskview-desk-{idx}"));
            if ws.active {
                pill.add_css_class("is-active");
            }

            // Header row: label (double-click to rename) + close button.
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            head.add_css_class("w11-tv-desk-head");
            head.set_size_request(-1, 22);
            let name_stack = gtk::Stack::new();
            name_stack.set_hexpand(true);
            let lbl = gtk::Label::new(Some(&title));
            lbl.add_css_class("w11-tv-desk-name");
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
            lbl.set_max_width_chars(16);
            name_stack.add_named(&lbl, Some("label"));

            let entry = gtk::Entry::new();
            entry.add_css_class("w11-tv-desk-entry");
            entry.set_text(&title);
            name_stack.add_named(&entry, Some("edit"));
            name_stack.set_visible_child_name("label");
            head.append(&name_stack);

            // Double click name to inline-rename.
            let dbl = gtk::GestureClick::new();
            let ns_w = name_stack.downgrade();
            let ent_w = entry.downgrade();
            let title_cur = title.clone();
            dbl.connect_pressed(move |_, n_press, _, _| {
                if n_press == 2
                    && let (Some(ns), Some(ent)) = (ns_w.upgrade(), ent_w.upgrade())
                {
                    ent.set_text(&title_cur);
                    ns.set_visible_child_name("edit");
                    ent.grab_focus();
                    ent.select_region(0, -1);
                }
            });
            lbl.add_controller(dbl);

            let commit = {
                let shell = self.shell.clone();
                let ns_w = name_stack.downgrade();
                move |e: &gtk::Entry| {
                    let text = e.text().to_string();
                    if let Some(ns) = ns_w.upgrade() {
                        ns.set_visible_child_name("label");
                    }
                    shell.gnome.send("workspaces.rename", json!({"index": idx, "name": text}));
                }
            };
            let commit_act = commit.clone();
            entry.connect_activate(move |e| commit_act(e));
            let ek = gtk::EventControllerKey::new();
            let ns_w = name_stack.downgrade();
            let tv_w = Rc::downgrade(self);
            ek.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    if let Some(ns) = ns_w.upgrade() {
                        ns.set_visible_child_name("label");
                    }
                    if let Some(tv) = tv_w.upgrade() {
                        tv.root.grab_focus();
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            entry.add_controller(ek);

            if can_close {
                let close = gtk::Button::new();
                close.add_css_class("w11-tv-desk-close");
                close.set_child(Some(&crate::icons::glyph("close", 10)));
                close.set_focusable(false);
                close.set_size_request(20, 20);
                close.set_tooltip_text(Some(&self.shell.t("Bureaublad sluiten", "Close desktop")));
                let shell = self.shell.clone();
                close.connect_clicked(move |_| {
                    shell.gnome.send("workspaces.close", json!({"index": idx}));
                });
                head.append(&close);
            }
            pill.append(&head);

            // Preview card: wallpaper + proportional mini window rects on this desktop.
            let preview = gtk::Overlay::new();
            preview.add_css_class("w11-tv-desk-preview");
            preview.set_size_request(DESK_W, DESK_H);
            preview.set_overflow(gtk::Overflow::Hidden);

            if let Some(tex) = &wp_tex {
                let pic = gtk::Picture::for_paintable(tex);
                pic.set_content_fit(gtk::ContentFit::Cover);
                pic.set_size_request(DESK_W, DESK_H);
                preview.set_child(Some(&pic));
            } else {
                let bg = gtk::Box::new(gtk::Orientation::Vertical, 0);
                bg.set_size_request(DESK_W, DESK_H);
                let rgba = gdk::RGBA::parse(&sp.color).unwrap_or(gdk::RGBA::new(0.05, 0.17, 0.30, 1.0));
                let area = gtk::DrawingArea::new();
                area.set_content_width(DESK_W);
                area.set_content_height(DESK_H);
                area.set_draw_func(move |_, cr, w, h| {
                    cr.set_source_rgba(rgba.red() as f64, rgba.green() as f64, rgba.blue() as f64, 1.0);
                    cr.rectangle(0.0, 0.0, w as f64, h as f64);
                    let _ = cr.fill();
                });
                bg.append(&area);
                preview.set_child(Some(&bg));
            }

            let ws_wins: Vec<(f64, f64, f64, f64, bool)> = all_wins
                .iter()
                .filter(|w| w["minimized"] != true && (w["pinned"] == true || w["workspace"].as_i64() == Some(idx)))
                .map(|w| preview_geometry(w, &monitors, (mon_w, mon_h)))
                .collect();
            if !ws_wins.is_empty() {
                let mini = gtk::DrawingArea::new();
                mini.set_content_width(DESK_W);
                mini.set_content_height(DESK_H);
                let dark = self.shell.dark();
                mini.set_draw_func(move |_, cr, w, h| {
                    for &(rx, ry, rw, rh, focused) in &ws_wins {
                        let Some((x, mw)) = preview_axis(rx, rw, w, 12.0) else { continue };
                        let Some((y, mh)) = preview_axis(ry, rh, h, 10.0) else { continue };
                        if dark {
                            cr.set_source_rgba(0.18, 0.21, 0.28, if focused { 0.92 } else { 0.72 });
                        } else {
                            cr.set_source_rgba(0.97, 0.98, 1.0, if focused { 0.92 } else { 0.75 });
                        }
                        cr.rectangle(x, y, mw, mh);
                        let _ = cr.fill_preserve();
                        cr.set_source_rgba(1.0, 1.0, 1.0, if focused { 0.45 } else { 0.22 });
                        cr.set_line_width(1.0);
                        let _ = cr.stroke();
                    }
                });
                preview.add_overlay(&mini);
            }
            pill.append(&preview);

            // Click desktop preview -> switch to it (or close if already active).
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            click.connect_released(move |g, _, x, y| {
                let Some(tv) = weak.upgrade() else { return };
                if let Some(w) = g.widget()
                    && let Some(hit) = w.pick(x, y, gtk::PickFlags::DEFAULT)
                    && (hit.has_css_class("w11-tv-desk-close")
                        || hit.parent().is_some_and(|p| p.has_css_class("w11-tv-desk-close"))
                        || has_inline_entry_ancestor(&hit))
                {
                    return;
                }
                if ws.active {
                    tv.shell.flyouts().close();
                } else {
                    tv.shell.gnome.send("workspaces.activate", json!({"index": idx}));
                    if crate::wayland::is_hyprland() { tv.shell.flyouts().close(); }
                }
            });
            pill.add_controller(click);

            // Internal window card drop -> move window to this desktop.
            let win_drop = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
            let pill_weak = pill.downgrade();
            let weak = Rc::downgrade(self);
            win_drop.connect_enter(move |_, _, _| {
                if let Some(p) = pill_weak.upgrade() {
                    p.add_css_class("is-drop-target");
                }
                gdk::DragAction::MOVE
            });
            let pill_weak = pill.downgrade();
            win_drop.connect_leave(move |_| {
                if let Some(p) = pill_weak.upgrade() {
                    p.remove_css_class("is-drop-target");
                }
            });
            let pill_weak = pill.downgrade();
            win_drop.connect_drop(move |_, val, _, _| {
                if let Some(p) = pill_weak.upgrade() {
                    p.remove_css_class("is-drop-target");
                }
                let Ok(s) = val.get::<String>() else { return false };
                let Some(win_id) = s.strip_prefix("win:") else { return false };
                let Some(tv) = weak.upgrade() else { return false };
                tv.shell.gnome.send("windows.moveToWorkspace", json!({"id": win_id, "workspace": idx}));
                true
            });
            pill.add_controller(win_drop);

            // External file drag over non-active desktop -> spring-load switch workspace inside Task View.
            let desk_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
            let desk_motion = gtk::DropControllerMotion::new();
            let weak = Rc::downgrade(self);
            let pill_weak = pill.downgrade();
            let timer_enter = desk_timer.clone();
            desk_motion.connect_enter(move |_, _, _| {
                let Some(tv) = weak.upgrade() else { return };
                if tv.dragging_card.get() || ws.active {
                    return;
                }
                if let Some(p) = pill_weak.upgrade() {
                    p.add_css_class("is-drop-target");
                }
                if let Some(old) = timer_enter.borrow_mut().take() {
                    old.remove();
                }
                let slot = timer_enter.clone();
                let weak2 = Rc::downgrade(&tv);
                let pw = pill_weak.clone();
                let source = glib::timeout_add_local_once(Duration::from_millis(SPRING_MS), move || {
                    slot.borrow_mut().take();
                    if let Some(p) = pw.upgrade() {
                        p.remove_css_class("is-drop-target");
                    }
                    if let Some(tv) = weak2.upgrade()
                        && tv.shell.flyouts().is_open("taskview")
                    {
                        tv.shell.gnome.send("workspaces.activate", json!({"index": idx}));
                    }
                });
                *timer_enter.borrow_mut() = Some(source);
            });
            let pill_weak = pill.downgrade();
            desk_motion.connect_leave(move |_| {
                if let Some(old) = desk_timer.borrow_mut().take() {
                    old.remove();
                }
                if let Some(p) = pill_weak.upgrade() {
                    p.remove_css_class("is-drop-target");
                }
            });
            pill.add_controller(desk_motion);

            self.strip_row.append(&pill);
        }

        // "+ New desktop" pill.
        let new_btn = gtk::Button::new();
        new_btn.add_css_class("w11-tv-desk-new");
        new_btn.set_widget_name("menus-taskview-desk-new");
        new_btn.set_focusable(false);
        new_btn.set_valign(gtk::Align::Start);
        let box_new = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let lbl_new = gtk::Label::new(Some(&self.shell.t("Nieuw bureaublad", "New desktop")));
        lbl_new.add_css_class("w11-tv-desk-name");
        lbl_new.set_xalign(0.0);
        lbl_new.set_size_request(-1, 22);
        let plus_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        plus_box.add_css_class("w11-tv-desk-new-box");
        plus_box.set_size_request(DESK_W, DESK_H);
        let plus = crate::icons::glyph("plus", 22);
        plus.set_halign(gtk::Align::Center);
        plus.set_valign(gtk::Align::Center);
        plus.set_vexpand(true);
        plus_box.append(&plus);
        box_new.append(&lbl_new);
        box_new.append(&plus_box);
        new_btn.set_child(Some(&box_new));
        let shell = self.shell.clone();
        new_btn.connect_clicked(move |_| {
            shell.gnome.send("workspaces.create", json!({"activate": false}));
        });

        // Allow dropping a window card directly onto "+ New desktop".
        let new_drop = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
        let btn_weak = new_btn.downgrade();
        let weak = Rc::downgrade(self);
        new_drop.connect_enter(move |_, _, _| {
            if let Some(b) = btn_weak.upgrade() {
                b.add_css_class("is-drop-target");
            }
            gdk::DragAction::MOVE
        });
        let btn_weak = new_btn.downgrade();
        new_drop.connect_leave(move |_| {
            if let Some(b) = btn_weak.upgrade() {
                b.remove_css_class("is-drop-target");
            }
        });
        let btn_weak = new_btn.downgrade();
        new_drop.connect_drop(move |_, val, _, _| {
            if let Some(b) = btn_weak.upgrade() {
                b.remove_css_class("is-drop-target");
            }
            let Ok(s) = val.get::<String>() else { return false };
            let Some(win_id) = s.strip_prefix("win:") else { return false };
            let Some(tv) = weak.upgrade() else { return false };
            let wid = win_id.to_owned();
            tv.shell.gnome.call_async("workspaces.create", &json!({"activate": false}), move |res| {
                if let Some(idx) = res.ok().and_then(|v| v["createdIndex"].as_i64()) {
                    crate::core::shell().gnome.send("windows.moveToWorkspace", json!({"id": wid, "workspace": idx}));
                }
            });
            true
        });
        new_btn.add_controller(new_drop);

        self.strip_row.append(&new_btn);
    }

    fn open_context(self: &Rc<Self>, i: usize, x: f64, y: f64) {
        let Some(w) = self.wins.borrow().get(i).cloned() else { return };
        let wid = w["id"].clone();
        let maximized = w["maximized"] == true;
        let pinned = w["pinned"] == true;
        let current_ws = w["workspace"].as_i64().unwrap_or(-1);
        let workspaces = self.workspaces.borrow().clone();

        let make_snap = |label: String, edge: &'static str| {
            let shell = self.shell.clone();
            let wid = wid.clone();
            Item::new(label, Icon::Glyph("snap"), move || {
                shell.flyouts().close();
                shell.gnome.send("windows.snap", json!({"id": wid, "edge": edge}));
                shell.gnome.send("windows.focus", json!({"id": wid}));
            })
        };

        let mut items = vec![
            make_snap(self.shell.t("Links uitlijnen", "Snap left"), "left"),
            make_snap(self.shell.t("Rechts uitlijnen", "Snap right"), "right"),
            Item::new(
                if maximized {
                    self.shell.t("Herstellen", "Restore")
                } else {
                    self.shell.t("Maximaliseren", "Maximise")
                },
                Icon::Glyph(if maximized { "restore" } else { "maximize" }),
                {
                    let shell = self.shell.clone();
                    let wid = wid.clone();
                    move || {
                        shell.flyouts().close();
                        shell.gnome.send("windows.toggleMaximize", json!({"id": wid}));
                        shell.gnome.send("windows.focus", json!({"id": wid}));
                    }
                },
            ),
            Item::sep(),
        ];

        let mut pin_item = Item::new(
            self.shell.t("Dit venster weergeven op alle bureaubladen", "Show this window on all desktops"),
            Icon::Glyph(if pinned { "unpin" } else { "pin" }),
            {
                let shell = self.shell.clone();
                let wid = wid.clone();
                move || {
                    shell.gnome.send("windows.setPinned", json!({"id": wid, "pinned": !pinned}));
                }
            },
        );
        pin_item.check = Some(pinned);
        items.push(pin_item);

        let mut move_subs = Vec::new();
        for ws in &workspaces {
            let idx = ws.index;
            let mut sub = Item::new(desktop_label(&self.shell, idx, &ws.name), Icon::Glyph("desktop"), {
                let shell = self.shell.clone();
                let wid = wid.clone();
                move || {
                    shell.gnome.send("windows.moveToWorkspace", json!({"id": wid, "workspace": idx}));
                }
            });
            sub.disabled = !pinned && current_ws == idx;
            move_subs.push(sub);
        }
        move_subs.push(Item::sep());
        move_subs.push(Item::new(self.shell.t("Nieuw bureaublad", "New desktop"), Icon::Glyph("plus"), {
            let shell = self.shell.clone();
            let wid = wid.clone();
            move || {
                let wid = wid.clone();
                shell.gnome.call_async("workspaces.create", &json!({"activate": false}), move |res| {
                    if let Some(idx) = res.ok().and_then(|v| v["createdIndex"].as_i64()) {
                        crate::core::shell().gnome.send("windows.moveToWorkspace", json!({"id": wid, "workspace": idx}));
                    }
                });
            }
        }));
        let mut move_parent = Item::plain(self.shell.t("Verplaatsen naar", "Move to"));
        move_parent.icon = Icon::Glyph("external");
        move_parent.submenu = Some(move_subs);
        items.push(move_parent);

        items.push(Item::sep());
        let weak = Rc::downgrade(self);
        items.push(Item::new(self.shell.t("Sluiten", "Close"), Icon::Glyph("close"), move || {
            if let Some(tv) = weak.upgrade() {
                tv.do_close(i);
            }
        }));

        self.close_context();
        self.clear_clones();
        let pop = gtk::Popover::new();
        pop.add_css_class("w11-strip-menu");
        pop.set_autohide(true);
        pop.set_has_arrow(false);
        pop.set_position(gtk::PositionType::Bottom);
        pop.set_halign(gtk::Align::Start);
        pop.set_parent(&self.root);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1)));

        let stack: Rc<RefCell<Vec<(String, Vec<Item>)>>> = Rc::new(RefCell::new(Vec::new()));
        let box_m = gtk::Box::new(gtk::Orientation::Vertical, 0);
        box_m.add_css_class("w11-mn");
        box_m.set_widget_name("menus-taskview-context");
        box_m.set_focusable(true);
        pop.set_child(Some(&box_m));

        fn build_level(
            shell: &Rc<Shell>,
            pop: &gtk::Popover,
            box_m: &gtk::Box,
            stack: &Rc<RefCell<Vec<(String, Vec<Item>)>>>,
            items: Vec<Item>,
        ) {
            util::clear(box_m);
            let mut rows: Vec<gtk::Button> = Vec::new();
            if let Some((title, _)) = stack.borrow().last().cloned() {
                let back = gtk::Button::new();
                back.add_css_class("w11-mn-item");
                back.add_css_class("w11-mn-back");
                let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                content.append(&crate::icons::glyph("chevron-left", 12));
                let label = gtk::Label::new(Some(&title));
                label.set_xalign(0.0);
                label.set_hexpand(true);
                label.add_css_class("w11-mn-label");
                content.append(&label);
                back.set_child(Some(&content));
                let (s, p, bm, st) = (shell.clone(), pop.clone(), box_m.clone(), stack.clone());
                back.connect_clicked(move |_| {
                    if let Some((_, parent_items)) = st.borrow_mut().pop() {
                        build_level(&s, &p, &bm, &st, parent_items);
                    }
                });
                box_m.append(&back);
                box_m.append(&menu::separator());
                rows.push(back);
            }
            let has_icons = items.iter().any(|x| !matches!(x.icon, Icon::None));
            let has_state = items.iter().any(|x| x.check.is_some());
            if has_state {
                box_m.add_css_class("has-state");
            } else {
                box_m.remove_css_class("has-state");
            }
            let mut last_sep = true;
            let count = items.len();
            for (idx, item) in items.iter().enumerate() {
                if item.separator {
                    if !last_sep && idx + 1 < count {
                        box_m.append(&menu::separator());
                        last_sep = true;
                    }
                    continue;
                }
                last_sep = false;
                let button = menu::row(shell, item, has_icons, has_state, None);
                let (s, p, bm, st) = (shell.clone(), pop.clone(), box_m.clone(), stack.clone());
                let it = item.clone();
                let current = items.clone();
                button.connect_clicked(move |_| {
                    if let Some(sub) = &it.submenu {
                        st.borrow_mut().push((it.label.clone(), current.clone()));
                        build_level(&s, &p, &bm, &st, sub.clone());
                        return;
                    }
                    let act = it.action.clone();
                    p.popdown();
                    if let Some(act) = act {
                        act();
                    }
                });
                box_m.append(&button);
                rows.push(button);
            }
            let rows_focus = rows.clone();
            glib::idle_add_local_once(move || {
                if let Some(b) = rows_focus.iter().find(|b| b.is_sensitive()) {
                    b.grab_focus();
                }
            });
            box_m.set_property("accessible-role", gtk::AccessibleRole::Menu);
        }

        build_level(&self.shell, &pop, &box_m, &stack, items);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (s, p, bm, st) = (self.shell.clone(), pop.clone(), box_m.clone(), stack);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape || key == gdk::Key::Left || key == gdk::Key::BackSpace {
                if let Some((_, parent_items)) = st.borrow_mut().pop() {
                    build_level(&s, &p, &bm, &st, parent_items);
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    p.popdown();
                    return glib::Propagation::Stop;
                }
            }
            if matches!(key, gdk::Key::Up | gdk::Key::Down | gdk::Key::Home | gdk::Key::End) {
                let mut btns = Vec::new();
                let mut child = bm.first_child();
                while let Some(c) = child {
                    child = c.next_sibling();
                    if let Ok(b) = c.downcast::<gtk::Button>() {
                        btns.push(b);
                    }
                }
                if menu::move_focus(&btns, key) {
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        pop.add_controller(keys);

        let weak = Rc::downgrade(self);
        pop.connect_closed(move |p| {
            if let Some(tv) = weak.upgrade() {
                let same = tv.context.borrow().as_ref().is_some_and(|cur| cur == p);
                if same {
                    *tv.context.borrow_mut() = None;
                }
                if tv.shell.flyouts().is_open("taskview") {
                    tv.root.grab_focus();
                    tv.schedule_clone_sync();
                }
            }
            let p = p.clone();
            glib::timeout_add_local_once(Duration::from_millis(50), move || {
                if p.parent().is_some() {
                    p.unparent();
                }
            });
        });
        *self.context.borrow_mut() = Some(pop.clone());
        pop.popup();
    }

    fn close_context(&self) {
        if let Some(p) = self.context.borrow_mut().take() {
            p.popdown();
        }
        if self.shell.flyouts().is_open("taskview") {
            self.root.grab_focus();
        }
    }

    fn sync_sel(&self) {
        let sel = self.sel.get();
        for (i, c) in self.cards.borrow().iter().enumerate() {
            if i == sel { c.add_css_class("is-selected") } else { c.remove_css_class("is-selected") }
        }
    }

    fn activate(&self, i: usize) {
        let Some(w) = self.wins.borrow().get(i).cloned() else { return };
        self.shell.flyouts().close();
        self.shell.gnome.send("windows.focus", json!({"id": w["id"].clone()}));
    }

    fn do_close(self: &Rc<Self>, i: usize) {
        let Some(w) = self.wins.borrow().get(i).cloned() else { return };
        if let Some(card) = self.cards.borrow().get(i) {
            card.add_css_class("is-closing");
            card.set_sensitive(false);
        }
        self.shell.gnome.send("windows.close", json!({"id": w["id"].clone()}));
        let weak = Rc::downgrade(self);
        let id = id_of(&w);
        glib::timeout_add_local_once(Duration::from_millis(180), move || {
            let Some(tv) = weak.upgrade() else { return };
            if !tv.shell.flyouts().is_open("taskview") {
                return;
            }
            tv.wins.borrow_mut().retain(|x| id_of(x) != id);
            tv.render();
            tv.refresh();
        });
    }

    fn refresh(self: &Rc<Self>) {
        let sel_id = self.wins.borrow().get(self.sel.get()).map(id_of);
        let wins = self.gather();
        if let Some(id) = sel_id
            && let Some(i) = wins.iter().position(|w| id_of(w) == id)
        {
            self.sel.set(i);
        }
        let same = {
            let old = self.wins.borrow();
            old.len() == wins.len()
                && old.iter().zip(&wins).all(|(a, b)| {
                    id_of(a) == id_of(b)
                        && a["title"] == b["title"]
                        && a["minimized"] == b["minimized"]
                        && a["pinned"] == b["pinned"]
                        && a["maximized"] == b["maximized"]
                        && a["workspace"] == b["workspace"]
                        && a["icon"] == b["icon"]
                })
        };
        *self.wins.borrow_mut() = wins;
        if same { self.sync_sel() } else { self.render() }
        self.render_desktops();
    }

    fn key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> bool {
        use gdk::Key;
        if key == Key::Escape {
            self.shell.flyouts().close();
            return true;
        }
        let n = self.wins.borrow().len();
        if n == 0 {
            return false;
        }
        let sel = self.sel.get().min(n - 1);
        let cols = self.cols.get().max(1);
        let next = match key {
            Key::Right => (sel + 1) % n,
            Key::Left => (sel + n - 1) % n,
            Key::Down => (sel + cols).min(n - 1),
            Key::Up => sel.saturating_sub(cols),
            Key::Tab | Key::ISO_Left_Tab => {
                if state.contains(gdk::ModifierType::SHIFT_MASK) || key == Key::ISO_Left_Tab {
                    (sel + n - 1) % n
                } else {
                    (sel + 1) % n
                }
            }
            Key::Home => 0,
            Key::End => n - 1,
            Key::Return | Key::KP_Enter | Key::space => {
                self.activate(sel);
                return true;
            }
            Key::Delete | Key::KP_Delete => {
                self.do_close(sel);
                return true;
            }
            Key::Menu => {
                if let Some(card) = self.cards.borrow().get(sel)
                    && let Some(p) = card.compute_point(&self.root, &gtk::graphene::Point::new(24.0, 24.0))
                {
                    self.open_context(sel, p.x() as f64, p.y() as f64);
                }
                return true;
            }
            _ if key == Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK) => {
                if let Some(card) = self.cards.borrow().get(sel)
                    && let Some(p) = card.compute_point(&self.root, &gtk::graphene::Point::new(24.0, 24.0))
                {
                    self.open_context(sel, p.x() as f64, p.y() as f64);
                }
                return true;
            }
            _ => return false,
        };
        self.sel.set(next);
        self.sync_sel();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: &str, workspace: i64, focused: bool, pinned: bool) -> Value {
        json!({"id": id, "workspace": workspace, "focused": focused, "minimized": false, "pinned": pinned})
    }

    #[test]
    fn alt_tab_shows_the_desktop_in_use_unless_all_desktops_is_chosen() {
        let list = vec![win("1", 0, false, false), win("2", 1, true, false), win("3", -1, false, true), win("4", 1, false, false)];
        assert_eq!(desktop_in_use(&list, Some(0), &[]), Some(0));
        assert_eq!(desktop_in_use(&list, None, &["1".into()]), Some(1));
        let mut none_focused = list.clone();
        for w in none_focused.iter_mut() {
            w["focused"] = json!(false);
        }
        assert_eq!(desktop_in_use(&none_focused, None, &["3".into(), "1".into()]), Some(0), "a window on every desktop says nothing");
        assert_eq!(desktop_in_use(&none_focused, None, &[]), None);
        let ids = |v: Vec<Value>| v.iter().map(id_of).collect::<Vec<_>>();
        assert_eq!(ids(on_desktop(list.clone(), Some(1))), ["2", "3", "4"]);
        assert_eq!(ids(on_desktop(list.clone(), Some(0))), ["1", "3"]);
        assert_eq!(ids(on_desktop(list, None)), ["1", "2", "3", "4"], "nothing to go by: every window");
    }

    #[test]
    fn task_view_uses_each_outputs_origin_and_logical_size() {
        let layout = crate::panel::strips::Layout::parse(&json!({"monitors":[
            {"index": 3, "logical":{"x":1920, "y":0, "w":1920, "h":1080}},
            {"index": 9, "logical":{"x":-1280, "y":-720, "w":1280, "h":720}}
        ]})).unwrap();
        let right = json!({"monitor":3, "x":2400, "y":270, "w":960, "h":540});
        let left = json!({"monitor":9, "x":-960, "y":-540, "w":640, "h":360});
        for w in [right, left] {
            let rect = preview_geometry(&w, &layout.monitors, (1920.0, 1080.0));
            assert_eq!(rect, (0.25, 0.25, 0.5, 0.5, false));
        }
    }

    #[test]
    fn task_view_handles_the_right_and_bottom_edges_without_panicking() {
        // Old code clamped a width to [12, 8] when x >= width - 10.
        assert_eq!(preview_axis(1.25, 0.5, 152, 12.0), Some((138.0, 12.0)));
        assert_eq!(preview_axis(1.45, 0.7, 86, 10.0), Some((74.0, 10.0)));
        for extent in 0..=160 {
            for pos in [-2.0, 0.0, 0.5, 0.99, 1.0, 1.5, 3.0] {
                for size in [0.0, 0.00001, 0.5, 1.0, 2.0] {
                    let result = preview_axis(pos, size, extent, 12.0);
                    if extent <= 4 {
                        assert_eq!(result, None);
                    } else {
                        let (start, width) = result.unwrap();
                        assert!(start >= 2.0 && width > 0.0);
                        assert!(start + width <= extent as f64 - 2.0 + 1e-9);
                    }
                }
            }
        }
        assert_eq!(preview_axis(f64::NAN, 1.0, 100, 12.0), None);
    }

    #[test]
    fn workspaces_parse_and_aspect_ratio_clamps() {
        let parsed = parse_workspaces(&json!({
            "active": 1,
            "workspaces": [
                {"index": 0, "active": false, "name": ""},
                {"index": 1, "active": true, "name": "Werk"},
            ]
        }));
        assert_eq!(parsed.0, 1);
        assert_eq!(parsed.1.len(), 2);
        assert_eq!(parsed.1[1].name, "Werk");
        assert!((thumb_ratio(&json!({"w": 1920, "h": 1080})) - 16.0 / 9.0).abs() < 0.01);
        assert_eq!(thumb_ratio(&json!({"w": 100, "h": 500})), 1.15);
    }
}
