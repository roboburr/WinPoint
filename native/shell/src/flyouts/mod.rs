//! Flyouts of the taskbar: one at a time, inside the panel window's overlay, above the strip. While one is open
//! the panel takes the keyboard (panel.keyboard) and input only where the flyout is, plus the strip (panel/mod.rs
//! `Input`); a flyout that covers the monitor (Task View, the power screen) takes it everywhere. A click on another
//! window takes the focus from the panel and closes the flyout, and that click reaches its window (light dismiss,
//! as in Windows 11); so do Start opening, Alt+Tab and an app taking the focus.
pub mod calendar;
pub mod cutout;
pub mod menus;
pub mod notifications;
pub mod power;
pub mod quick;

use crate::core::Shell;
use gtk::cairo::RectangleInt;
use gtk::glib;
use gtk::gsk;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Where a flyout sits above the 48 px strip (12 px from the edges, as in Windows 11).
#[derive(Clone, Copy)]
pub enum Placement {
    BottomRight,
    BottomLeft,
    BottomCenter,
    /// Centred over this x (logical px from the monitor's left edge).
    BottomAt(i32),
    /// Top-left corner at (x, y) in panel window coordinates (clamped to screen).
    TopLeft(i32, i32),
}

pub trait Flyout {
    fn name(&self) -> &'static str;
    fn widget(&self) -> gtk::Widget;
    fn placement(&self) -> Placement {
        Placement::BottomRight
    }
    /// Covers the monitor (Task View, the power screen): the panel takes the input everywhere while it is open, and
    /// a click beside it lands on the dismiss layer. Any other flyout takes input only within its own bounds.
    fn covers_monitor(&self) -> bool {
        false
    }
    /// Stays open when the focus leaves the panel (the power screen while its action runs).
    fn holds_focus(&self) -> bool {
        false
    }
    fn opened(&self) {}
    fn closed(&self) {}
    /// The cards that lie on the compositor's glass while this flyout is open, in `window`'s coordinates where they
    /// come to rest (a slide-in of their own left out: `glass_rise` lets the extension play that along). Empty: none.
    /// By default the shown widgets that carry [`GLASS_CARD`].
    fn glass(&self, window: &gtk::Window) -> Vec<RectangleInt> {
        glass_cards(&self.widget(), window)
    }
    /// How far (px) the cards rise into place as the flyout opens.
    fn glass_rise(&self) -> i32 {
        0
    }
}

/// The CSS class of a flyout's card that lies on glass: the extension blurs what is behind it (nativeBackdrop.flyout)
/// and base.css gives it the glass material while the frame wears `w11-flyout-glass`.
pub const GLASS_CARD: &str = "w11-glass-card";
/// As many cards as the extension takes for one flyout (frostedBridge.js GLASS_AREAS).
const GLASS_CARDS: usize = 4;
/// The corners of a flyout's card (base.css --radius-overlay).
const CARD_RADIUS: f32 = 8.0;

/// The shown widgets under `root` that carry [`GLASS_CARD`] (not those inside one), in `window`'s coordinates.
pub fn glass_cards(root: &gtk::Widget, window: &gtk::Window) -> Vec<RectangleInt> {
    let mut out = Vec::new();
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if !w.is_mapped() {
            continue;
        }
        if w.has_css_class(GLASS_CARD) {
            if let Some(r) = w.compute_bounds(window).as_ref().and_then(covering) {
                out.push(r);
            }
            continue;
        }
        let mut child = w.last_child();
        while let Some(c) = child {
            child = c.prev_sibling();
            todo.push(c);
        }
    }
    out.truncate(GLASS_CARDS);
    out
}

/// The smallest whole-pixel rectangle that covers these bounds (None when they are empty).
pub fn covering(b: &gtk::graphene::Rect) -> Option<RectangleInt> {
    if b.width() <= 0.0 || b.height() <= 0.0 {
        return None;
    }
    let (x, y) = (b.x().floor() as i32, b.y().floor() as i32);
    let (right, bottom) = ((b.x() + b.width()).ceil() as i32, (b.y() + b.height()).ceil() as i32);
    Some(RectangleInt::new(x, y, right - x, bottom - y))
}

