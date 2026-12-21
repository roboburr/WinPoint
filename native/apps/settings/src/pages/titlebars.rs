//! Apps › Titelbalken and the same choice in the app's advanced options.
use super::{Builder, Content, Page, PageFuture};
use crate::common;
use kit::controls::{self as c, Dropdown, SearchBox, SettingsCard, SettingsGroup};
use kit::prelude::*;
use kit::t;
use std::collections::{HashMap, HashSet};

pub const PAGES: &[(&str, Builder)] = &[("titlebars", titlebars)];
const PATH: &str = "windows.titlebarOverrides";

fn desktop_id(id: &str) -> String {
    let mut key = id.trim().to_lowercase();
    if key.ends_with(".desktop") {
        key.truncate(key.len() - ".desktop".len());
    }
    key
}

fn native_window(id: &str) -> bool {
    let id = desktop_id(id);
    id.starts_with("io.github.win11shell.") || id.starts_with("win11shell-")
}

/// The old per-desktop lists apply until an explicit choice, including Auto, takes precedence.
fn choices(windows: &Value) -> HashMap<String, &'static str> {
    let mut out = HashMap::new();
    for (field, mode) in [
        ("forceTitlebar", "always"),
        ("hideTitlebarHyprland", "never"),
    ] {
        for id in windows[field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            out.insert(desktop_id(id), mode);
        }
    }
    if let Some(overrides) = windows["titlebarOverrides"].as_object() {
        for (id, value) in overrides {
            let mode = match value.as_str() {
                Some("auto") => "auto",
                Some("always") => "always",
                Some("never") => "never",
                _ => continue,
            };
            out.insert(desktop_id(id), mode);
        }
    }
    out.remove("");
    out
}

/// Desktop IDs contain dots, so write one object instead of treating each ID as a settings path.
fn with_choice(overrides: Value, id: &str, mode: &str) -> Value {
    let key = desktop_id(id);
    if key.is_empty() || !matches!(mode, "auto" | "always" | "never") {
        return overrides;
    }
    let mut map = match overrides {
        Value::Object(map) => map,
        _ => Default::default(),
    };
    map.retain(|other, _| desktop_id(other) != key);
    map.insert(key, json!(mode));
    Value::Object(map)
}

fn dropdown(p: &Page, id: &str, label: &str) -> Dropdown {
    let control = Dropdown::simple(
        &[
            ("auto", t("Automatisch", "Automatic")),
            ("always", t("Altijd tonen", "Always show")),
            ("never", t("Nooit tonen", "Never show")),
        ],
        Some("auto"),
    );
    control.widget().set_size_request(160, -1);
    control
        .widget()
        .update_property(&[gtk::accessible::Property::Label(label)]);
    control.widget().set_sensitive(!desktop_id(id).is_empty() && !native_window(id));
    let (page, id) = (p.clone(), id.to_owned());
    control.connect_changed(move |mode| {
        let next = with_choice(page.setting(PATH), &id, mode);
        common::set_setting(&page, PATH, next, |_| {});
    });
    control
}

/// Read once per page, including optimistic writes, external updates and rollbacks on errors.
fn bind(p: &Page, controls: Vec<(String, Dropdown)>) {
    let sync = move |windows: &Value| {
        let modes = choices(windows);
        for (key, control) in &controls {
            let mode = modes.get(key).copied().unwrap_or("auto");
            if control.selected().as_deref() != Some(mode) {
                control.set_selected(Some(mode));
            }
        }
    };
    sync(&p.setting("windows"));
    p.on_settings(move |settings, path| {
        if path.is_none_or(|path| path == "windows" || path.starts_with("windows.")) {
            sync(&settings["windows"]);
        }
    });
}

fn explanation() -> &'static str {
    t(
        "Bij Automatisch bepaalt WinPoint of een extra titelbalk nodig is. De eigen titelbalk van de app blijft ongewijzigd.",
        "With Automatic, WinPoint decides whether to add a title bar. The app’s own title bar stays unchanged.",
    )
}

pub(super) fn window_section(p: &Page, id: &str) -> SettingsGroup {
    let group = SettingsGroup::new(t("Venster", "Window"), "");
    let title = t("Titelbalk", "Title bar");
    let description = if native_window(id) {
        t("Deze WinPoint-app heeft eigen vensterknoppen.", "This WinPoint app has its own window controls.")
    } else {
        explanation()
    };
    let card = SettingsCard::new("window", title, description);
    let control = dropdown(p, id, title);
    control.widget().set_widget_name("st-app-advanced-titlebar");
    card.set_control(control.widget());
    group.add(card.widget());
    bind(p, vec![(desktop_id(id), control)]);
    group
}

