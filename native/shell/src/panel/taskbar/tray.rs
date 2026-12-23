//! The notification area (tray.js): the StatusNotifierItem icons of apps in the background, from the backend's
//! tray.list and tray.changed, and the "^" chevron that opens the overflow flyout "tray". Which icon goes where:
//! settings taskbar.tray {hiddenMenu, shown, order}; Passive items are not shown. Left click: Activate (an
//! ItemIsMenu item or a `fallback: "menu"` answer opens the menu); middle: SecondaryActivate; wheel: Scroll;
//! right click: the app's dbusmenu (tray.menu) on frosted glass via menus::tray::item_menu, else ContextMenu.
use super::util;
use crate::core::Shell;
use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_COLS: usize = 5;

struct TrayButton {
    button: gtk::Button,
    image: gtk::Image,
    overlay_img: gtk::Image,
    dot: gtk::Box,
    status: RefCell<String>,
}

pub struct Tray {
    shell: Rc<Shell>,
    pub area: gtk::Box,
    chevron: gtk::Button,
    list: gtk::Box,
    supported: Cell<bool>,
    items: RefCell<Vec<Value>>,
    changed_seq: Cell<u64>,
    buttons: RefCell<HashMap<String, Rc<TrayButton>>>,
    overflow_count: Cell<usize>,
    wheel: Cell<f64>,
    bar_dragging: Cell<bool>,
    overflow_dragging: Cell<bool>,
}

thread_local! {
    static TRAY: RefCell<Option<Rc<Tray>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&Rc<Tray>) -> R) -> Option<R> {
    let t = TRAY.with(|x| x.borrow().clone());
    t.map(|t| f(&t))
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned()
}

fn tooltip_of(x: &Value) -> String {
    let title = {
        let t = s(&x["tooltip"], "title");
        let t = if t.trim().is_empty() { s(x, "title") } else { t };
        let t = if t.trim().is_empty() { s(x, "appName") } else { t };
        t.trim().to_owned()
    };
    let text = s(&x["tooltip"], "text").trim().to_owned();
    if !text.is_empty() && text != title {
        if title.is_empty() { text } else { format!("{title}\n{text}") }
    } else if !title.is_empty() {
        title
    } else {
        s(x, "appName")
    }
}

pub fn build(shell: &Rc<Shell>, strip: &gtk::Widget) -> gtk::Box {
    let area = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    area.add_css_class("w11-ni-area");
    area.set_valign(gtk::Align::Center);
    area.set_visible(false);
    let chevron = super::edge::button();
    chevron.add_css_class("w11-tb-btn");
    chevron.add_css_class("w11-ni-chevron");
    chevron.add_css_class("w11-tb-hit");
    chevron.set_widget_name("tb-tray-chevron");
    let chev = crate::icons::glyph("chevron-up", 16);
    chev.add_css_class("w11-ni-chevron-ico");
    chevron.set_child(Some(&chev));
    chevron.set_visible(false);
    chevron.connect_clicked(|b| {
        let b = b.clone();
        with(move |t| t.toggle_overflow(&b));
    });
    let list = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    list.add_css_class("w11-ni-list");
    crate::flyouts::menus::tray::attach_drop_target(&chevron, |key| {
        with(|t| crate::flyouts::menus::tray::apply_move(&t.shell, &t.items.borrow(), &key, Some(false), None))
            .unwrap_or(false)
    });
    crate::flyouts::menus::tray::attach_drop_target(&list, |key| {
        with(|t| crate::flyouts::menus::tray::apply_move(&t.shell, &t.items.borrow(), &key, Some(true), None))
            .unwrap_or(false)
    });
    area.append(&chevron);
    area.append(&list);

    let tray = Rc::new(Tray {
        shell: shell.clone(),
        area: area.clone(),
        chevron,
        list,
        supported: Cell::new(false),
        items: RefCell::new(Vec::new()),
        changed_seq: Cell::new(0),
        buttons: RefCell::new(HashMap::new()),
        overflow_count: Cell::new(0),
        wheel: Cell::new(0.0),
        bar_dragging: Cell::new(false),
        overflow_dragging: Cell::new(false),
    });
    TRAY.with(|x| *x.borrow_mut() = Some(tray.clone()));
    tray.update_texts();

    shell.on("tray.changed", |_, d| {
        with(|t| {
            t.changed_seq.set(t.changed_seq.get() + 1);
            t.supported.set(true);
            t.set_items(d["items"].as_array().cloned().unwrap_or_default());
        });
    });
    shell.on("tray.stale", |_, d| {
        let id = s(d, "id");
        if !id.is_empty() {
            with(|t| t.remove_item(&id));
            load();
        }
    });
    shell.on("backend.ready", |_, _| load());
    shell.on("tray.status", |_, d| {
        with(|t| {
            let was = t.supported.get();
            let now = d["supported"] == true;
            t.supported.set(now);
            if now && !was {
                load();
            } else if !now {
                t.set_items(Vec::new());
            }
        });
    });
    let _ = strip;
    load();
    area
}