/// What the extension was told last about the open flyout's glass: its name, the window's size, the cards.
type Glass = (&'static str, (i32, i32), Vec<RectangleInt>);

/// Where the panel window takes input beside the strip (panel/mod.rs turns it into the input region).
pub enum Input {
    /// The whole window: a flyout that covers the monitor is open.
    Monitor,
    /// These rectangles in window coordinates: the open flyout's frame, the toasts.
    Areas(Vec<gtk::cairo::RectangleInt>),
}

pub struct FlyoutHost {
    window: gtk::ApplicationWindow,
    overlay: gtk::Overlay,
    dismiss: gtk::Box,
    items: RefCell<Vec<(Rc<dyn Flyout>, gtk::Box)>>,
    open: RefCell<Option<&'static str>>,
    listeners: RefCell<Vec<Rc<dyn Fn(bool)>>>,
    /// The panel window had the focus while the open flyout was up (only then does losing it close the flyout).
    focused: Cell<bool>,
    /// Counts the opens, so a focus check that is still waiting belongs to one flyout.
    epoch: Cell<u64>,
    /// One more area that takes input whatever flyout is open: the toasts (notifications.rs).
    extra_input: Cell<Option<gtk::cairo::RectangleInt>>,
    /// The extension puts flyout cards on glass (nativeBackdrop.changed, kind "flyout"): the frames carry
    /// `w11-flyout-glass` for the cards' see-through look, and the open flyout's cards are sent (`sync_glass`).
    glass_on: Cell<bool>,
    /// The cards sent last (None: none, or the extension started anew and knows none).
    glass_sent: RefCell<Option<Glass>>,
    /// A flyout just opened: the next cards sent rise into place with its slide-in.
    glass_rise: Cell<bool>,
    /// The toasts' stack (notifications.rs): its cards lie on glass too, as their own layer ("toasts"), when the
    /// extension offers that (its state's toastGlass).
    toasts: RefCell<Option<gtk::Widget>>,
    toast_glass: Cell<bool>,
    toasts_sent: RefCell<Option<Glass>>,
}

impl FlyoutHost {
    pub fn new(shell: &Rc<Shell>, window: &gtk::ApplicationWindow, overlay: &gtk::Overlay) -> Rc<FlyoutHost> {
        let dismiss = gtk::Box::new(gtk::Orientation::Vertical, 0);
        dismiss.set_hexpand(true);
        dismiss.set_vexpand(true);
        dismiss.set_margin_bottom(crate::panel::BAR);
        dismiss.set_visible(false);
        dismiss.add_css_class("w11-dismiss");
        overlay.add_overlay(&dismiss);
        let host = Rc::new(FlyoutHost {
            window: window.clone(),
            overlay: overlay.clone(),
            dismiss: dismiss.clone(),
            items: RefCell::new(Vec::new()),
            open: RefCell::new(None),
            listeners: RefCell::new(Vec::new()),
            focused: Cell::new(false),
            epoch: Cell::new(0),
            extra_input: Cell::new(None),
            glass_on: Cell::new(false),
            glass_sent: RefCell::new(None),
            glass_rise: Cell::new(false),
            toasts: RefCell::new(None),
            toast_glass: Cell::new(false),
            toasts_sent: RefCell::new(None),
        });
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(&host);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(h) = weak.upgrade() {
                h.close();
            }
        });
        dismiss.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&host);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(h) = weak.upgrade()
                && h.current().is_some()
            {
                h.close();
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        window.add_controller(keys);

        // Light dismiss: the focus leaves the panel (a click on another window, Start, Alt+Tab, an app taking it),
        // the flyout closes. GTK's view first; the extension's windows.focused as well, for a panel that never got
        // the focus. Popovers of a flyout (separate xdg_popups) keep the panel active.
        let weak = Rc::downgrade(&host);
        window.connect_is_active_notify(move |win| {
            let Some(h) = weak.upgrade() else { return };
            if h.current().is_none() {
                return;
            }
            if win.is_active() {
                h.focused.set(true);
            } else if h.focused.get() {
                h.close_after_focus_loss();
            }
        });
        let weak = Rc::downgrade(&host);
        shell.on("windows.focused", move |_, data| {
            if let Some(h) = weak.upgrade()
                && !data["id"].is_null()
                && h.current().is_some()
            {
                h.close_after_focus_loss();
            }
        });
        host
    }

    pub fn register(&self, flyout: Rc<dyn Flyout>) {
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.add_css_class("w11-flyout");
        frame.add_css_class(&format!("w11-flyout-{}", flyout.name()));
        frame.append(&flyout.widget());
        frame.set_visible(false);
        if self.glass_on.get() {
            frame.add_css_class("w11-flyout-glass");
        }
        frame.set_valign(gtk::Align::End);
        frame.set_margin_bottom(crate::panel::BAR + 12);
        match flyout.placement() {
            Placement::BottomRight => {
                frame.set_halign(gtk::Align::End);
                frame.set_margin_end(12);
            }
            Placement::BottomLeft => {
                frame.set_halign(gtk::Align::Start);
                frame.set_margin_start(12);
            }
            Placement::BottomCenter => frame.set_halign(gtk::Align::Center),
            Placement::BottomAt(x) => {
                frame.set_halign(gtk::Align::Start);
                frame.set_margin_start(x.max(12));
            }
            Placement::TopLeft(x, y) => {
                frame.set_halign(gtk::Align::Start);
                frame.set_valign(gtk::Align::Start);
                frame.set_margin_bottom(0);
                frame.set_margin_start(x.max(8));
                frame.set_margin_top(y.max(8));
            }
        }
        self.overlay.add_overlay(&frame);
        self.items.borrow_mut().push((flyout, frame));
    }

    pub fn on_change(&self, f: impl Fn(bool) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    pub fn current(&self) -> Option<&'static str> {
        *self.open.borrow()
    }

    pub fn is_open(&self, name: &str) -> bool {
        self.current() == Some(name)
    }

    pub fn toggle(&self, name: &'static str) {
        if self.is_open(name) { self.close() } else { self.open(name) }
    }

    pub fn open(&self, name: &'static str) {
        if self.is_open(name) {
            return;
        }
        // The name first: an unknown one changes nothing (it used to close the open flyout without telling anyone,
        // which left its input region and the panel's keyboard behind: an invisible wall over the monitor).
        if !self.items.borrow().iter().any(|(f, _)| f.name() == name) {
            eprintln!("winp-shell: no flyout {name}");
            return;
        }
        self.close_quietly();
        let items = self.items.borrow();
        let Some((flyout, frame)) = items.iter().find(|(f, _)| f.name() == name) else { return };
        self.dismiss.set_visible(true);
        frame.set_visible(true);
        *self.open.borrow_mut() = Some(name);
        self.glass_rise.set(true);
        self.epoch.set(self.epoch.get() + 1);
        self.focused.set(self.window.is_active());
        flyout.opened();
        drop(items);
        crate::panel::set_layer_keyboard(true);
        crate::core::shell().gnome.send("panel.keyboard", json!({"exclusive": true}));
        self.notify(true);
        self.window.present();
    }

    /// Re-anchor an open or opening flyout (e.g. a jump list over its button).
    pub fn set_placement_x(&self, name: &str, x: i32) {
        for (f, frame) in self.items.borrow().iter() {
            if f.name() == name {
                frame.set_halign(gtk::Align::Start);
                frame.set_margin_start(x.max(12));
            }
        }
    }

    /// Anchor a top-left flyout (context menu) inside the panel workarea.
    pub fn set_placement_pos(&self, name: &str, x: i32, y: i32) {
        for (f, frame) in self.items.borrow().iter() {
            if f.name() == name {
                frame.set_halign(gtk::Align::Start);
                frame.set_valign(gtk::Align::Start);
                frame.set_margin_bottom(0);
                frame.set_margin_start(x.max(8));
                frame.set_margin_top(y.max(8));
            }
        }
    }

    pub fn window_size(&self) -> (i32, i32) {
        (self.window.width(), self.window.height())
    }

    pub fn close(&self) {
        if self.close_quietly() {
            crate::panel::set_layer_keyboard(false);
            crate::core::shell().gnome.send("panel.keyboard", json!({"exclusive": false}));
            self.notify(false);
        }
    }

    /// Close `name` without releasing the panel keyboard or telling listeners yet, so a replacement menu can open
    /// cleanly right after (resetting `epoch`, placement, glass cards and compositor focus).
    pub fn close_if_open(&self, name: &str) -> bool {
        if self.is_open(name) { self.close_quietly() } else { false }
    }

    /// The focus left the panel: close the open flyout after a short check (as Start does), unless the panel has it
    /// back by then or the flyout holds on to it.
    fn close_after_focus_loss(self: &Rc<Self>) {
        let epoch = self.epoch.get();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(120), move || {
            let Some(h) = weak.upgrade() else { return };
            let Some(name) = h.current() else { return };
            if h.epoch.get() != epoch || h.window.is_active() {
                return;
            }
            if h.items.borrow().iter().any(|(f, _)| f.name() == name && f.holds_focus()) {
                return;
            }
            // GTK's focus can lag the compositor during a quick remap: ask the extension first.
            let shell = crate::core::shell();
            let focused = shell.gnome.call("shell.info", &json!({})).ok().is_some_and(|i| i["panelFocused"] == true);
            if !focused {
                h.close();
            }
        });
    }

    /// What of the panel window takes input beside the strip: the open flyout (all of it for one over the
    /// monitor) and the toasts.
    pub fn input(&self) -> Input {
        let mut areas = Vec::new();
        if let Some(name) = self.current() {
            for (f, frame) in self.items.borrow().iter() {
                if f.name() != name {
                    continue;
                }
                if f.covers_monitor() {
                    return Input::Monitor;
                }
                if let Some(b) = frame.compute_bounds(&self.window) {
                    areas.push(gtk::cairo::RectangleInt::new(
                        b.x().floor() as i32,
                        b.y().floor() as i32,
                        (b.x() + b.width()).ceil() as i32 - b.x().floor() as i32,
                        (b.y() + b.height()).ceil() as i32 - b.y().floor() as i32,
                    ));
                }
            }
        }
        areas.extend(self.extra_input.get());
        Input::Areas(areas)
    }

    /// The toasts' area (None: no toast); the panel takes it into its input region after the next frame.
    pub fn set_extra_input(&self, area: Option<gtk::cairo::RectangleInt>) {
        if self.extra_input.replace(area) != area {
            self.window.queue_draw();
        }
    }

    fn close_quietly(&self) -> bool {
        let Some(name) = self.open.borrow_mut().take() else { return false };
        for (f, frame) in self.items.borrow().iter() {
            if f.name() == name {
                frame.set_visible(false);
                f.closed();
            }
        }
        self.dismiss.set_visible(false);
        // The glass goes now, before the frame without the cards is drawn.
        self.glass_rise.set(false);
        self.drop_glass();
        true
    }

    /// The extension's backdrop state (nativeBackdrop.changed, or its answer to the panel's registration): whether it
    /// puts flyout cards on glass.
    pub fn apply_backdrop(&self, state: &Value) {
        let pid = u64::from(std::process::id());
        let on = state["available"] == true
            && state["windows"].as_array().is_some_and(|ws| {
                ws.iter().any(|w| w["pid"].as_u64() == Some(pid) && w["kind"] == "flyout" && w["blur"] == true)
            });
        self.toast_glass.set(state["toastGlass"] == true);
        self.style_toasts();
        if !(on && self.toast_glass.get()) {
            self.drop_toast_glass();
        }
        if self.glass_on.replace(on) == on {
            self.window.queue_draw();
            return;
        }
        for (_, frame) in self.items.borrow().iter() {
            if on { frame.add_css_class("w11-flyout-glass") } else { frame.remove_css_class("w11-flyout-glass") }
        }
        if !on {
            self.drop_glass();
        }
        self.window.queue_draw();
    }

    /// The extension started anew and knows none of our glass: the next frame tells it again.
    pub fn forget_glass(&self) {
        self.glass_sent.replace(None);
        self.toasts_sent.replace(None);
        self.window.queue_draw();
    }

    /// The toasts' stack (notifications.rs, once it sits in this window): its `w11-glass-card` cards go on glass
    /// beside any open flyout. In its [`cutout::Cutout`] it goes below the flyouts (above the dismiss layer, so a
    /// toast stays clickable while a flyout is open): an open menu over a toast takes the clicks, and the toast
    /// leaves out what lies under the menu's glass card.
    pub fn set_toasts(&self, stack: &gtk::Widget) {
        if self.toasts.borrow().as_ref() == Some(stack) {
            return;
        }
        *self.toasts.borrow_mut() = Some(stack.clone());
        if let Some(cutout) = stack.parent().and_downcast::<cutout::Cutout>()
            && cutout.parent().as_ref() == Some(self.overlay.upcast_ref())
        {
            cutout.insert_after(&self.overlay, Some(&self.dismiss));
            cutout.set_holes(|target| {
                let host = crate::core::shell().flyouts.borrow().clone();
                host.map(|h| h.holes_over_toasts(target)).unwrap_or_default()
            });
        }
        self.style_toasts();
    }

    /// The open flyout's cards on glass, in `target`'s coordinates (the toasts' cutout): none without glass,
    /// where the cards are solid.
    fn holes_over_toasts(&self, target: &gtk::Widget) -> Vec<gsk::RoundedRect> {
        let Some(name) = self.current().filter(|_| self.glass_on.get()) else { return Vec::new() };
        let items = self.items.borrow();
        let Some((flyout, _)) = items.iter().find(|(f, _)| f.name() == name) else { return Vec::new() };
        flyout
            .glass(self.window.upcast_ref())
            .into_iter()
            .filter_map(|r| {
                let at = self.window.compute_point(target, &gtk::graphene::Point::new(r.x() as f32, r.y() as f32))?;
                let rect = gtk::graphene::Rect::new(at.x(), at.y(), r.width() as f32, r.height() as f32);
                Some(gsk::RoundedRect::from_rect(rect, CARD_RADIUS))
            })
            .collect()
    }

    /// The toasts draw again with the open flyout's cards left out (or none left out).
    fn recut_toasts(&self) {
        if let Some(cutout) = self.toasts.borrow().as_ref().and_then(gtk::Widget::parent) {
            cutout.queue_draw();
        }
    }

    fn toasts_on_glass(&self) -> bool {
        self.glass_on.get() && self.toast_glass.get()
    }

    fn style_toasts(&self) {
        if let Some(stack) = self.toasts.borrow().as_ref() {
            if self.toasts_on_glass() {
                stack.add_css_class("w11-flyout-glass")
            } else {
                stack.remove_css_class("w11-flyout-glass")
            }
        }
    }

    /// After a frame of the panel window: where the open flyout's cards on glass are, sent when they came, moved,
    /// changed size or went.
    pub fn sync_glass(&self) {
        self.sync_toast_glass();
        let rise = self.glass_rise.replace(false);
        let name = if self.glass_on.get() { self.current() } else { None };
        let found = name.and_then(|name| {
            let items = self.items.borrow();
            let (f, _) = items.iter().find(|(f, _)| f.name() == name)?;
            let rects = f.glass(self.window.upcast_ref());
            (!rects.is_empty()).then(|| (f.glass_rise(), (name, (self.window.width(), self.window.height()), rects)))
        });
        let Some((rise_px, glass)) = found else {
            self.drop_glass();
            return;
        };
        if self.glass_sent.borrow().as_ref() == Some(&glass) {
            return;
        }
        // The slide (quick.css q-slide-in) began with this frame: GTK starts a CSS animation at the frame time its
        // style changed, the frame that drew the card first. The extension takes its glass along from that time.
        let rise_at = self.window.frame_clock().map(|c| c.frame_time());
        send_glass(&glass, if rise { rise_px } else { 0 }, rise_at.filter(|_| rise));
        *self.glass_sent.borrow_mut() = Some(glass);
        self.recut_toasts();
    }

    fn drop_glass(&self) {
        let sent = self.glass_sent.borrow_mut().take();
        if let Some((name, size, _)) = sent {
            send_glass(&(name, size, Vec::new()), 0, None);
            self.recut_toasts();
        }
    }

    /// After a frame: where the toasts on glass are now (they slide in and out, and move up as one leaves), cut
    /// to the window so no glass reaches a monitor beside it.
    fn sync_toast_glass(&self) {
        let stack = self.toasts.borrow().clone();
        let (w, h) = (self.window.width(), self.window.height());
        let rects: Vec<RectangleInt> = match stack {
            Some(stack) if self.toasts_on_glass() => {
                let screen = RectangleInt::new(0, 0, w, h);
                glass_cards(&stack, self.window.upcast_ref())
                    .into_iter()
                    .filter_map(|r| clip(&r, &screen))
                    .collect()
            }
            _ => Vec::new(),
        };
        if rects.is_empty() {
            self.drop_toast_glass();
            return;
        }
        let glass: Glass = ("toasts", (w, h), rects);
        if self.toasts_sent.borrow().as_ref() == Some(&glass) {
            return;
        }
        send_glass(&glass, 0, None);
        *self.toasts_sent.borrow_mut() = Some(glass);
    }

    fn drop_toast_glass(&self) {
        let sent = self.toasts_sent.borrow_mut().take();
        if let Some((name, size, _)) = sent {
            send_glass(&(name, size, Vec::new()), 0, None);
        }
    }

    fn notify(&self, open: bool) {
        let listeners: Vec<_> = self.listeners.borrow().clone();
        for f in listeners {
            f(open);
        }
    }
}

