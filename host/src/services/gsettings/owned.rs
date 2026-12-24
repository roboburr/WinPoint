//! The GNOME values WinPoint itself holds (notes/claude/settings-parity.md §6.1, amendment 13).
//!
//! * WinPoint's look (`gnome_look::note`: color-scheme, gtk-theme, icon-theme, accent-color, button-layout and every
//!   org.gnome.desktop.background key) is `Owned` in the allow tables; [`LOOK_KEYS`] is the list the audit checks.
//! * The extension's shortcuts (extension/shortcutBridge.js: Task View, Task Manager, Win+E, Win+A, Win+1…9 and the
//!   others, every string-list key of its schema) hold their accelerators: while a WinPoint key has one, the
//!   extension strips it from every GNOME keybinding key ([`KEYBINDING_SCHEMAS`]) and keeps the user's value in
//!   `held-restore` ({"schema/key": {user, owned}}; WinPoint 1.0.11 and earlier: `task-view-restore` and
//!   `logout-restore`, given back once). The check is per accelerator: a keybinding write without them is fine, one
//!   with them is refused ([`held_accel`]).
use crate::services::input::shortcuts::parse_accel;
use gio::prelude::*;
use std::path::{Path, PathBuf};

/// The extension's schema and UUID (extension/schemas, metadata.json).
pub(crate) const EXTENSION_SCHEMA: &str = "org.gnome.shell.extensions.win11-gnome";
pub(crate) const UUID: &str = "winp-gnome@win11shell.local";
/// The GNOME schemas the extension takes WinPoint's accelerators from (shortcutBridge.js GNOME_KEYS).
pub(crate) const KEYBINDING_SCHEMAS: &[&str] = &[
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.shell.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.gnome.settings-daemon.plugins.media-keys",
];

/// Every GNOME key WinPoint's look writes through `gnome_look::note` (settings_effects.rs `theme_targets` and
/// `sync_button_layout`, the mirror's accent pair, wallpaper.rs): (schema, key, the WinPoint setting); `*` = every
/// key of the schema.
#[cfg_attr(not(test), allow(dead_code))] // the allowlist audit
pub(crate) const LOOK_KEYS: &[(&str, &str, &str)] = &[
    ("org.gnome.desktop.interface", "color-scheme", "theme.mode"),
    (
        "org.gnome.desktop.interface",
        "gtk-theme",
        "theme.gtkFamily",
    ),
    ("org.gnome.desktop.interface", "icon-theme", "theme.mode"),
    (
        "org.gnome.desktop.interface",
        "accent-color",
        "theme.accent",
    ),
    (
        "org.gnome.desktop.wm.preferences",
        "button-layout",
        "theme.captionButtons",
    ),
    ("org.gnome.desktop.background", "*", "wallpaper"),
];

/// The extension's current bindings: each WinPoint key with its accelerators (empty when its schema is not
/// installed: then nothing is held).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Held {
    pub keys: Vec<(String, Vec<String>)>,
}

impl Held {
    /// The WinPoint key that holds `accel` (compared as GNOME compares them), if any.
    pub(crate) fn holder(&self, accel: &str) -> Option<&str> {
        let accel = parse_accel(accel)?;
        self.keys
            .iter()
            .find(|(_, list)| list.iter().any(|a| parse_accel(a).as_ref() == Some(&accel)))
            .map(|(key, _)| key.as_str())
    }
}

/// The accelerator of `value` that the extension holds for a key of `schema`, with the extension key that holds it
/// ("task-view", "quick-settings", …); None when the write takes nothing from WinPoint.
pub(crate) fn held_accel(schema: &str, value: &[String], held: &Held) -> Option<(String, String)> {
    if !KEYBINDING_SCHEMAS.contains(&schema) {
        return None;
    }
    value
        .iter()
        .find_map(|a| held.holder(a).map(|key| (a.clone(), key.to_owned())))
}

/// Where the extension's compiled schema may be: the user's install (scripts/install.py), a system install.
pub(crate) fn extension_schema_dirs() -> Vec<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/share"));
    vec![
        data.join(format!("gnome-shell/extensions/{UUID}/schemas")),
        PathBuf::from(format!("/usr/share/gnome-shell/extensions/{UUID}/schemas")),
    ]
}

/// The extension's schema source: the first of `dirs` with a gschemas.compiled that has it.
pub(crate) fn extension_source(dirs: &[PathBuf]) -> Option<gio::SettingsSchemaSource> {
    dirs.iter()
        .filter(|dir| Path::new(dir).join("gschemas.compiled").is_file())
        .find_map(|dir| {
            let source = gio::SettingsSchemaSource::from_directory(dir, None, false).ok()?;
            source.lookup(EXTENSION_SCHEMA, false).map(|_| source)
        })
}

/// The extension's current bindings, from its schema in `source` (or the default source) on `backend`.
pub(crate) fn held(
    source: Option<&gio::SettingsSchemaSource>,
    backend: Option<&gio::SettingsBackend>,
) -> Held {
    let schema = source
        .and_then(|s| s.lookup(EXTENSION_SCHEMA, false))
        .or_else(|| gio::SettingsSchemaSource::default()?.lookup(EXTENSION_SCHEMA, true));
    let Some(schema) = schema else {
        return Held::default();
    };
    let settings = gio::Settings::new_full(&schema, backend, None);
    // Every string list of the extension's schema is a shortcut (shortcutBridge.js binds them all).
    let mut keys: Vec<String> = schema
        .list_keys()
        .iter()
        .filter(|key| schema.key(key).value_type().as_str() == "as")
        .map(|key| key.to_string())
        .collect();
    keys.sort();
    Held {
        keys: keys
            .into_iter()
            .map(|key| {
                let list = settings.strv(&key).iter().map(|s| s.to_string()).collect();
                (key, list)
            })
            .collect(),
    }
}
