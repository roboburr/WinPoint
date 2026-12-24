//! Per-window Wayland application ID and optional runtime-loaded `gtk4-layer-shell` integration.
//! On GNOME, Mutter places our surfaces by application ID (`io.github.win11shell.*`). Under Hyprland
//! (`HYPRLAND_INSTANCE_SIGNATURE`), loading `libgtk4-layer-shell.so.0` at run time (zero link-time dependency so
//! Ubuntu GNOME builds keep their minimal library set) places Desktop above the compositor wallpaper, Panel/Strips on Top, and
//! Start on Overlay cleanly.
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::sync::OnceLock;

unsafe extern "C" {
    fn gdk_wayland_toplevel_set_application_id(toplevel: *mut gtk::gdk::ffi::GdkToplevel, id: *const libc::c_char);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LayerRole {
    PanelPrimary,
    PanelStrip,
    Desktop,
    Start,
    /// User Account Control (elevation.rs): the whole screen above everything, with the keyboard to itself.
    Secure,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
enum Layer {
    Background = 0,
    Bottom = 1,
    Top = 2,
    Overlay = 3,
}

#[repr(C)]
#[derive(Clone, Copy)]
enum Edge {
    Left = 0,
    Right = 1,
    Top = 2,
    Bottom = 3,
}

#[repr(C)]
#[derive(Clone, Copy)]
enum KeyboardMode {
    None = 0,
    Exclusive = 1,
    OnDemand = 2,
}

struct LayerFns {
    is_supported: unsafe extern "C" fn() -> libc::c_int,
    init_for_window: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow),
    is_layer_window: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow) -> libc::c_int,
    set_layer: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, libc::c_int),
    set_anchor: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, libc::c_int, libc::c_int),
    set_margin: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, libc::c_int, libc::c_int),
    set_exclusive_zone: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, libc::c_int),
    set_keyboard_mode: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, libc::c_int),
    set_namespace: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, *const libc::c_char),
    set_monitor: unsafe extern "C" fn(*mut gtk::ffi::GtkWindow, *mut gtk::gdk::ffi::GdkMonitor),
}

/// A symbol of a library this process loaded at run time (`name` ends in NUL), as the function type `T`.
pub(crate) unsafe fn sym<T: Copy>(handle: *mut libc::c_void, name: &[u8]) -> Option<T> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr() as *const libc::c_char) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy::<*mut libc::c_void, T>(&ptr) })
    }
}

fn load_layer_fns() -> Option<&'static LayerFns> {
    static FNS: OnceLock<Option<LayerFns>> = OnceLock::new();
    if !is_hyprland() {
        return None;
    }
    FNS.get_or_init(|| unsafe {
        for soname in [b"libgtk4-layer-shell.so.0\0".as_slice(), b"libgtk4-layer-shell.so\0".as_slice()] {
            let handle = libc::dlopen(soname.as_ptr() as *const libc::c_char, libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if handle.is_null() {
                continue;
            }
            let Some(is_supported): Option<unsafe extern "C" fn() -> libc::c_int> =
                sym(handle, b"gtk_layer_is_supported\0") else {
                libc::dlclose(handle);
                continue;
            };
            let (
                Some(init_for_window),
                Some(is_layer_window),
                Some(set_layer),
                Some(set_anchor),
                Some(set_margin),
                Some(set_exclusive_zone),
                Some(set_keyboard_mode),
                Some(set_namespace),
                Some(set_monitor),
            ) = (
                sym(handle, b"gtk_layer_init_for_window\0"),
                sym(handle, b"gtk_layer_is_layer_window\0"),
                sym(handle, b"gtk_layer_set_layer\0"),
                sym(handle, b"gtk_layer_set_anchor\0"),
                sym(handle, b"gtk_layer_set_margin\0"),
                sym(handle, b"gtk_layer_set_exclusive_zone\0"),
                sym(handle, b"gtk_layer_set_keyboard_mode\0"),
                sym(handle, b"gtk_layer_set_namespace\0"),
                sym(handle, b"gtk_layer_set_monitor\0"),
            ) else {
                libc::dlclose(handle);
                continue;
            };
            if is_supported() == 0 {
                libc::dlclose(handle);
                return None;
            }
            return Some(LayerFns {
                is_supported,
                init_for_window,
                is_layer_window,
                set_layer,
                set_anchor,
                set_margin,
                set_exclusive_zone,
                set_keyboard_mode,
                set_namespace,
                set_monitor,
            });
        }
        None
    })
    .as_ref()
}

