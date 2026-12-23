//! GNOME's desktop settings for an app that runs without portals (GDK_DEBUG=no-portals: the file portal's picker,
//! host picker.rs). GTK 4 on Wayland reads its settings only from the settings portal, so without one it keeps its
//! defaults: the Adwaita icon theme instead of Win11Shell's, "Sans 10", no cursor theme, no text scaling and no colour
//! scheme. The picker would then draw GNOME's folder and file icons, not File Explorer's. Here the app copies them
//! from GSettings itself, the keys xdg-desktop-portal-gnome serves (org.gnome.desktop.interface, and high-contrast
//! from org.gnome.desktop.a11y.interface), and follows their changes. Keys a system does not have are left alone;
//! font-rendering stays app.rs's choice.
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;

const INTERFACE: &str = "org.gnome.desktop.interface";
const A11Y: &str = "org.gnome.desktop.a11y.interface";

thread_local! {
    /// The settings objects, alive for the process so their "changed" signals keep coming.
    static WATCHED: RefCell<Vec<gio::Settings>> = const { RefCell::new(Vec::new()) };
}

/// Whether GDK_DEBUG turns GDK's portals off (g_parse_debug_string: keys separated by : ; , space or tab).
pub(crate) fn no_portals(gdk_debug: &str) -> bool {
    gdk_debug.split([':', ';', ',', ' ', '\t']).any(|k| k.trim().eq_ignore_ascii_case("no-portals"))
}

/// GTK's gtk-xft-dpi for GNOME's text-scaling-factor (GTK's Wayland backend: 96 x 1024 x the factor).
pub(crate) fn xft_dpi(factor: f64) -> Option<i32> {
    (factor.is_finite() && factor > 0.0).then(|| (factor.clamp(0.5, 3.0) * 96.0 * 1024.0).round() as i32)
}

/// GTK's gtk-xft-antialias and gtk-xft-rgba for font-antialiasing and font-rgba-order.
pub(crate) fn xft_antialias(antialiasing: &str, rgba_order: &str) -> (i32, &'static str) {
    match antialiasing {
        "none" => (0, "none"),
        "rgba" => (1, match rgba_order {
            "bgr" => "bgr",
            "vrgb" => "vrgb",
            "vbgr" => "vbgr",
            _ => "rgb",
        }),
        _ => (1, "none"),
    }
}

/// GTK's gtk-xft-hinting and gtk-xft-hintstyle for font-hinting.
pub(crate) fn xft_hinting(hinting: &str) -> (i32, &'static str) {
    match hinting {
        "none" => (0, "hintnone"),
        "medium" => (1, "hintmedium"),
        "full" => (1, "hintfull"),
        _ => (1, "hintslight"),
    }
}

/// The schema's settings object, when the schema is installed.
fn open(schema: &str) -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(schema, true)?;
    Some(gio::Settings::new(schema))
}

fn has(settings: &gio::Settings, key: &str) -> bool {
    settings.settings_schema().is_some_and(|s| s.has_key(key))
}

/// Copy the interface keys into GtkSettings.
fn apply_interface(gtk_settings: &gtk::Settings, i: &gio::Settings) {
    let string = |key: &str| has(i, key).then(|| i.string(key).to_string()).filter(|v| !v.is_empty());
    if let Some(v) = string("gtk-theme") {
        gtk_settings.set_gtk_theme_name(Some(&v));
    }
    if let Some(v) = string("icon-theme") {
        gtk_settings.set_gtk_icon_theme_name(Some(&v));
    }
    if let Some(v) = string("cursor-theme") {
        gtk_settings.set_gtk_cursor_theme_name(Some(&v));
    }
    if has(i, "cursor-size") {
        gtk_settings.set_gtk_cursor_theme_size(i.int("cursor-size"));
    }
    if let Some(v) = string("font-name") {
        gtk_settings.set_gtk_font_name(Some(&v));
    }
    if has(i, "text-scaling-factor")
        && let Some(dpi) = xft_dpi(i.double("text-scaling-factor"))
    {
        gtk_settings.set_gtk_xft_dpi(dpi);
    }
    if has(i, "font-antialiasing") {
        let order = if has(i, "font-rgba-order") { i.string("font-rgba-order").to_string() } else { String::new() };
        let (antialias, rgba) = xft_antialias(&i.string("font-antialiasing"), &order);
        gtk_settings.set_gtk_xft_antialias(antialias);
        gtk_settings.set_gtk_xft_rgba(Some(rgba));
    }
    if has(i, "font-hinting") {
        let (hinting, style) = xft_hinting(&i.string("font-hinting"));
        gtk_settings.set_gtk_xft_hinting(hinting);
        gtk_settings.set_gtk_xft_hintstyle(Some(style));
    }
    for (key, set) in [
        ("enable-animations", gtk::Settings::set_gtk_enable_animations as fn(&gtk::Settings, bool)),
        ("overlay-scrolling", gtk::Settings::set_gtk_overlay_scrolling),
        ("cursor-blink", gtk::Settings::set_gtk_cursor_blink),
        ("gtk-enable-primary-paste", gtk::Settings::set_gtk_enable_primary_paste),
    ] {
        if has(i, key) {
            set(gtk_settings, i.boolean(key));
        }
    }
    if has(i, "cursor-blink-time") {
        gtk_settings.set_gtk_cursor_blink_time(i.int("cursor-blink-time"));
    }
    if has(i, "cursor-blink-timeout") {
        gtk_settings.set_gtk_cursor_blink_timeout(i.int("cursor-blink-timeout"));
    }
    if has(i, "color-scheme") {
        gtk_settings.set_gtk_interface_color_scheme(match i.string("color-scheme").as_str() {
            "prefer-dark" => gtk::InterfaceColorScheme::Dark,
            "prefer-light" => gtk::InterfaceColorScheme::Light,
            _ => gtk::InterfaceColorScheme::Default,
        });
    }
}

