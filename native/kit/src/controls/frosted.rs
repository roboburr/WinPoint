//! In-window Acrylic blur backdrop for `gtk::Popover` menus and dropdown popups.
//!
//! Shell menus (`win11-shell`) sit on their own compositor surface and are blurred by
//! `extension/frostedBridge.js`. In-app `gtk::Popover`s sit inside an `AppWindow` whose own UI
//! (file lists, sidebars, cards) sits underneath them, so we capture the underlying window
//! layer right before `popup()` and render a cached Gaussian-blurred slice behind
//! `--frosted-tint`, `--frosted-glint`, `--frosted-bloom`, and `--frosted-rim`.

use std::cell::RefCell;

use gtk::gdk;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::frame::AppWindow;

const BLUR_RADIUS: f32 = 36.0;
const BLUR_PAD: f32 = 44.0;
const CORNER_RADIUS: f32 = 7.0;
const POS_DRIFT_PX: f32 = 8.0;

#[derive(Clone)]
struct CapturedScene {
    layer: glib::WeakRef<gtk::Widget>,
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
    pub struct FrostedBackdrop {
        pub(super) popover: RefCell<Option<glib::WeakRef<gtk::Popover>>>,
        pub(super) scene: RefCell<Option<CapturedScene>>,
        pub(super) cached: RefCell<Option<CachedBlur>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FrostedBackdrop {
        const NAME: &'static str = "Win11KitFrostedBackdrop";
        type Type = super::FrostedBackdrop;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for FrostedBackdrop {}

    impl WidgetImpl for FrostedBackdrop {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            let Some(popover) = self.popover.borrow().as_ref().and_then(|p| p.upgrade()) else {
                return;
            };
            if !is_frosted_active(&popover) {
                return;
            }
            let scene_opt = self.scene.borrow().clone();
            let Some(scene) = scene_opt else {
                return;
            };
            let Some(layer) = scene.layer.upgrade() else {
                return;
            };
            let Some((rx, ry)) = rect_in_layer(widget.upcast_ref(), &popover, &layer) else {
                return;
            };
            let scale = (widget.scale_factor().max(1)) as f32;

            let reuse = self.cached.borrow().as_ref().is_some_and(|c| {
                (c.w - w).abs() < 0.5
                    && (c.h - h).abs() < 0.5
                    && (c.scale - scale).abs() < 0.01
                    && (c.rx - rx).abs() <= POS_DRIFT_PX
                    && (c.ry - ry).abs() <= POS_DRIFT_PX
            });

            if !reuse {
                let display = WidgetExt::display(&*widget);
                if let Some(tex) = render_blurred(&scene.node, scene.lw, scene.lh, rx, ry, w, h, scale, &display) {
                    *self.cached.borrow_mut() = Some(CachedBlur { rx, ry, w, h, scale, texture: tex });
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
    pub struct FrostedBackdrop(ObjectSubclass<imp::FrostedBackdrop>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl FrostedBackdrop {
    fn new(popover: &gtk::Popover) -> Self {
        let obj: Self = glib::Object::new();
        obj.add_css_class("w11-frosted-backdrop");
        obj.set_can_target(false);
        obj.set_focusable(false);
        *obj.imp().popover.borrow_mut() = Some(popover.downgrade());
        obj
    }

    fn set_scene(&self, scene: Option<CapturedScene>) {
        *self.imp().scene.borrow_mut() = scene;
        *self.imp().cached.borrow_mut() = None;
        self.queue_draw();
    }

    fn invalidate_cache(&self) {
        *self.imp().cached.borrow_mut() = None;
        self.queue_draw();
    }
}

/// Wrap `sc` in a `gtk::Overlay` backed by `FrostedBackdrop` and attach it as `popover`'s child.
/// Works cleanly alongside `controls.css`: in opaque or high-contrast mode the backdrop is inert and
/// the solid `--menu-bg` / `--layer-solid` fill applies automatically.
pub(crate) fn install(popover: &gtk::Popover, sc: &gtk::ScrolledWindow) {
    popover.add_css_class("w11-frosted-popover");
    sc.add_css_class("w11-frosted-sheen");
    let backdrop = FrostedBackdrop::new(popover);
    let overlay = gtk::Overlay::new();
    overlay.set_overflow(gtk::Overflow::Hidden);
    overlay.set_child(Some(&backdrop));
    overlay.add_overlay(sc);
    overlay.set_measure_overlay(sc, true);
    popover.set_child(Some(&overlay));
}

/// Capture the underlying `AppWindow` layer right before calling `popover.popup()`.
pub(crate) fn prepare(popover: &gtk::Popover, anchor: &impl IsA<gtk::Widget>) {
    let Some(backdrop) = find_backdrop(popover) else {
        return;
    };
    let anchor_w = anchor.as_ref();
    let Some(app_win) = AppWindow::of(anchor_w).or_else(|| AppWindow::of(popover)) else {
        backdrop.set_scene(None);
        return;
    };
    let win = app_win.window();
    if !win.has_css_class("w11-transparent") || win.has_css_class("w11-hc") {
        backdrop.set_scene(None);
        return;
    }
    let layer = app_win.layer();
    let (lw, lh) = (layer.width(), layer.height());
    if lw <= 0 || lh <= 0 {
        backdrop.set_scene(None);
        return;
    }
    // Keep the already-captured layer when a live popup (e.g. SearchBox suggestions) merely resizes,
    // invalidating only the cropped blur texture so the background stays fresh as the popup changes height.
    if backdrop.imp().scene.borrow().is_some() && popover.is_visible() {
        backdrop.invalidate_cache();
        return;
    }
    let paintable = gtk::WidgetPaintable::new(Some(layer));
    let snap = gtk::Snapshot::new();
    paintable.snapshot(&snap, lw as f64, lh as f64);
    let Some(node) = snap.to_node() else {
        backdrop.set_scene(None);
        return;
    };
    backdrop.set_scene(Some(CapturedScene {
        layer: layer.upcast_ref::<gtk::Widget>().downgrade(),
        node,
        lw: lw as f32,
        lh: lh as f32,
    }));
}

/// Drop captured scene nodes and GPU/Cairo textures when a popover closes.
pub(crate) fn clear(popover: &gtk::Popover) {
    if let Some(backdrop) = find_backdrop(popover) {
        backdrop.set_scene(None);
    }
}

fn find_backdrop(popover: &gtk::Popover) -> Option<FrostedBackdrop> {
    let overlay = popover.child()?.downcast::<gtk::Overlay>().ok()?;
    overlay.child()?.downcast::<FrostedBackdrop>().ok()
}

fn is_frosted_active(popover: &gtk::Popover) -> bool {
    let Some(app_win) = AppWindow::of(popover) else {
        return false;
    };
    let win = app_win.window();
    win.has_css_class("w11-transparent") && !win.has_css_class("w11-hc")
}

fn rect_in_layer(widget: &gtk::Widget, popover: &gtk::Popover, layer: &gtk::Widget) -> Option<(f32, f32)> {
    if let (Some(p_nat), Some(l_nat)) = (popover.native(), layer.native())
        && let Some(p_surf) = p_nat.surface()
        && let Some(popup) = p_surf.downcast_ref::<gdk::Popup>()
    {
        let mut px = popup.position_x() as f32;
        let mut py = popup.position_y() as f32;
        let mut cur_popup = popup.clone();
        while let Some(parent_surf) = cur_popup.parent() {
            let Some(parent_popup) = parent_surf.downcast_ref::<gdk::Popup>() else {
                break;
            };
            px += parent_popup.position_x() as f32;
            py += parent_popup.position_y() as f32;
            cur_popup = parent_popup.clone();
        }
        let (nx, ny) = p_nat.surface_transform();
        let (lx, ly) = l_nat.surface_transform();
        let layer_in_win = layer.compute_point(l_nat.upcast_ref::<gtk::Widget>(), &graphene::Point::new(0.0, 0.0))?;
        let (bx, by) = widget
            .compute_point(popover.upcast_ref::<gtk::Widget>(), &graphene::Point::new(0.0, 0.0))
            .map(|pt| (pt.x(), pt.y()))
            .unwrap_or((1.0, 1.0));
        let rx = px + nx as f32 + bx - (lx as f32 + layer_in_win.x());
        let ry = py + ny as f32 + by - (ly as f32 + layer_in_win.y());
        return Some((rx, ry));
    }
    widget.compute_point(layer, &graphene::Point::new(0.0, 0.0)).map(|pt| (pt.x(), pt.y()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_css_has_frosted_popover_rules() {
        let css = include_str!("../../css/controls.css");
        assert!(css.contains(".w11-frosted-popover > contents"));
        assert!(css.contains(".w11-frosted-backdrop"));
        assert!(css.contains(".w11-frosted-sheen"));
        assert!(css.contains("--frosted-rim"));
        assert!(css.contains("--frosted-tint"));
        assert!(css.contains("--frosted-glint"));
        assert!(css.contains("--frosted-bloom"));
    }

    #[test]
    fn blur_node_smooths_sharp_edges_and_preserves_size() {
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
        // Right over the white stripe center (x = 42 - 20 = 22, y = 40): blurred peak should be well below 255
        let idx = ((40 * 80 + 22) * 4) as usize;
        let peak_r = buf[idx];
        // Nearby pixel 10 px away (x = 12, y = 40): should receive blurred glow (> baseline 26)
        let glow_idx = ((40 * 80 + 12) * 4) as usize;
        let glow_r = buf[glow_idx];
        assert!(peak_r < 220, "sharp stripe should be blurred down, got r={peak_r}");
        assert!(glow_r > 32, "blur should spread glow outward, got r={glow_r}");
    }

    #[test]
    fn install_wraps_scrolled_window_cleanly() {
        if gtk::init().is_err() {
            return;
        }
        let popover = gtk::Popover::new();
        let sc = gtk::ScrolledWindow::new();
        install(&popover, &sc);
        assert!(popover.has_css_class("w11-frosted-popover"));
        assert!(sc.has_css_class("w11-frosted-sheen"));
        assert!(find_backdrop(&popover).is_some());
        clear(&popover);
    }
}