pub fn is_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
}

pub fn layer_available() -> bool {
    load_layer_fns().is_some_and(|fns| unsafe { (fns.is_supported)() != 0 })
}

pub fn is_layer_window(window: &impl IsA<gtk::Window>) -> bool {
    let Some(fns) = load_layer_fns() else {
        return false;
    };
    let w: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    unsafe { (fns.is_layer_window)(w) != 0 }
}

/// Find the `gdk::Monitor` matching an output connector name (e.g. `"DP-1"`, `"HDMI-A-1"`).
pub fn monitor_by_name(name: &str) -> Option<gtk::gdk::Monitor> {
    let display = gtk::gdk::Display::default()?;
    let list = display.monitors();
    for i in 0..list.n_items() {
        let Some(obj) = list.item(i) else { continue };
        let Ok(mon) = obj.downcast::<gtk::gdk::Monitor>() else { continue };
        if mon.connector().as_deref() == Some(name) {
            return Some(mon);
        }
    }
    None
}

/// Find the `gdk::Monitor` whose geometry sits closest to `(x, y)` (for strips & secondary desktops).
pub fn monitor_at(x: i32, y: i32) -> Option<gtk::gdk::Monitor> {
    let display = gtk::gdk::Display::default()?;
    let list = display.monitors();
    let mut best: Option<(i64, gtk::gdk::Monitor)> = None;
    for i in 0..list.n_items() {
        let Some(obj) = list.item(i) else { continue };
        let Ok(mon) = obj.downcast::<gtk::gdk::Monitor>() else { continue };
        let g = mon.geometry();
        let dist = i64::from((g.x() - x).abs()) + i64::from((g.y() - y).abs());
        if best.as_ref().is_none_or(|(d, _)| dist < *d) {
            best = Some((dist, mon));
        }
    }
    best.map(|(_, mon)| mon)
}

/// Resolve a monitor by Wayland connector name first, falling back to closest logical `(x, y)`.
pub fn resolve_monitor(name: Option<&str>, x: i32, y: i32) -> Option<gtk::gdk::Monitor> {
    name.filter(|n| !n.is_empty())
        .and_then(monitor_by_name)
        .or_else(|| monitor_at(x, y))
}

pub fn monitor_connector(mon: Option<&gtk::gdk::Monitor>) -> Option<String> {
    mon.and_then(|m| m.connector().map(|s| s.to_string()))
}

