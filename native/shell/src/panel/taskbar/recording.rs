//! The taskbar tray's screen-recording / screen-sharing indicator: mirrors GNOME Shell's
//! ScreenRecordingIndicator & ScreenSharingIndicator so active screencasts stay visible
//! and stoppable directly from the WinPoint taskbar.
use super::util;
use crate::core::Shell;
use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub struct Recording {
    shell: Rc<Shell>,
    pub button: gtk::Button,
    label: gtk::Label,
    active: Cell<bool>,
    recording: Cell<bool>,
    sharing: Cell<bool>,
    elapsed: Cell<u64>,
    tick: RefCell<Option<glib::SourceId>>,
}

pub fn build(shell: &Rc<Shell>, strip: &gtk::Widget) -> Rc<Recording> {
    let button = super::edge::button();
    button.add_css_class("w11-tb-hit");
    button.add_css_class("w11-tb-rec");
    button.set_widget_name("tb-recording");
    button.set_visible(false);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_valign(gtk::Align::Center);
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("w11-tb-rec-dot");
    dot.set_valign(gtk::Align::Center);
    let label = gtk::Label::new(Some("0:00"));
    label.add_css_class("w11-tb-rec-label");
    label.set_valign(gtk::Align::Center);
    let stop = crate::icons::glyph("stop", 11);
    stop.add_css_class("w11-tb-rec-stop");
    stop.set_valign(gtk::Align::Center);
    row.append(&dot);
    row.append(&label);
    row.append(&stop);
    button.set_child(Some(&row));

    let rec = Rc::new(Recording {
        shell: shell.clone(),
        button,
        label,
        active: Cell::new(false),
        recording: Cell::new(false),
        sharing: Cell::new(false),
        elapsed: Cell::new(0),
        tick: RefCell::new(None),
    });

    let weak = Rc::downgrade(&rec);
    rec.button.connect_clicked(move |_| {
        if let Some(r) = weak.upgrade() {
            r.stop();
        }
    });

    let right = gtk::GestureClick::new();
    right.set_button(gdk::BUTTON_SECONDARY);
    let (weak, strip_ref) = (Rc::downgrade(&rec), strip.clone());
    right.connect_pressed(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        if let Some(r) = weak.upgrade() {
            r.menu(&strip_ref, util::center_x(&r.button, &strip_ref));
        }
    });
    rec.button.add_controller(right);

    let weak = Rc::downgrade(&rec);
    shell.on("panel.recordingChanged", move |_, data| {
        if let Some(r) = weak.upgrade() {
            r.apply(data);
        }
    });
    let weak = Rc::downgrade(&rec);
    shell.on("settings.changed", move |_, _| {
        if let Some(r) = weak.upgrade() {
            r.render();
        }
    });

    rec.reload();
    rec
}

impl Recording {
    fn reload(self: &Rc<Self>) {
        if let Ok(state) = self.shell.gnome.call("panel.recordingStatus", &json!({})) {
            self.apply(&state);
        }
    }

    fn apply(self: &Rc<Self>, data: &Value) {
        let recording = data["recording"].as_bool().unwrap_or(false);
        let sharing = data["sharing"].as_bool().unwrap_or(false);
        let active = recording || sharing;
        let elapsed = data["elapsed"].as_u64().unwrap_or(0);
        let was_active = self.active.replace(active);
        self.recording.set(recording);
        self.sharing.set(sharing);
        self.elapsed.set(elapsed);
        if active && !was_active {
            self.start_tick();
        } else if !active {
            self.stop_tick();
        }
        self.render();
    }

    fn start_tick(self: &Rc<Self>) {
        self.stop_tick();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(r) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !r.active.get() {
                r.tick.borrow_mut().take();
                return glib::ControlFlow::Break;
            }
            r.elapsed.set(r.elapsed.get() + 1);
            r.render();
            glib::ControlFlow::Continue
        });
        *self.tick.borrow_mut() = Some(id);
    }

    fn stop_tick(&self) {
        if let Some(id) = self.tick.borrow_mut().take() {
            id.remove();
        }
    }

    fn render(&self) {
        let active = self.active.get();
        self.button.set_visible(active);
        if !active {
            return;
        }
        let secs = self.elapsed.get();
        let text = if self.recording.get() {
            format!("{}:{:02}", secs / 60, secs % 60)
        } else {
            self.shell.t("Delen", "Sharing")
        };
        if self.label.text() != text {
            self.label.set_text(&text);
        }
        let tip = if self.recording.get() {
            self.shell.t("Schermopname actief: klik om te stoppen", "Screen recording active: click to stop")
        } else {
            self.shell.t("Scherm delen actief: klik om te stoppen", "Screen sharing active: click to stop")
        };
        self.button.set_tooltip_text(Some(&tip));
    }

    fn stop(self: &Rc<Self>) {
        let shell = self.shell.clone();
        shell.gnome.send("panel.stopRecording", json!({}));
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(200), move || {
            if let Some(r) = weak.upgrade() {
                r.reload();
            }
        });
    }

    fn menu(self: &Rc<Self>, strip: &gtk::Widget, x: i32) {
        let weak = Rc::downgrade(self);
        let label = if self.recording.get() {
            self.shell.t("Schermopname stoppen", "Stop screen recording")
        } else {
            self.shell.t("Scherm delen stoppen", "Stop screen sharing")
        };
        util::popup_menu(
            strip,
            x,
            vec![util::item(label, move || {
                if let Some(r) = weak.upgrade() {
                    r.stop();
                }
            })],
        );
    }
}