fn load() {
    let Some((shell, seq)) = with(|t| (t.shell.clone(), t.changed_seq.get())) else { return };
    shell.call("tray.list", json!({}), move |r| {
        with(|t| match r {
            Ok(v) => {
                let supported = v["supported"] == true;
                t.supported.set(supported);
                // a tray.changed that came in meanwhile is newer than this snapshot
                if !supported || t.changed_seq.get() == seq {
                    t.set_items(if supported { v["items"].as_array().cloned().unwrap_or_default() } else { Vec::new() });
                } else {
                    t.render();
                }
            }
            Err(_) => {
                t.supported.set(false);
                t.set_items(Vec::new());
            }
        });
    });
}

/// Settings (`data`, core::touches) or the language changed: the texts by the language, the icons by where they go
/// (hiddenMenu, shown, order). taskbar.tray.known, which the backend writes for every new icon, is none of these.
pub fn settings_changed(data: &Value, lang_changed: bool) {
    with(|t| {
        if lang_changed {
            t.update_texts();
        }
        if lang_changed
            || crate::core::touches(data, &["taskbar.tray.hiddenMenu", "taskbar.tray.shown", "taskbar.tray.order"])
        {
            t.render();
        }
    });
}

/// The tray overflow flyout opened or closed: the chevron turns over.
pub fn sync_active(open: bool) {
    with(|t| util::set_class(&t.chevron, "is-active", open));
}

/// An overflow tray icon drag began or ended: show a drop slot on the taskbar list.
pub fn set_overflow_dragging(active: bool) {
    with(|t| {
        if t.overflow_dragging.replace(active) != active {
            util::set_class(&t.list, "is-drop-ready", active);
            super::tray_resized();
        }
    });
}

/// A taskbar tray icon drag began or ended: reveal the `^` chevron as a drop target.
pub fn set_bar_dragging(active: bool) {
    with(|t| {
        if t.bar_dragging.replace(active) != active {
            t.render();
        }
    });
}

impl Tray {
    fn update_texts(&self) {
        let tip = self.shell.t("Verborgen pictogrammen weergeven", "Show hidden icons");
        self.chevron.set_tooltip_text(Some(&tip));
        let items = self.items.borrow().clone();
        for x in &items {
            if let Some(b) = self.buttons.borrow().get(&s(x, "id")) {
                self.update_button(b, x);
            }
        }
    }

    fn set_items(&self, list: Vec<Value>) {
        *self.items.borrow_mut() = list.into_iter().filter(|x| x.get("id").is_some_and(|i| !i.is_null())).collect();
        self.render();
    }

    fn remove_item(&self, id: &str) {
        let before = self.items.borrow().len();
        self.items.borrow_mut().retain(|x| s(x, "id") != id);
        if self.items.borrow().len() != before {
            self.changed_seq.set(self.changed_seq.get() + 1);
            self.render();
        }
    }

    /// (hiddenMenu, on the taskbar, in the overflow)
    fn arrange(&self) -> (bool, Vec<Value>, Vec<Value>) {
        let p = self.shell.setting("taskbar.tray");
        let strings = |v: &Value| -> Vec<String> {
            v.as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
        };
        let hidden_menu = p["hiddenMenu"] != false;
        let shown = strings(&p["shown"]);
        let order = strings(&p["order"]);
        let mut sorted: Vec<(usize, usize, Value)> = self
            .items
            .borrow()
            .iter()
            .filter(|x| x["status"] != "passive")
            .enumerate()
            .map(|(i, x)| {
                let key = s(x, "key");
                let r = order.iter().position(|k| k == &key).unwrap_or(order.len() + i);
                (r, i, x.clone())
            })
            .collect();
        sorted.sort_by_key(|(r, i, _)| (*r, *i));
        let sorted: Vec<Value> = sorted.into_iter().map(|(_, _, x)| x).collect();
        if !hidden_menu {
            return (false, sorted, Vec::new());
        }
        let (bar, overflow): (Vec<Value>, Vec<Value>) = sorted.into_iter().partition(|x| shown.contains(&s(x, "key")));
        (true, bar, overflow)
    }