/// Initialize `window` as a `wlr-layer-shell` surface under Hyprland when `libgtk4-layer-shell.so.0` is present.
/// Must be called before `window.present()` / realization. Returns true when attached.
pub fn init_layer(
    window: &impl IsA<gtk::Window>,
    role: LayerRole,
    monitor: Option<&gtk::gdk::Monitor>,
    namespace: &str,
) -> bool {
    let Some(fns) = load_layer_fns() else {
        return false;
    };
    let w: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    let ns = std::ffi::CString::new(namespace).unwrap_or_default();
    unsafe {
        (fns.init_for_window)(w);
        (fns.set_namespace)(w, ns.as_ptr());
        if let Some(mon) = monitor {
            (fns.set_monitor)(w, mon.to_glib_none().0);
        }
        match role {
            LayerRole::PanelPrimary => {
                (fns.set_layer)(w, Layer::Top as libc::c_int);
                for e in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                    (fns.set_anchor)(w, e as libc::c_int, 1);
                }
                (fns.set_exclusive_zone)(w, -1);
                (fns.set_keyboard_mode)(w, KeyboardMode::None as libc::c_int);
            }
            LayerRole::PanelStrip => {
                (fns.set_layer)(w, Layer::Top as libc::c_int);
                for e in [Edge::Left, Edge::Right, Edge::Bottom] {
                    (fns.set_anchor)(w, e as libc::c_int, 1);
                }
                (fns.set_exclusive_zone)(w, 48);
                (fns.set_keyboard_mode)(w, KeyboardMode::None as libc::c_int);
            }
            LayerRole::Desktop => {
                (fns.set_layer)(w, Layer::Bottom as libc::c_int);
                for e in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                    (fns.set_anchor)(w, e as libc::c_int, 1);
                }
                (fns.set_exclusive_zone)(w, -1);
                (fns.set_keyboard_mode)(w, KeyboardMode::None as libc::c_int);
            }
            LayerRole::Start => {
                (fns.set_layer)(w, Layer::Overlay as libc::c_int);
                (fns.set_anchor)(w, Edge::Bottom as libc::c_int, 1);
                (fns.set_margin)(w, Edge::Bottom as libc::c_int, crate::start::BOTTOM_MARGIN);
                (fns.set_exclusive_zone)(w, -1);
                (fns.set_keyboard_mode)(w, KeyboardMode::None as libc::c_int);
            }
            LayerRole::Secure => {
                (fns.set_layer)(w, Layer::Overlay as libc::c_int);
                for e in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                    (fns.set_anchor)(w, e as libc::c_int, 1);
                }
                (fns.set_exclusive_zone)(w, -1);
                (fns.set_keyboard_mode)(w, KeyboardMode::Exclusive as libc::c_int);
            }
        }
    }
    if role == LayerRole::Desktop {
        let window = window.upcast_ref::<gtk::Window>();
        // Hyprland can focus an on-demand layer just by moving the pointer over it.
        // Accept desktop keyboard input after a deliberate click, and release it
        // when another surface receives focus.
        window.connect_is_active_notify(|w| set_keyboard_mode(w, false, w.is_active()));
        window.connect_unmap(|w| set_keyboard_mode(w, false, false));
        let events = gtk::EventControllerLegacy::new();
        events.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = window.downgrade();
        events.connect_event(move |_, event| {
            let clicked = event.event_type() == gtk::gdk::EventType::TouchEnd
                || event.event_type() == gtk::gdk::EventType::ButtonRelease
                    && event.downcast_ref::<gtk::gdk::ButtonEvent>().is_some_and(|event| {
                        event.button() == gtk::gdk::BUTTON_PRIMARY
                    });
            if clicked && let Some(w) = weak.upgrade() {
                request_desktop_keyboard(&w);
            }
            gtk::glib::Propagation::Proceed
        });
        window.add_controller(events);
    }
    true
}

/// Hyprland acquires a mapped layer's keyboard focus when it becomes exclusive.
/// The active notification immediately returns it to on-demand mode so apps can
/// take focus normally. Mouse releases are used to avoid interrupting a drag.
pub fn request_desktop_keyboard(window: &gtk::Window) {
    if window.is_active() || !is_layer_window(window) {
        return;
    }
    set_keyboard_mode(window, true, false);
    let weak = window.downgrade();
    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
        if let Some(window) = weak.upgrade() {
            // A lock screen or another exclusive surface may reject activation.
            set_keyboard_mode(&window, false, window.is_active());
        }
    });
}

