//! Use the existing WinPoint bridge for apps with their own title bar.
//! Hyprland can report MAXIMIZED to GTK on normal floating windows, suppress
//! native maximize requests and ignore xdg_toplevel.set_minimized.
use gtk::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};

const NAME: &str = "io.github.win11shell.GnomeBridge";
const PATH: &str = "/io/github/win11shell/GnomeBridge";
const MAX: &str = "w11-hypr-maximized";

pub fn enabled() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty())
}

pub fn maximized(w: &gtk::ApplicationWindow) -> bool {
    if enabled() {
        w.has_css_class(MAX)
    } else {
        w.is_maximized()
    }
}

fn own<'a>(list: &'a Value, pid: u32, title: &str, active: bool) -> Option<&'a Value> {
    let own = list["windows"]
        .as_array()?
        .iter()
        .filter(|w| w["pid"] == pid);
    if active && let Some(w) = own.clone().find(|w| w["focused"] == true) {
        return Some(w);
    }
    let mut matching = own.filter(|w| w["title"] == title);
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

fn call(bus: &gio::DBusConnection, method: &str, args: Value, done: impl FnOnce(Value) + 'static) {
    bus.call(
        Some(NAME),
        PATH,
        NAME,
        "Call",
        Some(&(method, args.to_string()).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1500,
        gio::Cancellable::NONE,
        move |reply| {
            if let Some((text,)) = reply.ok().and_then(|v| v.get::<(String,)>())
                && let Ok(value) = serde_json::from_str(&text)
            {
                done(value);
            }
        },
    );
}

pub fn action(w: &gtk::ApplicationWindow, method: &'static str) -> bool {
    if !enabled() {
        return false;
    }
    let Some(bus) = w.application().and_then(|a| a.dbus_connection()) else {
        return false;
    };
    let weak = w.downgrade();
    call(&bus.clone(), "windows.list", json!({}), move |list| {
        let Some(w) = weak.upgrade() else { return };
        let title = w.title().unwrap_or_default();
        if let Some(row) = own(&list, std::process::id(), &title, w.is_active())
            && let Some(id) = row["id"].as_str()
        {
            call(&bus, method, json!({"id":id}), |_| {});
        }
    });
    true
}

pub fn watch(w: &gtk::ApplicationWindow, refresh: impl Fn() + 'static) {
    if !enabled() {
        return;
    }
    // A native app also requests activation on an actual click. This keeps
    // click-to-focus usable when the optional Hyprland plugin is unavailable.
    let clicks = gtk::EventControllerLegacy::new();
    clicks.set_propagation_phase(gtk::PropagationPhase::Capture);
    let click_window = w.downgrade();
    clicks.connect_event(move |_, event| {
        let clicked = event.event_type() == gtk::gdk::EventType::TouchBegin
            || event.event_type() == gtk::gdk::EventType::ButtonPress
                && event.downcast_ref::<gtk::gdk::ButtonEvent>().is_some_and(|event| {
                    matches!(event.button(), gtk::gdk::BUTTON_PRIMARY | gtk::gdk::BUTTON_SECONDARY)
                });
        if clicked && let Some(w) = click_window.upgrade() && !w.is_active() {
            w.present();
        }
        glib::Propagation::Proceed
    });
    w.add_controller(clicks);

    let Some(bus) = w.application().and_then(|a| a.dbus_connection()) else {
        return;
    };
    let weak = w.downgrade();
    let apply = std::rc::Rc::new(move |list: Value| {
        let Some(w) = weak.upgrade() else { return };
        let title = w.title().unwrap_or_default();
        let Some(row) = own(&list, std::process::id(), &title, w.is_active()) else {
            return;
        };
        let max = row["maximized"] == true;
        if max != w.has_css_class(MAX) {
            if max {
                w.add_css_class(MAX);
            } else {
                w.remove_css_class(MAX);
            }
            refresh();
        }
    });
    let update = apply.clone();
    let sub = bus.subscribe_to_signal(
        Some(NAME),
        Some(NAME),
        Some("Event"),
        Some(PATH),
        Some("windows.changed"),
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((_, text)) = signal.parameters.get::<(String, String)>()
                && let Ok(list) = serde_json::from_str(&text)
            {
                update(list);
            }
        },
    );
    w.connect_map(move |_| {
        let apply = apply.clone();
        call(&bus, "windows.list", json!({}), move |list| apply(list));
    });
    // The weak window in the callback prevents a subscription reference cycle.
    w.connect_destroy(move |_| {
        let _ = &sub;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_own_unambiguous_or_focused_window() {
        let data = json!({"windows":[
            {"id":"a","pid":2,"title":"Settings","focused":true},
            {"id":"b","pid":3,"title":"Files"},
            {"id":"c","pid":3,"title":"Files","focused":true}
        ]});
        assert_eq!(own(&data, 3, "Files", true).unwrap()["id"], "c");
        assert!(own(&data, 3, "Files", false).is_none());
        assert!(own(&data, 4, "Settings", true).is_none());
        assert_eq!(own(&data, 2, "Settings", false).unwrap()["id"], "a");
    }
}