    fn render(&self) {
        let supported = self.supported.get();
        let (hidden_menu, bar, overflow) = if supported { self.arrange() } else { (true, Vec::new(), Vec::new()) };
        self.area.set_visible(supported);
        let drag_bar = supported && hidden_menu && self.bar_dragging.get();
        let want_chevron = supported && hidden_menu && (!overflow.is_empty() || drag_bar);
        self.overflow_count.set(overflow.len());
        util::set_class(&self.chevron, "is-drop-ready", drag_bar);
        util::set_class(&self.list, "is-drop-ready", supported && self.overflow_dragging.get());
        // reconcile the taskbar's icons
        let wanted: Vec<String> = bar.iter().map(|x| s(x, "id")).collect();
        let stale: Vec<String> = self.buttons.borrow().keys().filter(|k| !wanted.contains(k)).cloned().collect();
        for k in stale {
            let b = self.buttons.borrow_mut().remove(&k);
            if let Some(b) = b {
                self.list.remove(&b.button);
            }
        }
        let mut prev: Option<gtk::Widget> = None;
        for x in &bar {
            let id = s(x, "id");
            let existing = self.buttons.borrow().get(&id).cloned();
            let b = match existing {
                Some(b) => b,
                None => {
                    let b = self.make_button(&id);
                    self.list.append(&b.button);
                    util::flash_class(&b.button, "is-entering", 260);
                    self.buttons.borrow_mut().insert(id.clone(), b.clone());
                    b
                }
            };
            self.update_button(&b, x);
            self.list.reorder_child_after(&b.button, prev.as_ref());
            prev = Some(b.button.clone().upcast());
        }
        self.chevron.set_visible(want_chevron);
        let flyouts = self.shell.flyouts.borrow().clone();
        if let Some(f) = flyouts
            && f.is_open("tray")
            && !want_chevron
        {
            f.close();
        }
        crate::flyouts::menus::tray::prune_open(&self.items.borrow());
        super::tray_resized();
    }

    fn item(&self, id: &str) -> Option<Value> {
        self.items.borrow().iter().find(|x| s(x, "id") == id).cloned()
    }