pub fn set_keyboard_mode(window: &impl IsA<gtk::Window>, exclusive: bool, on_demand: bool) {
    let Some(fns) = load_layer_fns() else {
        return;
    };
    let w: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    unsafe {
        if (fns.is_layer_window)(w) == 0 {
            return;
        }
        let mode = if exclusive {
            KeyboardMode::Exclusive
        } else if on_demand {
            KeyboardMode::OnDemand
        } else {
            KeyboardMode::None
        };
        (fns.set_keyboard_mode)(w, mode as libc::c_int);
    }
}

/// Start's horizontal place under Hyprland. Anchored to the bottom edge only, the compositor centres it, which suits
/// a centred taskbar; above a left-aligned taskbar it also takes the left edge, with the gap it keeps above the
/// taskbar (GNOME: the extension's panelBridge.js places the window itself, 12 px from the work area's left edge).
pub fn set_start_left(window: &impl IsA<gtk::Window>, left: bool) {
    let Some(fns) = load_layer_fns() else {
        return;
    };
    let w: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    unsafe {
        if (fns.is_layer_window)(w) == 0 {
            return;
        }
        (fns.set_anchor)(w, Edge::Left as libc::c_int, libc::c_int::from(left));
        (fns.set_margin)(w, Edge::Left as libc::c_int, if left { crate::start::GAP } else { 0 });
    }
}

#[allow(dead_code)]
pub fn bind_monitor(window: &impl IsA<gtk::Window>, monitor: &gtk::gdk::Monitor) {
    let Some(fns) = load_layer_fns() else {
        return;
    };
    let w: *mut gtk::ffi::GtkWindow = window.upcast_ref::<gtk::Window>().to_glib_none().0;
    unsafe {
        if (fns.is_layer_window)(w) != 0 {
            (fns.set_monitor)(w, monitor.to_glib_none().0);
        }
    }
}

/// Give the window's toplevel surface this application ID whenever it is realized or mapped (Wayland only). The ID
/// may be made at run time (a taskbar of another monitor names its monitor, panel/strips.rs).
pub fn set_app_id(window: &impl IsA<gtk::Window>, id: &str) {
    let Ok(id) = std::ffi::CString::new(id) else { return };
    let id = std::rc::Rc::new(id);
    let apply = move |w: &gtk::Window| {
        let Some(surface) = w.surface() else { return };
        if !surface.display().type_().name().contains("Wayland") {
            return;
        }
        if let Ok(toplevel) = surface.downcast::<gtk::gdk::Toplevel>() {
            unsafe { gdk_wayland_toplevel_set_application_id(toplevel.to_glib_none().0, id.as_ptr()) };
        }
    };
    let apply = std::rc::Rc::new(apply);
    let w = window.upcast_ref::<gtk::Window>();
    if w.is_realized() {
        apply(w);
    }
    let on_realize = apply.clone();
    w.connect_realize(move |w| on_realize(w));
    w.connect_map(move |w| {
        let w: &gtk::Window = w.upcast_ref();
        apply(w);
    });
}

/// Keep a full-monitor surface (taskbar, desktop) at `size()` whatever the compositor's bounds say. GTK 4 clamps
/// a toplevel's own size to the configure bounds (the work area: monitor minus the top bar and our own strut), so
/// without this the panel window ends 48 px short of the bottom edge and the strip floats above it. Our
/// compute-size handler runs after GTK's (connected at realize) and has the last word.
pub fn keep_size(window: &impl IsA<gtk::Window>, size: impl Fn() -> (i32, i32) + 'static) {
    let size = std::rc::Rc::new(size);
    let hook = move |w: &gtk::Window| {
        let Some(surface) = w.surface() else { return };
        let Ok(toplevel) = surface.downcast::<gtk::gdk::Toplevel>() else { return };
        let size = size.clone();
        toplevel.connect_compute_size(move |_, s| {
            let (width, height) = size();
            if width > 0 && height > 0 {
                s.set_size(width, height);
            }
        });
    };
    let w = window.upcast_ref::<gtk::Window>();
    if w.is_realized() {
        hook(w);
    }
    w.connect_realize(move |w| hook(w));
}
