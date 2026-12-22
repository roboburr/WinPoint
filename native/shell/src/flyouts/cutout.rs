//! A container of one widget that leaves out rounded areas when it draws: the toasts (notifications.rs) under an
//! open flyout's glass card. The compositor's blur only covers what lies behind the panel window, and the toasts
//! are in that same window, so a see-through menu card over a toast showed the toast's text sharply through its
//! tint. Cut out of the toasts, the card shows the blurred desktop alone, as if it covered the toast.
//! Drawing only: input follows the stacking order (FlyoutHost puts the toasts below the flyouts), and the container
//! itself takes none (`contains`): its area includes its child's margins, which keep the toasts above the taskbar,
//! and a click there must reach the taskbar as it did without the container.
use gtk::gdk;
use gtk::glib;
use gtk::gsk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

/// The areas to leave out, in the container's own coordinates (asked again at every draw).
type Holes = Box<dyn Fn(&gtk::Widget) -> Vec<gsk::RoundedRect>>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Cutout {
        pub(super) holes: RefCell<Option<Holes>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Cutout {
        const NAME: &'static str = "WinpShellCutout";
        type Type = super::Cutout;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Cutout {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Cutout {
        /// Never the container itself: a point on the child is picked by the child (GTK asks the children before
        /// `contains`), one in its margins goes to what lies below, as for the child alone.
        fn contains(&self, _x: f64, _y: f64) -> bool {
            false
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let holes = self
                .holes
                .borrow()
                .as_ref()
                .map(|f| f(widget.upcast_ref()))
                .unwrap_or_default();
            if holes.is_empty() {
                self.parent_snapshot(snapshot);
                return;
            }
            // The mask first, then what it masks: where a hole is opaque, nothing of the child is drawn.
            snapshot.push_mask(gsk::MaskMode::InvertedAlpha);
            for hole in &holes {
                snapshot.push_rounded_clip(hole);
                snapshot.append_color(&gdk::RGBA::BLACK, hole.bounds());
                snapshot.pop();
            }
            snapshot.pop();
            self.parent_snapshot(snapshot);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Cutout(ObjectSubclass<imp::Cutout>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Cutout {
    /// `child` in a new container that takes over its alignment (so the container is only as large as the child
    /// with its margins).
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let cutout: Self = glib::Object::new();
        let child = child.as_ref();
        cutout.set_halign(child.halign());
        cutout.set_valign(child.valign());
        child.set_parent(&cutout);
        cutout
    }

    pub fn set_holes(&self, holes: impl Fn(&gtk::Widget) -> Vec<gsk::RoundedRect> + 'static) {
        *self.imp().holes.borrow_mut() = Some(Box::new(holes));
        self.queue_draw();
    }
}
