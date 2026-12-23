//! Native file drags share Explorer's formats. Only an identity-checked self-drop
//! changes desktop positions; external completion/cancellation never mutates files.
//! Files dragged in from Explorer or another app are moved or copied into the desktop folder (at the drop point)
//! or into the folder, Home or Recycle Bin icon under the pointer, by Explorer's rule (drag_files::incoming).
//! Explorer's own path list gives the real paths: a GTK file list from another process may name document-portal
//! copies (/run/user/…/doc/…), which are fine to copy from but not to move.
use super::drag_files::{self, Candidate, Incoming};
use super::grid::{Desk, DropInto, Gesture, toggle};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

const PATHS_MIME: &str = "application/x-win11shell-paths";
/// The Ctrl and Shift an Explorer drag held at the drop (its drag_keys.rs); they decide on Hyprland only.
const KEYS_MIME: &str = "application/x-win11shell-keys";
const URI_MIME: &str = "text/uri-list";

/// A drag from outside this desktop over it: its paths once read (None while they are read, or unreadable), and
/// whether it is WinPoint's (it carries Explorer's path list).
struct Foreign {
    drop: gdk::Drop,
    winpoint: bool,
    paths: Option<Vec<String>>,
}

struct Session {
    desk: Weak<Desk>,
    keys: Vec<String>,
    start: (f64, f64),
    drag: Option<gdk::Drag>,
    dropped: bool,
}

