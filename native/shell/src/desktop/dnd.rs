//! Native file drags share Explorer's formats. Only an identity-checked self-drop
//! changes desktop positions; external completion/cancellation never mutates files.
use super::drag_files::{self, Candidate};
use super::grid::{Desk, Gesture, toggle};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

const PATHS_MIME: &str = "application/x-win11shell-paths";

struct Session {
    desk: Weak<Desk>,
    keys: Vec<String>,
    start: (f64, f64),
    drag: Option<gdk::Drag>,
    dropped: bool,
}

thread_local! {
    static CURRENT: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Exposed only by the existing opt-in dev channel; no filenames or payload bytes.
pub(super) fn diagnostic(desk: &Desk) -> serde_json::Value {
    CURRENT.with(|current| {
        let current = current.borrow();
        let session = current.as_ref().filter(|s| s.desk.upgrade().is_some_and(|d| d.window == desk.window));
        let drag = session.and_then(|s| s.drag.as_ref());
        serde_json::json!({
            "present": session.is_some(),
            "dragPresent": drag.is_some(),
            "dropped": session.is_some_and(|s| s.dropped),
            "keyCount": session.map_or(0, |s| s.keys.len()),
            "formats": drag.map(|d| d.formats().mime_types().iter().map(ToString::to_string).collect::<Vec<_>>()),
            "actions": drag.map(|d| d.actions().bits()),
            "selectedAction": drag.map(|d| d.selected_action().bits()),
        })
    })
}

pub fn active(desk: &Desk) -> bool {
    CURRENT.with(|current| {
        current.borrow().as_ref().is_some_and(|s| {
            s.drag.is_some() && s.desk.upgrade().is_some_and(|d| d.window == desk.window)
        })
    })
}

fn own_drop(desk: &Desk, drop: &gdk::Drop) -> bool {
    let Some(drag) = drop.drag() else {
        return false;
    };
    CURRENT.with(|current| {
        current.borrow().as_ref().is_some_and(|s| {
            !s.dropped
                && s.drag.as_ref() == Some(&drag)
                && s.desk.upgrade().is_some_and(|d| d.window == desk.window)
        })
    })
}

pub fn clear(desk: &Rc<Desk>, drag: Option<&gdk::Drag>) {
    let keys = CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        let session = current.as_ref()?;
        if !session
            .desk
            .upgrade()
            .is_some_and(|d| d.window == desk.window)
            || drag.is_some_and(|drag| session.drag.as_ref() != Some(drag))
        {
            return None;
        }
        current.take().map(|s| s.keys)
    });
    if let Some(keys) = keys {
        desk.layer.remove_css_class("is-dragging");
        for (key, tile) in desk.tiles.borrow().iter() {
            if keys.contains(key) {
                tile.root.remove_css_class("dt-ghost");
            }
            tile.root.remove_css_class("is-drop-target");
        }
        // No drop/save/delete here, including GDK's delete_data=true for MOVE.
        if desk.alive.get() {
            desk.render();
        }
    }
}

fn provider(paths: &[String]) -> gdk::ContentProvider {
    let files: Vec<_> = paths.iter().map(gio::File::for_path).collect();
    let list = gdk::FileList::from_array(&files);
    let uris = files
        .iter()
        .map(|file| file.uri().to_string())
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n";
    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&list.to_value()),
        gdk::ContentProvider::for_bytes(
            "text/uri-list",
            &glib::Bytes::from_owned(uris.into_bytes()),
        ),
        gdk::ContentProvider::for_bytes(
            PATHS_MIME,
            &glib::Bytes::from_owned(serde_json::to_vec(paths).unwrap_or_default()),
        ),
        gdk::ContentProvider::for_bytes(
            "text/plain;charset=utf-8",
            &glib::Bytes::from_owned(paths.join("\n").into_bytes()),
        ),
    ])
}

fn hover(desk: &Rc<Desk>, target: &gtk::DropTarget, x: f64, y: f64) -> gdk::DragAction {
    if !target
        .current_drop()
        .is_some_and(|drop| own_drop(desk, &drop))
    {
        return gdk::DragAction::empty();
    }
    let keys = CURRENT
        .with(|current| current.borrow().as_ref().map(|s| s.keys.clone()))
        .unwrap_or_default();
    let destination = desk.native_drop_target(x, y, &keys);
    for (key, tile) in desk.tiles.borrow().iter() {
        toggle(
            &tile.root,
            "is-drop-target",
            destination.as_ref() == Some(key),
        );
    }
    gdk::DragAction::MOVE
}

