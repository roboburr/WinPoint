//! Instellingen › WinPoint: choose GPU or CPU rendering per WinPoint component/app.
//! Defaults match the 1.0.14 profile: shell, explorer and taskmgr on GPU; the other apps and calendar on CPU.
//! GTK chooses `GSK_RENDERER` before initialization, so changes apply the next time each process starts.
use super::{Builder, Content, Page, PageFuture};
use crate::common;
use kit::controls::{self as c, InfoBar, SettingsCard, SettingsGroup, Severity, Toast, Variant};
use kit::prelude::*;
use kit::t;
use std::cell::Cell;
use std::rc::Rc;

pub const PAGES: &[(&str, Builder)] = &[("winpoint", winpoint)];
pub const CSS: &str = "";

struct Entry {
    key: &'static str,
    icon: &'static str,
    title: (&'static str, &'static str),
    desc: (&'static str, &'static str),
    default_mode: &'static str,
}

const SHELL: Entry = Entry {
    key: "shell",
    icon: "taskbar",
    title: ("Shell", "Shell"),
    desc: (
        "Taakbalk, Start, flyouts en bureaublad (één proces). Standaard: GPU.",
        "Taskbar, Start, flyouts and desktop (one process). Default: GPU.",
    ),
    default_mode: "gpu",
};

const APPS: &[Entry] = &[
    Entry {
        key: "explorer",
        icon: "folder",
        title: ("Verkenner", "File Explorer"),
        desc: ("Standaard: GPU.", "Default: GPU."),
        default_mode: "gpu",
    },
    Entry {
        key: "taskmgr",
        icon: "chart",
        title: ("Taakbeheer", "Task Manager"),
        desc: ("Standaard: GPU.", "Default: GPU."),
        default_mode: "gpu",
    },
    Entry {
        key: "settings",
        icon: "settings",
        title: ("Instellingen", "Settings"),
        desc: ("Standaard: CPU.", "Default: CPU."),
        default_mode: "cpu",
    },
    Entry {
        key: "alles",
        icon: "search",
        title: ("Alles", "Alles"),
        desc: ("Standaard: CPU.", "Default: CPU."),
        default_mode: "cpu",
    },
    Entry {
        key: "disks",
        icon: "disk",
        title: ("Schijven", "Disks"),
        desc: ("Standaard: CPU.", "Default: CPU."),
        default_mode: "cpu",
    },
    Entry {
        key: "defaultapps",
        icon: "open",
        title: ("Standaard-apps", "Default apps"),
        desc: ("Standaard: CPU.", "Default: CPU."),
        default_mode: "cpu",
    },
    Entry {
        key: "installer",
        icon: "app",
        title: ("App-installatieprogramma", "App Installer"),
        desc: ("Standaard: CPU.", "Default: CPU."),
        default_mode: "cpu",
    },
    Entry {
        key: "calendar",
        icon: "calendar",
        title: ("Agenda", "Calendar"),
        desc: (
            "Standaard: CPU. Sluit Agenda en open deze zelf opnieuw na een wijziging.",
            "Default: CPU. Close and reopen Calendar manually after a change.",
        ),
        default_mode: "cpu",
    },
];

fn renderer_card(p: &Page, entry: &Entry) -> SettingsCard {
    let path = format!("winpoint.renderers.{}", entry.key);
    let options = vec![(json!("gpu"), "GPU".to_owned()), (json!("cpu"), "CPU".to_owned())];
    let (card, dd) = common::dropdown_card(
        p,
        entry.icon,
        t(entry.title.0, entry.title.1),
        t(entry.desc.0, entry.desc.1),
        &path,
        options,
        Some(json!(entry.default_mode)),
    );
    dd.widget().set_size_request(112, -1);
    dd.widget().set_widget_name(&format!("winpoint-renderer-{}", entry.key));
    dd.widget()
        .update_property(&[gtk::accessible::Property::Label(t(entry.title.0, entry.title.1))]);
    card
}

fn winpoint(p: Page) -> PageFuture {
    Box::pin(async move {
        let mut out: Content = Vec::new();

        let info = InfoBar::new(
            Severity::Info,
            "",
            t(
                "Kies per onderdeel of GTK op de GPU of op de CPU tekent. Wijzigingen gelden zodra dat onderdeel opnieuw start.",
                "Choose for each part whether GTK renders on the GPU or on the CPU. Changes apply the next time that part restarts.",
            ),
        );
        out.push(info.widget().clone().upcast());

        let shell_group = SettingsGroup::new(t("Bureaublad en shell", "Desktop & shell"), "");
        shell_group.add(renderer_card(&p, &SHELL).widget());

        let restart_card = SettingsCard::new(
            "restart",
            t("WinPoint opnieuw starten", "Restart WinPoint"),
            t(
                "Herstart de shell en openstaande WinPoint-apps zodat nieuwe keuzes direct actief worden (Agenda niet).",
                "Restart the shell and open WinPoint apps so new choices take effect right away (not Calendar).",
            ),
        );
        let restart_btn = c::button(t("Opnieuw starten", "Restart"), Variant::Accent);
        restart_btn.set_widget_name("winpoint-restart-all");
        let restart_sent = Rc::new(Cell::new(false));
        {
            let p2 = p.clone();
            let btn = restart_btn.clone();
            let sent = restart_sent.clone();
            restart_btn.connect_clicked(move |_| {
                if sent.get() {
                    return;
                }
                btn.set_sensitive(false);
                let p3 = p2.clone();
                let btn2 = btn.clone();
                let sent2 = sent.clone();
                p2.spawn(async move {
                    let res = p3.run("shell.restartAll", json!({ "reason": "libraries" })).await;
                    if let Some(v) = res
                        && v["dryRun"] != true
                    {
                        sent2.set(true);
                    } else {
                        btn2.set_sensitive(true);
                    }
                });
            });
        }
        restart_card.set_control(&restart_btn);
        shell_group.add(restart_card.widget());
        out.push(shell_group.widget().clone().upcast());

        let apps_group = SettingsGroup::new(t("WinPoint-apps", "WinPoint apps"), "");
        for entry in APPS {
            apps_group.add(renderer_card(&p, entry).widget());
        }
        out.push(apps_group.widget().clone().upcast());

        let defaults_group = SettingsGroup::new(t("Standaardwaarden", "Defaults"), "");
        let reset_card = SettingsCard::new(
            "refresh",
            t("Standaard rendering herstellen", "Restore default rendering"),
            t(
                "Shell, Verkenner en Taakbeheer op GPU; overige apps en Agenda op CPU.",
                "Shell, File Explorer and Task Manager on GPU; other apps and Calendar on CPU.",
            ),
        );
        let reset_btn = c::button(t("Herstellen", "Reset"), Variant::Standard);
        reset_btn.set_widget_name("winpoint-renderer-reset");
        {
            let p2 = p.clone();
            let btn = reset_btn.clone();
            reset_btn.connect_clicked(move |_| {
                btn.set_sensitive(false);
                let p3 = p2.clone();
                let btn2 = btn.clone();
                p2.spawn(async move {
                    let res = p3.run("settings.reset", json!({ "path": "winpoint.renderers" })).await;
                    btn2.set_sensitive(true);
                    if let Some(v) = res
                        && v["dryRun"] != true
                    {
                        p3.toast(Toast::new(t(
                            "Standaard rendering hersteld.",
                            "Default rendering restored.",
                        )));
                    }
                });
            });
        }
        reset_card.set_control(&reset_btn);
        defaults_group.add(reset_card.widget());
        out.push(defaults_group.widget().clone().upcast());

        out
    })
}

