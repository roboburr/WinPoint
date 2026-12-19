//! Start's own menus (tile and app menus, the user and power menus, search result menus), drawn inside the Start
//! window like the HTML's in-page context menus: a layer over the menu that closes on a click outside.
//! In transparent mode, each menu captures and Gaussian-blurs the Start panel underneath it (matching `win11-kit`'s
//! `FrostedBackdrop`) so underlying labels do not bleed sharply through the Acrylic sheen.
use gtk::gdk;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const BLUR_RADIUS: f32 = 36.0;
const BLUR_PAD: f32 = 44.0;
const CORNER_RADIUS: f32 = 8.0;
const POS_DRIFT_PX: f32 = 2.0;

#[derive(Clone)]
struct CapturedScene {
    panel: glib::WeakRef<gtk::Widget>,
    node: gsk::RenderNode,
    lw: f32,
    lh: f32,
}

#[derive(Clone)]
struct CachedBlur {
    rx: f32,
    ry: f32,
    w: f32,
    h: f32,
    scale: f32,
    texture: gdk::Texture,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct MenuBackdrop {
        pub(super) scene: RefCell<Option<CapturedScene>>,
        pub(super) cached: RefCell<Option<CachedBlur>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MenuBackdrop {
        const NAME: &'static str = "Win11ShellStartMenuBackdrop";
        type Type = super::MenuBackdrop;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MenuBackdrop {}

    impl WidgetImpl for MenuBackdrop {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            if w <= 1.0 || h <= 1.0 || !is_frosted_active(widget.upcast_ref()) {
                return;
            }
            let Some(scene) = self.scene.borrow().clone() else { return };
            let Some(panel) = scene.panel.upgrade() else { return };
            let Some(pt) = widget.compute_point(&panel, &graphene::Point::new(0.0, 0.0)) else { return };
            let (rx, ry) = (pt.x(), pt.y());
            let scale = widget.scale_factor().max(1) as f32;

            let reuse = self.cached.borrow().as_ref().is_some_and(|c| {
                (c.w - w).abs() < 0.5
                    && (c.h - h).abs() < 0.5
                    && (c.scale - scale).abs() < 0.01
                    && (c.rx - rx).abs() <= POS_DRIFT_PX
                    && (c.ry - ry).abs() <= POS_DRIFT_PX
            });

            if !reuse {
                let display = WidgetExt::display(&*widget);
                if let Some(texture) = render_blurred(&scene.node, scene.lw, scene.lh, rx, ry, w, h, scale, &display) {
                    *self.cached.borrow_mut() = Some(CachedBlur { rx, ry, w, h, scale, texture });
                } else {
                    *self.cached.borrow_mut() = None;
                }
            }

            if let Some(cached) = self.cached.borrow().as_ref() {
                let rr = gsk::RoundedRect::from_rect(graphene::Rect::new(0.0, 0.0, w, h), CORNER_RADIUS);
                snapshot.push_rounded_clip(&rr);
                snapshot.append_texture(&cached.texture, &graphene::Rect::new(0.0, 0.0, w, h));
                snapshot.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct MenuBackdrop(ObjectSubclass<imp::MenuBackdrop>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MenuBackdrop {
    fn new(scene: Option<CapturedScene>) -> Self {
        let obj: Self = glib::Object::new();
        obj.add_css_class("w11-smenu-backdrop");
        obj.set_can_target(false);
        obj.set_focusable(false);
        *obj.imp().scene.borrow_mut() = scene;
        obj
    }

    fn invalidate(&self) {
        *self.imp().cached.borrow_mut() = None;
        self.queue_draw();
    }

    fn clear(&self) {
        *self.imp().scene.borrow_mut() = None;
        *self.imp().cached.borrow_mut() = None;
        self.queue_draw();
    }
}

fn is_frosted_active(widget: &gtk::Widget) -> bool {
    let Some(root) = widget.root() else { return false };
    let w: &gtk::Widget = root.upcast_ref();
    w.has_css_class("w11-transparent") && !w.has_css_class("w11-high-contrast")
}

fn capture_panel(overlay: &gtk::Overlay) -> Option<CapturedScene> {
    let panel = overlay.child()?;
    if !is_frosted_active(overlay.upcast_ref()) {
        return None;
    }
    let (lw, lh) = (panel.width(), panel.height());
    if lw <= 0 || lh <= 0 {
        return None;
    }
    let paintable = gtk::WidgetPaintable::new(Some(&panel));
    let snap = gtk::Snapshot::new();
    paintable.snapshot(&snap, lw as f64, lh as f64);
    let node = snap.to_node()?;
    Some(CapturedScene { panel: panel.downgrade(), node, lw: lw as f32, lh: lh as f32 })
}

#[allow(clippy::too_many_arguments)]
fn render_blurred(
    node: &gsk::RenderNode,
    lw: f32,
    lh: f32,
    rx: f32,
    ry: f32,
    w: f32,
    h: f32,
    scale: f32,
    display: &gdk::Display,
) -> Option<gdk::Texture> {
    let snap = gtk::Snapshot::new();
    snap.scale(scale, scale);
    snap.push_blur(BLUR_RADIUS as f64);
    snap.push_clip(&graphene::Rect::new(-BLUR_PAD, -BLUR_PAD, w + 2.0 * BLUR_PAD, h + 2.0 * BLUR_PAD));
    snap.translate(&graphene::Point::new(-rx, -ry));
    snap.push_clip(&graphene::Rect::new(0.0, 0.0, lw, lh));
    snap.append_node(node);
    snap.pop();
    snap.pop();
    snap.pop();
    let blur_node = snap.to_node()?;
    let renderer = gsk::CairoRenderer::new();
    renderer.realize_for_display(display).ok()?;
    let viewport = graphene::Rect::new(0.0, 0.0, (w * scale).ceil(), (h * scale).ceil());
    let tex = renderer.render_texture(&blur_node, Some(&viewport));
    renderer.unrealize();
    Some(tex)
}

pub enum Item {
    Header(String),
    Separator,
    Action { label: String, glyph: &'static str, name: String, enabled: bool, tooltip: Option<String>, run: Rc<dyn Fn()> },
}

impl Item {
    pub fn action(label: String, glyph: &'static str, name: &str, run: impl Fn() + 'static) -> Item {
        Item::Action { label, glyph, name: name.to_owned(), enabled: true, tooltip: None, run: Rc::new(run) }
    }

    pub fn disabled(label: String, glyph: &'static str, name: &str, tooltip: Option<String>) -> Item {
        Item::Action { label, glyph, name: name.to_owned(), enabled: false, tooltip, run: Rc::new(|| {}) }
    }
}

#[derive(Clone)]
pub enum Anchor {
    /// At a point inside this widget (a right click).
    At(gtk::Widget, f64, f64),
    /// Above this widget, left-aligned (false) or centred (true).
    Above(gtk::Widget, bool),
    /// Below the top-left corner of this widget (keyboard menu key).
    Over(gtk::Widget),
}

pub struct MenuLayer {
    overlay: gtk::Overlay,
    layer: gtk::Fixed,
    frame: RefCell<Option<gtk::Overlay>>,
    backdrop: RefCell<Option<MenuBackdrop>>,
    menu: RefCell<Option<gtk::Box>>,
    anchor: RefCell<Option<Anchor>>,
}

impl MenuLayer {
    pub fn new(overlay: &gtk::Overlay) -> Rc<MenuLayer> {
        let layer = gtk::Fixed::new();
        layer.set_hexpand(true);
        layer.set_vexpand(true);
        layer.set_visible(false);
        layer.add_css_class("w11-smenu-layer");
        overlay.add_overlay(&layer);
        let me = Rc::new(MenuLayer {
            overlay: overlay.clone(),
            layer: layer.clone(),
            frame: RefCell::new(None),
            backdrop: RefCell::new(None),
            menu: RefCell::new(None),
            anchor: RefCell::new(None),
        });
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = Rc::downgrade(&me);
        click.connect_pressed(move |gesture, _, x, y| {
            let Some(me) = weak.upgrade() else { return };
            let inside = me
                .frame
                .borrow()
                .as_ref()
                .and_then(|m| m.compute_bounds(&me.layer))
                .is_some_and(|b| b.contains_point(&graphene::Point::new(x as f32, y as f32)));
            if !inside {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                me.close();
            }
        });
        layer.add_controller(click);
        me
    }

    pub fn is_open(&self) -> bool {
        self.menu.borrow().is_some()
    }

    pub fn close(&self) -> bool {
        let Some(frame) = self.frame.borrow_mut().take() else { return false };
        self.menu.borrow_mut().take();
        if let Some(backdrop) = self.backdrop.borrow_mut().take() {
            backdrop.clear();
        }
        self.anchor.borrow_mut().take();
        self.layer.remove(&frame);
        self.layer.set_visible(false);
        true
    }

    /// Show a menu; returns its box so late items (software removal) can be added.
    pub fn show(self: &Rc<Self>, items: Vec<Item>, anchor: Anchor) -> gtk::Box {
        self.close();
        let scene = capture_panel(&self.overlay);
        let frame = gtk::Overlay::new();
        frame.add_css_class("w11-smenu");
        let backdrop = MenuBackdrop::new(scene);
        frame.set_child(Some(&backdrop));

        let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
        menu.add_css_class("w11-smenu-items");
        for item in items {
            menu.append(&self.widget(item));
        }
        frame.add_overlay(&menu);
        frame.set_measure_overlay(&menu, true);

        self.layer.set_visible(true);
        self.layer.put(&frame, 0.0, 0.0);
        *self.frame.borrow_mut() = Some(frame.clone());
        *self.backdrop.borrow_mut() = Some(backdrop.clone());
        *self.menu.borrow_mut() = Some(menu.clone());
        *self.anchor.borrow_mut() = Some(anchor.clone());
        self.place(&frame, &anchor);
        backdrop.invalidate();
        // Placed again once the first frame gave the menu its real size (fonts, icons).
        let weak = Rc::downgrade(self);
        let m = menu.clone();
        gtk::glib::idle_add_local_once(move || {
            if let Some(me) = weak.upgrade()
                && me.menu.borrow().as_ref() == Some(&m)
            {
                me.place(&frame, &anchor);
                backdrop.invalidate();
                focus_first(&m);
            }
        });
        menu
    }

    /// Add an item to an open menu.
    pub fn append(self: &Rc<Self>, menu: &gtk::Box, item: Item) {
        if self.menu.borrow().as_ref() != Some(menu) {
            return;
        }
        menu.append(&self.widget(item));
        if let Some(backdrop) = self.backdrop.borrow().as_ref() {
            backdrop.invalidate();
        }
        let weak = Rc::downgrade(self);
        let m = menu.clone();
        gtk::glib::idle_add_local_once(move || {
            if let Some(me) = weak.upgrade()
                && me.menu.borrow().as_ref() == Some(&m)
                && let Some(frame) = me.frame.borrow().clone()
                && let Some(anchor) = me.anchor.borrow().clone()
            {
                me.place(&frame, &anchor);
                if let Some(backdrop) = me.backdrop.borrow().as_ref() {
                    backdrop.invalidate();
                }
            }
        });
    }

    fn place(&self, frame: &gtk::Overlay, anchor: &Anchor) {
        let (w, h) = (self.overlay.width() as f64, self.overlay.height() as f64);
        let (_, mw, _, _) = frame.measure(gtk::Orientation::Horizontal, -1);
        let (_, mh, _, _) = frame.measure(gtk::Orientation::Vertical, mw);
        let (mw, mh) = (mw as f64, mh as f64);
        let (mut x, mut y) = match anchor {
            Anchor::At(widget, px, py) => {
                let p = widget
                    .compute_point(&self.overlay, &graphene::Point::new(*px as f32, *py as f32))
                    .map(|p| (p.x() as f64, p.y() as f64))
                    .unwrap_or((w / 2.0, h / 2.0));
                let x = if p.0 + mw > w - 4.0 { p.0 - mw } else { p.0 };
                let y = if p.1 + mh > h - 4.0 { p.1 - mh } else { p.1 };
                (x, y)
            }
            Anchor::Above(widget, centred) => {
                let b = widget.compute_bounds(&self.overlay);
                let (bx, by, bw) = b.map(|b| (b.x() as f64, b.y() as f64, b.width() as f64)).unwrap_or((0.0, h, 0.0));
                (if *centred { bx + bw / 2.0 - mw / 2.0 } else { bx }, by - mh - 4.0)
            }
            Anchor::Over(widget) => {
                let b = widget.compute_bounds(&self.overlay);
                let (bx, by, bh) = b.map(|b| (b.x() as f64, b.y() as f64, b.height() as f64)).unwrap_or((0.0, 0.0, 0.0));
                let y = if by + bh + mh > h - 4.0 { by - mh } else { by + bh };
                (bx + 8.0, y)
            }
        };
        x = x.min(w - mw - 4.0).max(4.0);
        y = y.min(h - mh - 4.0).max(4.0);
        self.layer.move_(frame, x, y);
    }

    fn widget(self: &Rc<Self>, item: Item) -> gtk::Widget {
        match item {
            Item::Header(text) => {
                let l = gtk::Label::new(Some(&text));
                l.add_css_class("w11-smenu-header");
                l.set_xalign(0.0);
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                l.set_max_width_chars(32);
                l.upcast()
            }
            Item::Separator => {
                let s = gtk::Separator::new(gtk::Orientation::Horizontal);
                s.add_css_class("w11-smenu-sep");
                s.upcast()
            }
            Item::Action { label, glyph, name, enabled, tooltip, run } => {
                let b = gtk::Button::new();
                b.add_css_class("w11-smenu-item");
                if !name.is_empty() {
                    b.set_widget_name(&name);
                }
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                row.append(&crate::icons::glyph(glyph, 16));
                let l = gtk::Label::new(Some(&label));
                l.set_xalign(0.0);
                l.set_hexpand(true);
                row.append(&l);
                b.set_child(Some(&row));
                b.set_sensitive(enabled);
                if let Some(t) = tooltip {
                    b.set_tooltip_text(Some(&t));
                }
                let weak = Rc::downgrade(self);
                b.connect_clicked(move |_| {
                    if let Some(me) = weak.upgrade() {
                        me.close();
                    }
                    run();
                });
                b.upcast()
            }
        }
    }
}

fn focus_first(menu: &gtk::Box) {
    let mut child = menu.first_child();
    while let Some(c) = child {
        if c.is::<gtk::Button>() && c.is_sensitive() {
            c.grab_focus();
            return;
        }
        child = c.next_sibling();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_css_has_frosted_menu_backdrop_rules() {
        let css = include_str!("../../css/start.css");
        assert!(css.contains(".w11-smenu-backdrop"));
        assert!(css.contains(".w11-smenu-items"));
        assert!(css.contains("rgba(24, 26, 32, 0.78)"));
        assert!(css.contains("rgba(246, 247, 250, 0.82)"));
    }

    #[test]
    fn start_menu_blur_smooths_sharp_edges_and_preserves_size() {
        if gtk::init().is_err() {
            return;
        }
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let snap = gtk::Snapshot::new();
        snap.append_color(&gdk::RGBA::new(0.1, 0.1, 0.12, 1.0), &graphene::Rect::new(0.0, 0.0, 120.0, 120.0));
        snap.append_color(&gdk::RGBA::WHITE, &graphene::Rect::new(40.0, 40.0, 4.0, 40.0));
        let node = snap.to_node().expect("render node");
        let tex = render_blurred(&node, 120.0, 120.0, 20.0, 20.0, 80.0, 80.0, 1.0, &display).expect("blurred texture");
        assert_eq!(tex.width(), 80);
        assert_eq!(tex.height(), 80);
        let mut buf = vec![0u8; (80 * 80 * 4) as usize];
        tex.download(&mut buf, 80 * 4);
        let peak_r = buf[((40 * 80 + 22) * 4) as usize];
        let glow_r = buf[((40 * 80 + 12) * 4) as usize];
        assert!(peak_r < 220, "sharp stripe should be blurred down, got r={peak_r}");
        assert!(glow_r > 32, "blur should spread glow outward, got r={glow_r}");
    }
}