pub fn install(desk: &Rc<Desk>) {
    let source = gtk::DragSource::new();
    // Observe the press/motion before the manual preview's bubble gesture can
    // consume it. A special icon returns no provider and keeps its local drag.
    source.set_propagation_phase(gtk::PropagationPhase::Capture);
    source.set_button(gdk::BUTTON_PRIMARY);
    // Like Explorer, MOVE is performed by the destination; never by drag-end.
    source.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
    let weak = Rc::downgrade(desk);
    source.connect_prepare(move |source, x, y| {
        let desk = weak.upgrade()?;
        if desk.s.borrow().renaming.is_some() || desk.more.popover().is_some_and(|p| p.is_visible())
        {
            return None;
        }
        let lead = {
            let state = desk.s.borrow();
            match &state.gesture {
                Some(Gesture::Press { key, .. }) => Some(key.clone()),
                Some(Gesture::Drag { lead, .. }) => Some(lead.clone()),
                _ => desk.hit(x, y, &[]),
            }
        }?;
        let (paths, keys, start) = {
            let state = desk.s.borrow();
            let items: Vec<_> = state
                .model
                .iter()
                .map(|it| Candidate {
                    key: &it.key,
                    path: &it.path,
                    special: it.special.is_some(),
                    selected: state.selected.contains(&it.key),
                })
                .collect();
            let paths = drag_files::paths(&lead, &items)?
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let mut keys = vec![lead.clone()];
            if state.selected.contains(&lead) {
                keys.extend(
                    state
                        .model
                        .iter()
                        .filter(|it| it.key != lead && state.selected.contains(&it.key))
                        .map(|it| it.key.clone()),
                );
            }
            let start = match &state.gesture {
                Some(Gesture::Press { x, y, .. } | Gesture::Drag { x, y, .. }) => (*x, *y),
                _ => (x, y),
            };
            (paths, keys, start)
        };
        // GtkDragSource claims this sequence. Stop the manual preview now; its
        // later drag-end/cancel signals must not turn an external drop into a grid move.
        desk.cancel_gesture();
        if !desk.s.borrow().selected.contains(&lead) {
            desk.select_only(Some(lead.clone()));
        }
        if let Some(tile) = desk.tiles.borrow().get(&lead) {
            let image = gtk::WidgetPaintable::new(Some(&tile.root));
            source.set_icon(Some(&image), 16, 16);
        }
        CURRENT.with(|current| {
            *current.borrow_mut() = Some(Session {
                desk: Rc::downgrade(&desk),
                keys,
                start,
                drag: None,
                dropped: false,
            })
        });
        Some(provider(&paths))
    });
    let weak = Rc::downgrade(desk);
    source.connect_drag_begin(move |_, drag| {
        if let Some(desk) = weak.upgrade() {
            CURRENT.with(|current| {
                if let Some(session) = current.borrow_mut().as_mut() {
                    session.drag = Some(drag.clone());
                    desk.layer.add_css_class("is-dragging");
                    for key in &session.keys {
                        if let Some(tile) = desk.tiles.borrow().get(key) {
                            tile.root.add_css_class("dt-ghost");
                        }
                    }
                }
            });
        }
    });
    let weak = Rc::downgrade(desk);
    source.connect_drag_end(move |_, drag, _delete_data| {
        if let Some(desk) = weak.upgrade() {
            clear(&desk, Some(drag));
        }
    });
    let weak = Rc::downgrade(desk);
    source.connect_drag_cancel(move |_, drag, _| {
        if let Some(desk) = weak.upgrade() {
            clear(&desk, Some(drag));
        }
        false
    });
    desk.layer.add_controller(source);

    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::MOVE);
    let weak = Rc::downgrade(desk);
    target.connect_accept(move |_, drop| weak.upgrade().is_some_and(|desk| own_drop(&desk, drop)));
    let weak = Rc::downgrade(desk);
    target.connect_enter(move |target, x, y| {
        weak.upgrade()
            .map_or(gdk::DragAction::empty(), |desk| hover(&desk, target, x, y))
    });
    let weak = Rc::downgrade(desk);
    target.connect_motion(move |target, x, y| {
        weak.upgrade()
            .map_or(gdk::DragAction::empty(), |desk| hover(&desk, target, x, y))
    });
    let weak = Rc::downgrade(desk);
    target.connect_leave(move |_| {
        if let Some(desk) = weak.upgrade() {
            for tile in desk.tiles.borrow().values() {
                tile.root.remove_css_class("is-drop-target");
            }
        }
    });
    let weak = Rc::downgrade(desk);
    target.connect_drop(move |target, _, x, y| {
        let Some(desk) = weak.upgrade() else {
            return false;
        };
        if !target
            .current_drop()
            .is_some_and(|drop| own_drop(&desk, &drop))
        {
            return false;
        }
        let session = CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            let session = current.as_mut()?;
            session.dropped = true;
            Some((session.start, session.keys.clone()))
        });
        let Some((start, keys)) = session else {
            return false;
        };
        desk.native_drop(start, keys, x, y);
        true
    });
    desk.layer.add_controller(target);
}