thread_local! {
    static CURRENT: RefCell<Option<Session>> = const { RefCell::new(None) };
    static FOREIGN: RefCell<Option<Foreign>> = const { RefCell::new(None) };
    /// The last drop from another window, for the dev channel: its formats and the keys its source reported.
    static LAST_FOREIGN: RefCell<serde_json::Value> = const { RefCell::new(serde_json::Value::Null) };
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
            "lastForeignDrop": LAST_FOREIGN.with(|l| l.borrow().clone()),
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

fn hover(desk: &Rc<Desk>, drop: &gdk::Drop, x: f64, y: f64) -> gdk::DragAction {
    if !own_drop(desk, drop) {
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

    let target = gtk::DropTargetAsync::new(
        Some(file_formats()),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    let weak = Rc::downgrade(desk);
    target.connect_accept(move |_, drop| {
        weak.upgrade()
            .is_some_and(|desk| own_drop(&desk, drop) || (!desk_drag(drop) && carries_files(drop)))
    });
    let weak = Rc::downgrade(desk);
    target.connect_drag_enter(move |target, drop, x, y| {
        let Some(desk) = weak.upgrade() else {
            return gdk::DragAction::empty();
        };
        let (x, y) = pointer_on(&desk.layer, x, y);
        if own_drop(&desk, drop) {
            return hover(&desk, drop, x, y);
        }
        start_reading(drop);
        hover_foreign(&desk, target, drop, x, y)
    });
    let weak = Rc::downgrade(desk);
    target.connect_drag_motion(move |target, drop, x, y| {
        let Some(desk) = weak.upgrade() else {
            return gdk::DragAction::empty();
        };
        if own_drop(&desk, drop) {
            hover(&desk, drop, x, y)
        } else {
            hover_foreign(&desk, target, drop, x, y)
        }
    });
    let weak = Rc::downgrade(desk);
    target.connect_drag_leave(move |_, drop| {
        FOREIGN.with(|f| {
            let mut f = f.borrow_mut();
            if f.as_ref().is_some_and(|f| &f.drop == drop) {
                f.take();
            }
        });
        if let Some(desk) = weak.upgrade() {
            for tile in desk.tiles.borrow().values() {
                tile.root.remove_css_class("is-drop-target");
            }
        }
    });
    let weak = Rc::downgrade(desk);
    target.connect_drop(move |target, drop, x, y| {
        let Some(desk) = weak.upgrade() else {
            return false;
        };
        let (x, y) = pointer_on(&desk.layer, x, y);
        if own_drop(&desk, drop) {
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
            drop.finish(gdk::DragAction::MOVE);
            return true;
        }
        if desk_drag(drop) || !carries_files(drop) {
            return false;
        }
        let (key, into) = desk.foreign_drop_target(x, y);
        drop_foreign(&desk, target, drop, key, into, Some((x, y)));
        true
    });
    desk.layer.add_controller(target);
}

/// Where the pointer is on `widget` during a drag. Hyprland puts a drag's entry at the middle of a layer surface
/// (wl_data_device.enter 640,400 on a 1280×800 monitor, wherever the pointer came in) and only the motions after it
/// are right: the drop target lit up in the middle, and a file let go before the next motion landed there instead
/// of where it was dropped. So under Hyprland the bridge's pointer (hyprctl cursorpos) wins when it is on this
/// widget's monitor; elsewhere, or when it cannot tell, GTK's own point.
fn pointer_on(widget: &impl IsA<gtk::Widget>, x: f64, y: f64) -> (f64, f64) {
    if !crate::wayland::is_hyprland() {
        return (x, y);
    }
    let widget = widget.as_ref();
    let at = || {
        let on = crate::core::shell()
            .gnome
            .call("pointer.position", &serde_json::json!({}))
            .ok()?;
        let surface = widget.native()?.surface()?;
        let monitor = widget.display().monitor_at_surface(&surface)?;
        if monitor.connector().as_deref() != on["output"].as_str() {
            return None;
        }
        let root = widget.root()?;
        let local =
            gtk::graphene::Point::new(on["localX"].as_f64()? as f32, on["localY"].as_f64()? as f32);
        let p = root.compute_point(widget, &local)?;
        Some((f64::from(p.x()), f64::from(p.y())))
    };
    at().unwrap_or((x, y))
}

/// What the desktop takes from another window: files.
fn file_formats() -> gdk::ContentFormats {
    gdk::ContentFormatsBuilder::new()
        .add_type(gdk::FileList::static_type())
        .add_mime_type(PATHS_MIME)
        .add_mime_type(URI_MIME)
        .build()
}

/// Another monitor's desktop (screens.rs) takes files as well, as Windows' desktop does on every display: they go
/// into the desktop folder by the same rules (move, copy, Ctrl, Shift) and appear on the main display's desktop,
/// where its icons live, at the first free spot. A drag of the desktop's own icons stays on the main display.
pub fn install_screen(desk: &Rc<Desk>, layer: &gtk::Widget) {
    let target = gtk::DropTargetAsync::new(
        Some(file_formats()),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    let weak = Rc::downgrade(desk);
    target.connect_accept(move |_, drop| {
        weak.upgrade()
            .is_some_and(|desk| !own_drop(&desk, drop) && !desk_drag(drop) && carries_files(drop))
    });
    let weak = Rc::downgrade(desk);
    target.connect_drag_enter(move |target, drop, _, _| {
        let Some(desk) = weak.upgrade() else {
            return gdk::DragAction::empty();
        };
        start_reading(drop);
        hover_screen(&desk, target, drop)
    });
    let weak = Rc::downgrade(desk);
    target.connect_drag_motion(move |target, drop, _, _| {
        weak.upgrade().map_or(gdk::DragAction::empty(), |desk| {
            hover_screen(&desk, target, drop)
        })
    });
    target.connect_drag_leave(|_, drop| {
        FOREIGN.with(|f| {
            let mut f = f.borrow_mut();
            if f.as_ref().is_some_and(|f| &f.drop == drop) {
                f.take();
            }
        });
    });
    let weak = Rc::downgrade(desk);
    target.connect_drop(move |target, drop, _, _| {
        let Some(desk) = weak.upgrade() else {
            return false;
        };
        if own_drop(&desk, drop) || desk_drag(drop) || !carries_files(drop) {
            return false;
        }
        drop_foreign(&desk, target, drop, None, desktop_folder(&desk), None);
        true
    });
    layer.add_controller(target);
}

/// The desktop folder as a drop's destination (none while the desktop has not read it yet).
fn desktop_folder(desk: &Desk) -> Option<DropInto> {
    Some(desk.s.borrow().dir.clone())
        .filter(|dir| !dir.is_empty())
        .map(DropInto::Folder)
}

/// The pointer over another monitor's desktop: move or copy into the desktop folder, as `hover_foreign` decides.
fn hover_screen(desk: &Desk, target: &gtk::DropTargetAsync, drop: &gdk::Drop) -> gdk::DragAction {
    let Some(into) = desktop_folder(desk) else {
        return gdk::DragAction::empty();
    };
    let (ctrl, shift) = modifiers(target);
    FOREIGN
        .with(|f| {
            let f = f.borrow();
            let f = f.as_ref().filter(|f| &f.drop == drop)?;
            verdict(&into, f.paths.as_deref(), f.winpoint, ctrl, shift)
        })
        .map_or(gdk::DragAction::empty(), |(_, action)| action)
}

/// A drag that started on a desktop of this process but is not this desktop's own drop (another monitor's desktop
/// takes it as a self-drop there; here it changes nothing).
fn desk_drag(drop: &gdk::Drop) -> bool {
    let Some(drag) = drop.drag() else {
        return false;
    };
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .is_some_and(|s| s.drag.as_ref() == Some(&drag))
    })
}

/// Files: WinPoint's path list, a URI list, or anything GTK reads as a file list (the document portal's types).
fn carries_files(drop: &gdk::Drop) -> bool {
    let formats = drop.formats();
    formats.contain_mime_type(PATHS_MIME)
        || formats.contain_mime_type(URI_MIME)
        || formats
            .union_deserialize_types()
            .contains_type(gdk::FileList::static_type())
}

/// Ctrl and Shift of the drag: the event's, and the keyboard's (Explorer's dnd.rs pointer).
fn modifiers(target: &gtk::DropTargetAsync) -> (bool, bool) {
    let mut m = target.current_event_state();
    if let Some(kb) = gdk::Display::default()
        .and_then(|d| d.default_seat())
        .and_then(|s| s.keyboard())
    {
        m |= kb.modifier_state();
    }
    (
        m.contains(gdk::ModifierType::CONTROL_MASK),
        m.contains(gdk::ModifierType::SHIFT_MASK),
    )
}

/// Read a foreign drag's paths once, while it hovers, so the pointer shows move or copy (or nothing) already.
fn start_reading(drop: &gdk::Drop) {
    let fresh = FOREIGN.with(|f| {
        let mut f = f.borrow_mut();
        if f.as_ref().is_some_and(|f| &f.drop == drop) {
            return false;
        }
        *f = Some(Foreign {
            drop: drop.clone(),
            winpoint: drop.formats().contain_mime_type(PATHS_MIME),
            paths: None,
        });
        true
    });
    if !fresh {
        return;
    }
    let drop = drop.clone();
    glib::spawn_future_local(async move {
        let paths = read_paths(&drop).await;
        FOREIGN.with(|f| {
            if let Some(f) = f.borrow_mut().as_mut().filter(|f| f.drop == drop) {
                f.paths = paths;
            }
        });
    });
}

/// The dragged paths: Explorer's path list when there is one, else the local files of the file list.
/// The drop's data of one MIME type.
async fn read_bytes(drop: &gdk::Drop, mime: &str) -> Option<glib::Bytes> {
    let (stream, _) = drop
        .read_future(&[mime], glib::Priority::DEFAULT)
        .await
        .ok()?;
    let out = gio::MemoryOutputStream::new_resizable();
    out.splice_future(
        &stream,
        gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET,
        glib::Priority::DEFAULT,
    )
    .await
    .ok()?;
    Some(out.steal_as_bytes())
}

/// The keys an Explorer drag held at the drop; none from another app, or if Explorer does not answer at once.
async fn read_keys(drop: &gdk::Drop) -> Option<(bool, bool)> {
    if !drop.formats().contain_mime_type(KEYS_MIME) {
        return None;
    }
    let bytes = glib::future_with_timeout(
        std::time::Duration::from_millis(500),
        read_bytes(drop, KEYS_MIME),
    )
    .await
    .ok()??;
    drag_files::reported_keys(&bytes)
}

async fn read_paths(drop: &gdk::Drop) -> Option<Vec<String>> {
    if drop.formats().contain_mime_type(PATHS_MIME) {
        let bytes = read_bytes(drop, PATHS_MIME).await?;
        let paths: Vec<String> = serde_json::from_slice(&bytes).ok()?;
        return Some(
            paths
                .into_iter()
                .filter(|p| std::path::Path::new(p).is_absolute())
                .collect(),
        );
    }
    let value = drop
        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
        .await
        .ok()?;
    let list = value.get::<gdk::FileList>().ok()?;
    Some(
        list.files()
            .iter()
            .filter_map(|f| f.path())
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
    )
}

/// The same file system (a move is a rename there): the dragged item itself (not what a link points to).
fn same_drive(path: &str, dest: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(path), std::fs::metadata(dest)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

/// What a drop does: move or copy into a folder, or (only a drag of WinPoint's, without Ctrl) to the Recycle Bin.
/// `paths` None (still being read): a guess for the pointer, made again with the paths at the drop.
fn verdict(
    into: &DropInto,
    paths: Option<&[String]>,
    winpoint: bool,
    ctrl: bool,
    shift: bool,
) -> Option<(DropInto, gdk::DragAction)> {
    match (into, paths) {
        (DropInto::Trash, Some([])) => None,
        (DropInto::Trash, _) => {
            (winpoint && !ctrl).then_some((DropInto::Trash, gdk::DragAction::MOVE))
        }
        (DropInto::Folder(dest), Some(paths)) => {
            let same = paths.first().is_some_and(|p| same_drive(p, dest));
            let action = match drag_files::incoming(paths, dest, ctrl, shift, winpoint, same)? {
                Incoming::Move => gdk::DragAction::MOVE,
                Incoming::Copy => gdk::DragAction::COPY,
            };
            Some((into.clone(), action))
        }
        (DropInto::Folder(_), None) => {
            let action = if ctrl || (!shift && !winpoint) {
                gdk::DragAction::COPY
            } else {
                gdk::DragAction::MOVE
            };
            Some((into.clone(), action))
        }
    }
}

fn hover_foreign(
    desk: &Rc<Desk>,
    target: &gtk::DropTargetAsync,
    drop: &gdk::Drop,
    x: f64,
    y: f64,
) -> gdk::DragAction {
    let (key, into) = desk.foreign_drop_target(x, y);
    let (ctrl, shift) = modifiers(target);
    let action = into
        .and_then(|into| {
            FOREIGN.with(|f| {
                let f = f.borrow();
                let f = f.as_ref().filter(|f| &f.drop == drop)?;
                verdict(&into, f.paths.as_deref(), f.winpoint, ctrl, shift)
            })
        })
        .map(|(_, action)| action);
    for (k, tile) in desk.tiles.borrow().iter() {
        toggle(
            &tile.root,
            "is-drop-target",
            action.is_some() && key.as_ref() == Some(k),
        );
    }
    action.unwrap_or(gdk::DragAction::empty())
}

/// Read the paths (if hovering had not yet), decide with the keys held at the drop, finish the drop and let the
/// desktop do the work. `key` is the icon dropped on (lit while hovering); `point` where on the desktop new
/// items go (None: its first free spot, a drop on another monitor).
fn drop_foreign(
    desk: &Rc<Desk>,
    target: &gtk::DropTargetAsync,
    drop: &gdk::Drop,
    key: Option<String>,
    into: Option<DropInto>,
    point: Option<(f64, f64)>,
) {
    let keys = modifiers(target);
    let chosen = drop.actions();
    let chosen = (
        chosen == gdk::DragAction::COPY,
        chosen == gdk::DragAction::MOVE,
    );
    let follows_keys = !crate::wayland::is_hyprland();
    let known = FOREIGN.with(|f| {
        f.borrow_mut()
            .take()
            .filter(|f| &f.drop == drop)
            .map(|f| (f.winpoint, f.paths))
    });
    if let Some(tile) = key
        .as_ref()
        .and_then(|k| desk.tiles.borrow().get(k).map(|t| t.root.clone()))
    {
        tile.remove_css_class("is-drop-target");
    }
    let (desk, drop) = (desk.clone(), drop.clone());
    glib::spawn_future_local(async move {
        let winpoint = drop.formats().contain_mime_type(PATHS_MIME);
        let reported = read_keys(&drop).await;
        LAST_FOREIGN.with(|l| {
            *l.borrow_mut() = serde_json::json!({
                "formats": drop.formats().mime_types().iter().map(ToString::to_string).collect::<Vec<_>>(),
                "reportedKeys": reported.map(|(ctrl, shift)| serde_json::json!({"ctrl": ctrl, "shift": shift})),
            });
        });
        let (ctrl, shift) = drag_files::drop_keys(keys, chosen, reported, follows_keys);
        let paths = match known {
            Some((_, Some(paths))) => Some(paths),
            _ => read_paths(&drop).await,
        };
        let decided = into.zip(paths).and_then(|(into, paths)| {
            let (into, action) = verdict(&into, Some(&paths), winpoint, ctrl, shift)?;
            Some((into, action, paths))
        });
        let Some((into, action, paths)) = decided else {
            drop.finish(gdk::DragAction::empty());
            return;
        };
        drop.finish(action);
        match into {
            DropInto::Trash => desk.trash_items(
                paths
                    .into_iter()
                    .map(|path| {
                        // the Recycle Bin's message names it ("“x.txt” staat nu in de Prullenbak")
                        let name = std::path::Path::new(&path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        super::grid::Item {
                            key: path.clone(),
                            label: name.clone(),
                            name,
                            path,
                            ..Default::default()
                        }
                    })
                    .collect(),
            ),
            DropInto::Folder(dest) => {
                let point = point.filter(|_| dest == desk.s.borrow().dir);
                desk.receive(paths, dest, action == gdk::DragAction::COPY, point);
            }
        }
    });
}