fn apply_a11y(gtk_settings: &gtk::Settings, a: &gio::Settings) {
    if has(a, "high-contrast") {
        gtk_settings.set_gtk_interface_contrast(if a.boolean("high-contrast") {
            gtk::InterfaceContrast::More
        } else {
            gtk::InterfaceContrast::NoPreference
        });
    }
}

/// With GDK_DEBUG=no-portals: give GtkSettings GNOME's values now and on every change (app.rs, at startup, before
/// the theme and the first window). Without it GTK has the portal and this does nothing.
pub(crate) fn install() {
    if !std::env::var("GDK_DEBUG").is_ok_and(|v| no_portals(&v)) {
        return;
    }
    let Some(gtk_settings) = gtk::Settings::default() else { return };
    let mut watched = Vec::new();
    if let Some(interface) = open(INTERFACE) {
        apply_interface(&gtk_settings, &interface);
        let target = gtk_settings.downgrade();
        interface.connect_changed(None, move |i, _| {
            if let Some(s) = target.upgrade() {
                apply_interface(&s, i);
            }
        });
        watched.push(interface);
    }
    if let Some(a11y) = open(A11Y) {
        apply_a11y(&gtk_settings, &a11y);
        let target: glib::WeakRef<gtk::Settings> = gtk_settings.downgrade();
        a11y.connect_changed(Some("high-contrast"), move |a, _| {
            if let Some(s) = target.upgrade() {
                apply_a11y(&s, a);
            }
        });
        watched.push(a11y);
    }
    WATCHED.with(|w| w.borrow_mut().extend(watched));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_portals_is_one_of_gdk_debugs_keys() {
        assert!(no_portals("no-portals"));
        assert!(no_portals("misc,no-portals"));
        assert!(no_portals("events:NO-PORTALS"));
        assert!(no_portals("a; no-portals\tb"));
        assert!(!no_portals("portals"));
        assert!(!no_portals("no-portals-please"));
        assert!(!no_portals(""));
    }

    #[test]
    fn text_scaling_is_gtks_dpi() {
        assert_eq!(xft_dpi(1.0), Some(98304));
        assert_eq!(xft_dpi(1.25), Some(122880));
        assert_eq!(xft_dpi(9.0), Some(294912), "the schema's 3.0 at most");
        assert_eq!(xft_dpi(0.0), None);
        assert_eq!(xft_dpi(f64::NAN), None);
    }

    #[test]
    fn font_keys_are_gtks_xft_settings() {
        assert_eq!(xft_antialias("grayscale", "rgb"), (1, "none"));
        assert_eq!(xft_antialias("rgba", "bgr"), (1, "bgr"));
        assert_eq!(xft_antialias("rgba", "rgba"), (1, "rgb"));
        assert_eq!(xft_antialias("none", "rgb"), (0, "none"));
        assert_eq!(xft_hinting("slight"), (1, "hintslight"));
        assert_eq!(xft_hinting("full"), (1, "hintfull"));
        assert_eq!(xft_hinting("none"), (0, "hintnone"));
    }
}
