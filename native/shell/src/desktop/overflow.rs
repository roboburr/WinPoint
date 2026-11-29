//! Reach icons on an overfull desktop without rewriting their saved positions.
use super::grid::{Desk, Item, Metrics};
use gtk::pango;
use gtk::prelude::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A selected icon can become overflow after resize. Show its reachable row
/// instead of placing an inline rename entry outside the desktop surface.
pub fn focus(desk: &Rc<Desk>, key: &str) {
    if !desk.more.is_visible() {
        return;
    }
    let Some(popover) = desk.more.popover() else {
        return;
    };
    let name = format!("desktop-more-{key}");
    let mut todo = vec![popover.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = todo.pop() {
        if widget.widget_name() == name {
            desk.more.popup();
            let row = widget.downgrade();
            gtk::glib::idle_add_local_once(move || {
                if let Some(row) = row.upgrade() {
                    row.grab_focus();
                }
            });
            return;
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            todo.push(next.clone());
            child = next.next_sibling();
        }
    }
}

pub fn keys(model: &[Item], placed: &HashMap<String, (f64, f64)>, m: &Metrics) -> HashSet<String> {
    let positions: Vec<_> = model
        .iter()
        .map(|it| placed.get(&it.key).copied().unwrap_or((0.0, 0.0)))
        .collect();
    super::layout::overflow_indices(&positions, m.cols, m.rows, (m.cw, m.ch), (m.tw, m.th))
        .into_iter()
        .map(|index| model[index].key.clone())
        .collect()
}

pub fn render(
    desk: &Rc<Desk>,
    model: &[Item],
    overflow: &HashSet<String>,
    m: &Metrics,
    show: bool,
) {
    desk.more.set_visible(show && !overflow.is_empty());
    if !show || overflow.is_empty() {
        desk.more.popdown();
        return;
    }
    let items: Vec<_> = model
        .iter()
        .filter(|it| overflow.contains(&it.key))
        .collect();
    let count = items.len();
    let label = desk.t(&format!("Meer ({count})"), &format!("More ({count})"));
    let title = desk.t(
        &format!("Meer pictogrammen ({count})"),
        &format!("More desktop icons ({count})"),
    );
    desk.more_label.set_label(&label);
    desk.more.set_tooltip_text(Some(&title));
    desk.more
        .update_property(&[gtk::accessible::Property::Label(&title)]);
    desk.more.set_size_request(m.tw as i32, -1);
    let (x, y) = Desk::spot(m, (f64::from(m.cols - 1), 0.0));
    desk.layer.move_(&desk.more, x, y);
    let usable_height = super::layout::usable_height(
        desk.size.get().1,
        desk.monitor_size.get().1,
        if desk.shell.setting("taskbar.autoHide") == true {
            0
        } else {
            crate::panel::BAR
        },
    );
    let height = (usable_height as i32 - 24).clamp(80, 420);
    let width = ((240.0 * crate::theme::look().text_scale).round() as i32)
        .clamp(240, 420).min((desk.size.get().0 - 24).max(80));
    let signature = format!(
        "{}|{height}|{width}|{}|{:?}",
        desk.shell.lang(),
        crate::theme::look().text_scale,
        items
            .iter()
            .map(|it| (&it.key, &it.label, &it.icon, it.modified))
            .collect::<Vec<_>>()
    );
    if *desk.overflow_signature.borrow() == signature {
        return;
    }
    *desk.overflow_signature.borrow_mut() = signature;
    let popover = gtk::Popover::new();
    popover.set_widget_name("desktop-overflow-menu");
    popover.add_css_class("dt-overflow-menu");
    popover.set_has_arrow(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.set_halign(gtk::Align::End);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    // With horizontal scrolling disabled GTK measures the child's minimum, not min-content-width.
    // A wrapping label can shrink that minimum to one character. Reserve a real readable menu width.
    scroll.set_size_request(width, -1);
    scroll.set_max_content_height(height);
    scroll.set_propagate_natural_height(true);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for it in items {
        let row = gtk::Button::new();
        row.add_css_class("dt-overflow-item");
        row.set_widget_name(&format!("desktop-more-{}", it.key));
        row.set_tooltip_text(Some(&it.label));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let image = gtk::Image::new();
        image.set_pixel_size(24);
        desk.load_icon(it, &image, 24);
        content.append(&image);
        let text = gtk::Label::new(Some(&it.label));
        text.set_xalign(0.0);
        text.set_ellipsize(pango::EllipsizeMode::End);
        text.set_max_width_chars(28);
        text.set_hexpand(true);
        content.append(&text);
        row.set_child(Some(&content));
        let (weak, menu, key) = (Rc::downgrade(desk), popover.downgrade(), it.key.clone());
        row.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            if let Some(desk) = weak.upgrade()
                && let Some(item) = desk.item(&key)
            {
                desk.select_only(Some(key.clone()));
                desk.open_items(vec![item]);
            }
        });
        list.append(&row);
    }
    scroll.set_child(Some(&list));
    popover.set_child(Some(&scroll));
    desk.more.set_popover(Some(&popover));
}