/// The part of `r` within `to`, if more than a pixel either way.
fn clip(r: &RectangleInt, to: &RectangleInt) -> Option<RectangleInt> {
    let (x0, y0) = (r.x().max(to.x()), r.y().max(to.y()));
    let x1 = (r.x() + r.width()).min(to.x() + to.width());
    let y1 = (r.y() + r.height()).min(to.y() + to.height());
    (x1 - x0 > 1 && y1 - y0 > 1).then(|| RectangleInt::new(x0, y0, x1 - x0, y1 - y0))
}

/// nativeBackdrop.flyout (extension/frostedBridge.js `flyout`): the cards in the panel window's coordinates.
/// `rise_at`: the frame time (us, CLOCK_MONOTONIC) the cards' slide began, with a `rise`.
fn send_glass((name, (w, h), rects): &Glass, rise: i32, rise_at: Option<i64>) {
    let rects: Vec<Value> = rects
        .iter()
        .map(|r| json!({"x": r.x(), "y": r.y(), "w": r.width(), "h": r.height()}))
        .collect();
    crate::core::shell().gnome.send(
        "nativeBackdrop.flyout",
        json!({"pid": std::process::id(), "name": name, "size": {"w": w, "h": h}, "rects": rects, "rise": rise,
               "riseAt": rise_at}),
    );
}

/// Every flyout module registers its flyouts here.
pub fn register_all(shell: &Rc<Shell>) {
    quick::register(shell);
    notifications::register(shell);
    calendar::register(shell);
    menus::register(shell);
    power::register(shell);
}