fn titlebars(p: Page) -> PageFuture {
    Box::pin(async move {
        let result = p.call("apps.list", json!({})).await;
        if !p.alive() {
            return Content::new();
        }
        let Ok(Value::Array(mut apps)) = result else {
            return vec![
                common::notice(t(
                    "De lijst met apps is niet beschikbaar.",
                    "The list of apps isn’t available.",
                ))
                .widget()
                .clone()
                .upcast(),
            ];
        };
        apps.sort_by(|a, b| {
            kit::format::compare_natural(common::s(&a["name"]), common::s(&b["name"]))
        });
        let search = SearchBox::new(Some(t("Apps zoeken", "Search apps")));
        search.widget().set_widget_name("titlebars-search");
        let header = SettingsGroup::new("", explanation());
        header.add(search.widget());
        let count = c::label("", "st-count", false);
        let list = SettingsGroup::new("", "");
        list.items().set_widget_name("titlebars-list");
        let mut seen = HashSet::new();
        let mut controls = Vec::new();
        let mut rows = Vec::new();
        for app in apps.iter().filter(|a| a["noDisplay"] != true) {
            let id = common::s(&app["id"]);
            let key = desktop_id(id);
            if key.is_empty() || native_window(id) || !seen.insert(key.clone()) {
                continue;
            }
            let name = app["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
            let icon = app["icon"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
            let card = SettingsCard::new("", name, "");
            card.widget().add_css_class("st-app-row");
            card.set_icon_widget(&kit::icons::app_icon(icon, 32));
            let label = common::fill(
                t("Titelbalk voor {app}", "Title bar for {app}"),
                &[("app", name)],
            );
            let control = dropdown(&p, id, &label);
            control
                .widget()
                .set_widget_name(&format!("titlebars-mode-{id}"));
            card.set_control(control.widget());
            list.add(card.widget());
            controls.push((key, control));
            rows.push((format!("{name} {id}").to_lowercase(), card.widget().clone()));
        }
        bind(&p, controls);
        let counter = count.clone();
        let filter = move |query: &str| {
            let q = query.trim().to_lowercase();
            let mut shown = 0;
            for (terms, row) in &rows {
                let visible = terms.contains(&q);
                row.set_visible(visible);
                shown += i64::from(visible);
            }
            counter.set_label(&match shown {
                0 => t("Geen apps gevonden", "No apps found").to_owned(),
                n => common::plural(
                    n,
                    t("1 app gevonden", "1 app found"),
                    t("{n} apps gevonden", "{n} apps found"),
                ),
            });
        };
        filter("");
        search.connect_changed(filter);
        let page = p.clone();
        p.on("apps.changed", move |_| page.refresh());
        vec![
            header.widget().clone().upcast(),
            count.upcast(),
            list.widget().clone().upcast(),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_hide_wins_and_explicit_auto_beats_both_lists() {
        let mut windows = json!({
            "forceTitlebar": ["Org.One.desktop", "Two", "Three", "  "],
            "hideTitlebarHyprland": [" TWO.DESKTOP ", "Three.desktop", "Four", null],
            "titlebarOverrides": {"three": "auto", "FOUR.desktop": "always", "Five": "never", "two": "invalid"}
        });
        let modes = choices(&windows);
        assert_eq!(modes["org.one"], "always");
        assert_eq!(modes["two"], "never");
        assert_eq!(modes["three"], "auto");
        assert_eq!(modes["four"], "always");
        assert_eq!(modes["five"], "never");
        assert!(!modes.contains_key(""));
        windows["titlebarOverrides"] = with_choice(
            windows["titlebarOverrides"].clone(),
            "org.ONE.desktop",
            "auto",
        );
        assert_eq!(choices(&windows)["org.one"], "auto");
    }

    #[test]
    fn writes_one_normalised_key_and_preserves_unrelated_apps() {
        let original =
            json!({"Org.App.DESKTOP": "never", "org.app": "always", "other.desktop": "never"});
        let next = with_choice(original, " Org.App.desktop ", "auto");
        assert_eq!(next, json!({"org.app": "auto", "other.desktop": "never"}));
        assert_eq!(with_choice(next.clone(), " ", "always"), next);
        assert_eq!(
            with_choice(Value::Null, "Org.Other.desktop", "always"),
            json!({"org.other": "always"})
        );
        assert!(choices(&Value::Null).is_empty());
    }
}
