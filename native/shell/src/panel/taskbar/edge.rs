//! Taskbar controls that reach the screen edge, as in Windows 11: a button's hit area runs the bar's full height, so
//! throwing the pointer down to the bottom edge and clicking works (Fitts's law), while its look stays the 40 px pill.
//! GTK picks a widget by its own `contains`, after its children, and a Box or Button does not clip them (overflow
//! visible), so widening `contains` is enough: at the bar's top or bottom edge the pointer hovers, clicks, drops and
//! opens menus on the control above or below it. With `EDGE_LEFT` (Start, left aligned) it also takes the bar's
//! left end, the corner included.
use gtk::glib;
use gtk::graphene;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// The CSS class that also gives a control the bar's left end, from the bar's left edge to the control.
pub const EDGE_LEFT: &str = "w11-tb-edge-left";

/// A taskbar button whose hit area reaches the bar's edges.
pub fn button() -> gtk::Button {
    glib::Object::new::<EdgeButton>().upcast()
}

/// A horizontal box (the search pill) whose hit area reaches the bar's edges.
pub fn hbox(spacing: i32) -> gtk::Box {
    glib::Object::builder::<EdgeBox>()
        .property("orientation", gtk::Orientation::Horizontal)
        .property("spacing", spacing)
        .build()
        .upcast()
}

/// Whether `(x, y)`, in `widget`'s own coordinates, lies in the bar straight above or below it (or, with
/// `EDGE_LEFT`, between the bar's left edge and it).
fn in_reach(widget: &gtk::Widget, x: f64, y: f64) -> bool {
    let width = f64::from(widget.width());
    let left = widget.has_css_class(EDGE_LEFT);
    if x >= width || (x < 0.0 && !left) {
        return false;
    }
    let mut bar = widget.parent();
    while let Some(b) = bar.as_ref().filter(|b| !b.has_css_class("w11-taskbar")) {
        bar = b.parent();
    }
    let Some(bar) = bar else {
        return false;
    };
    let Some(p) = widget.compute_point(&bar, &graphene::Point::new(x as f32, y as f32)) else {
        return false;
    };
    reaches(
        f64::from(p.x()),
        f64::from(p.y()),
        f64::from(bar.width()),
        f64::from(bar.height()),
    )
}

/// The bar's own rectangle: a point outside it belongs to whatever is there (a flyout above the bar, another strip).
fn reaches(x: f64, y: f64, bar_width: f64, bar_height: f64) -> bool {
    (0.0..bar_width).contains(&x) && (0.0..bar_height).contains(&y)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct EdgeButton;

    #[glib::object_subclass]
    impl ObjectSubclass for EdgeButton {
        const NAME: &'static str = "W11TaskbarButton";
        type Type = super::EdgeButton;
        type ParentType = gtk::Button;
    }

    impl ObjectImpl for EdgeButton {}
    impl WidgetImpl for EdgeButton {
        fn contains(&self, x: f64, y: f64) -> bool {
            self.parent_contains(x, y) || in_reach(self.obj().upcast_ref(), x, y)
        }
    }
    impl ButtonImpl for EdgeButton {}

    #[derive(Default)]
    pub struct EdgeBox;

    #[glib::object_subclass]
    impl ObjectSubclass for EdgeBox {
        const NAME: &'static str = "W11TaskbarBox";
        type Type = super::EdgeBox;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for EdgeBox {}
    impl WidgetImpl for EdgeBox {
        fn contains(&self, x: f64, y: f64) -> bool {
            self.parent_contains(x, y) || in_reach(self.obj().upcast_ref(), x, y)
        }
    }
    impl BoxImpl for EdgeBox {}
}

glib::wrapper! {
    pub struct EdgeButton(ObjectSubclass<imp::EdgeButton>)
        @extends gtk::Button, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    pub struct EdgeBox(ObjectSubclass<imp::EdgeBox>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

#[cfg(test)]
mod tests {
    use super::reaches;

    #[test]
    fn a_taskbar_control_reaches_to_the_bar_edges_and_no_further() {
        // a 1280 x 48 bar: its top and bottom rows and both end columns are in reach, the screen above is not
        for (x, y) in [(477.0, 0.0), (477.0, 47.9), (0.0, 47.0), (1279.0, 47.0)] {
            assert!(reaches(x, y, 1280.0, 48.0), "({x}, {y})");
        }
        for (x, y) in [(477.0, -1.0), (477.0, 48.0), (-1.0, 20.0), (1280.0, 20.0)] {
            assert!(!reaches(x, y, 1280.0, 48.0), "({x}, {y})");
        }
    }
}