    fn make_button(&self, id: &str) -> Rc<TrayButton> {
        let button = super::edge::button();
        button.add_css_class("w11-tb-btn");
        button.add_css_class("w11-ni-item");
        button.add_css_class("w11-tb-hit");
        let overlay = gtk::Overlay::new();
        overlay.add_css_class("w11-ni-ico");
        let image = gtk::Image::new();
        image.set_pixel_size(16);
        image.add_css_class("w11-ni-img");
        overlay.set_child(Some(&image));
        let overlay_img = gtk::Image::new();
        overlay_img.set_pixel_size(10);
        overlay_img.set_halign(gtk::Align::End);
        overlay_img.set_valign(gtk::Align::End);
        overlay_img.add_css_class("w11-ni-overlay");
        overlay_img.set_visible(false);
        overlay_img.set_can_target(false);
        overlay.add_overlay(&overlay_img);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("w11-ni-dot");
        dot.set_halign(gtk::Align::End);
        dot.set_valign(gtk::Align::Start);
        dot.set_visible(false);
        dot.set_can_target(false);
        overlay.add_overlay(&dot);
        button.set_child(Some(&overlay));

        let k = id.to_owned();
        button.connect_clicked(move |b| {
            let b = b.clone();
            let k = k.clone();
            with(move |t| t.on_click(&k, &b));
        });
        let middle = gtk::GestureClick::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        let k = id.to_owned();
        middle.connect_released(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let Some(w) = g.widget() else { return };
            let (px, py) = util::window_point(&w, x, y);
            with(|t| crate::flyouts::menus::tray_fire(&t.shell, "tray.secondaryActivate", &k, json!({"id": k, "x": px, "y": py})));
        });
        button.add_controller(middle);
        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let k = id.to_owned();
        right.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let Some(w) = g.widget() else { return };
            let (px, py) = util::window_point(&w, x, y);
            let k = k.clone();
            with(move |t| {
                if let Some(f) = t.shell.flyouts.borrow().clone()
                    && f.is_open("tray")
                {
                    f.close();
                }
                if let Some(item) = t.item(&k) {
                    t.open_item_menu(&item, px, py);
                }
            });
        });
        button.add_controller(right);
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let k = id.to_owned();
        scroll.connect_scroll(move |c, dx, dy| {
            let shift = c.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
            let horizontal = shift || dx.abs() > dy.abs();
            let raw = if dx.abs() > dy.abs() { dx } else { dy };
            with(|t| {
                let acc = t.wheel.get() + raw;
                let notches = acc.trunc();
                t.wheel.set(acc - notches);
                if notches != 0.0 {
                    crate::flyouts::menus::tray_fire(
                        &t.shell,
                        "tray.scroll",
                        &k,
                        json!({"id": k, "delta": (-notches * 120.0) as i64,
                            "orientation": if horizontal { "horizontal" } else { "vertical" }}),
                    );
                }
            });
            glib::Propagation::Stop
        });
        button.add_controller(scroll);
        let k = id.to_owned();
        let k_drop = id.to_owned();
        crate::flyouts::menus::tray::attach_drag_source(
            &button,
            &overlay,
            move || {
                with(|t| t.item(&k).map(|x| crate::flyouts::menus::tray::item_key(&x)).filter(|s| !s.is_empty()))
                    .flatten()
            },
            |active| {
                with(|t| {
                    if t.bar_dragging.replace(active) != active {
                        t.render();
                    }
                });
            },
        );
        crate::flyouts::menus::tray::attach_drop_target(&button, move |src_key| {
            with(|t| {
                let target_key = t.item(&k_drop).map(|x| crate::flyouts::menus::tray::item_key(&x)).filter(|s| !s.is_empty());
                crate::flyouts::menus::tray::apply_move(
                    &t.shell,
                    &t.items.borrow(),
                    &src_key,
                    Some(true),
                    target_key.as_deref(),
                )
            })
            .unwrap_or(false)
        });

        Rc::new(TrayButton { button, image, overlay_img, dot, status: RefCell::new(String::new()) })
    }

    fn update_button(&self, b: &TrayButton, x: &Value) {
        let key = s(x, "key");
        b.button.set_widget_name(&format!("tb-tray-{}", if key.is_empty() { s(x, "id") } else { key }));
        let tip = tooltip_of(x);
        let att = x["status"] == "attention";
        b.button.set_tooltip_text(Some(&tip));
        util::set_class(&b.button, "is-attention", att);
        let attention_icon = s(x, "attentionIcon");
        let src = [if att { attention_icon.clone() } else { String::new() }, s(x, "icon"), s(x, "appIcon")]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        if src.is_empty() {
            b.image.set_icon_name(Some("application-x-executable"));
        } else {
            util::set_icon(&self.shell, &b.image, &src, 16, false);
        }
        let overlay = s(x, "overlayIcon");
        b.overlay_img.set_visible(!overlay.is_empty());
        if !overlay.is_empty() {
            util::set_icon(&self.shell, &b.overlay_img, &overlay, 10, false);
        }
        b.dot.set_visible(att && attention_icon.is_empty());
        let was = b.status.replace(s(x, "status"));
        if att && !was.is_empty() && was != "attention" {
            util::flash_class(&b.image, "is-pulse", 620);
        }
    }

    fn toggle_overflow(&self, chevron: &gtk::Button) {
        let Some(f) = self.shell.flyouts.borrow().clone() else { return };
        crate::start::dismiss();
        if f.is_open("tray") {
            f.close();
            return;
        }
        super::before_flyout();
        // centred above the chevron: 40 px cells, at most 5 per row, 4 px padding
        let cols = self.overflow_count.get().clamp(1, MAX_COLS) as i32;
        let width = cols * 40 + 10;
        let x = util::window_point(chevron, chevron.width() as f64 / 2.0, 0.0).0;
        f.set_placement_x("tray", x - width / 2);
        f.open("tray");
    }

    fn on_click(&self, id: &str, button: &gtk::Button) {
        crate::start::dismiss();
        let Some(x) = self.item(id) else { return };
        let (px, py) = util::window_point(button, button.width() as f64 / 2.0, button.height() as f64 / 2.0);
        if x["itemIsMenu"] == true {
            if let Some(f) = self.shell.flyouts.borrow().clone()
                && f.is_open("tray")
            {
                f.close();
            }
            self.open_item_menu(&x, px, py);
            return;
        }
        if let Some(f) = self.shell.flyouts.borrow().clone()
            && f.is_open("tray")
        {
            f.close();
        }
        let id2 = id.to_owned();
        self.shell.call_code("tray.activate", json!({"id": id, "x": px, "y": py}), move |r| match r {
            Ok(v) if v["fallback"] == "menu" => {
                with(|t| {
                    if let Some(item) = t.item(&id2) {
                        t.open_item_menu(&item, px, py);
                    }
                });
            }
            Ok(_) => {}
            Err((code, _)) if code == "not_found" => {
                crate::core::shell().emit("tray.stale", &json!({"id": id2}));
            }
            Err((_, e)) => eprintln!("winp-shell: tray.activate: {e}"),
        });
    }

    /// The app's dbusmenu on frosted glass (`menus::tray::item_menu`), else its own ContextMenu.
    fn open_item_menu(&self, x: &Value, px: i32, py: i32) {
        crate::flyouts::menus::tray::item_menu(&self.shell, x, px, py);
    }
}
