//! Pure selection policy for file drags; special desktop objects are local icons.
use std::collections::HashSet;
use std::path::Path;

pub struct Candidate<'a> {
    pub key: &'a str,
    pub path: &'a str,
    pub special: bool,
    pub selected: bool,
}

/// A selected file drags the selected real files in model order; an unselected
/// lead drags just itself. Starting on a special icon never exports other files.
pub fn paths<'a>(lead: &str, items: &[Candidate<'a>]) -> Option<Vec<&'a str>> {
    let lead_item = items.iter().find(|it| it.key == lead)?;
    if lead_item.special || !Path::new(lead_item.path).is_absolute() {
        return None;
    }
    let mut seen = HashSet::new();
    let paths: Vec<_> = items
        .iter()
        .filter(|it| {
            if lead_item.selected {
                it.selected
            } else {
                it.key == lead
            }
        })
        .filter(|it| !it.special && Path::new(it.path).is_absolute())
        .filter_map(|it| seen.insert(it.path).then_some(it.path))
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// What a drop of files from outside the desktop does with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incoming {
    Move,
    Copy,
}

/// Explorer's rule (its dnd.rs drop_info) for files dropped on the desktop or one of its folders, `dest`: nothing
/// into a dragged folder itself or below it, nor into the folder all of them are in already (without Ctrl); copy
/// with Ctrl, from another app, or to another drive; move with Shift, or a drag of WinPoint's (Explorer's, with its
/// path list) on the same drive.
pub fn incoming(
    paths: &[String],
    dest: &str,
    ctrl: bool,
    shift: bool,
    winpoint: bool,
    same_drive: bool,
) -> Option<Incoming> {
    let dest = dest.trim_end_matches('/');
    if paths.is_empty() || dest.is_empty() {
        return None;
    }
    let inside = |p: &str| {
        let p = p.trim_end_matches('/');
        dest == p
            || dest
                .strip_prefix(p)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if paths.iter().any(|p| inside(p)) {
        return None;
    }
    let parent = |p: &str| {
        Path::new(p)
            .parent()
            .map(|q| q.to_string_lossy().into_owned())
    };
    if !ctrl && paths.iter().all(|p| parent(p).as_deref() == Some(dest)) {
        return None;
    }
    Some(if ctrl || (!shift && !(winpoint && same_drive)) {
        Incoming::Copy
    } else {
        Incoming::Move
    })
}

/// The Ctrl and Shift behind a drop from another window: `keys` as the desktop saw them, `chosen` whether the
/// compositor selected copy or move as the drop's action, `reported` the keys a WinPoint source held at the drop.
/// During that drag the keyboard focus stays with the other window, so on Wayland the desktop sees neither key.
/// GNOME's compositor does, and selects copy with Ctrl, move with Shift and otherwise the action the desktop
/// preferred, so its choice is the keys. Hyprland selects move whenever the source allows it, whatever the keys or
/// the desktop's preference (0.56 `DataDevice.cpp`, `sendData`), so `follows_keys` is false there: its move is no
/// Shift. There Explorer, which keeps the keyboard, reports the keys itself (its drag_keys.rs); without that report
/// (another app) the default rule decides.
pub fn drop_keys(
    keys: (bool, bool),
    chosen: (bool, bool),
    reported: Option<(bool, bool)>,
    follows_keys: bool,
) -> (bool, bool) {
    let extra = if follows_keys {
        chosen
    } else {
        reported.unwrap_or_default()
    };
    (keys.0 || extra.0, keys.1 || extra.1)
}

/// Explorer's drag-keys answer, `{"ctrl":bool,"shift":bool}` (its drag_keys.rs `payload`).
pub fn reported_keys(bytes: &[u8]) -> Option<(bool, bool)> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    Some((v.get("ctrl")?.as_bool()?, v.get("shift")?.as_bool()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn explorer_files_move_to_the_desktop_on_the_same_drive_and_copy_with_ctrl_or_across_drives() {
        let files = owned(&["/home/u/Documenten/a.txt", "/home/u/Documenten/map"]);
        let desk = "/home/u/Bureaublad";
        assert_eq!(
            incoming(&files, desk, false, false, true, true),
            Some(Incoming::Move)
        );
        assert_eq!(
            incoming(&files, desk, true, false, true, true),
            Some(Incoming::Copy)
        );
        assert_eq!(
            incoming(&files, desk, false, false, true, false),
            Some(Incoming::Copy)
        );
        assert_eq!(
            incoming(&files, desk, false, true, true, false),
            Some(Incoming::Move)
        );
    }

    #[test]
    fn hyprland_always_choosing_move_is_no_shift() {
        // GNOME selects the drop's action by Ctrl and Shift.
        assert_eq!(
            drop_keys((false, false), (true, false), None, true),
            (true, false)
        );
        assert_eq!(
            drop_keys((false, false), (false, true), None, true),
            (false, true)
        );
        // Hyprland selects move for every plain drag: one from another drive or app still copies.
        let (ctrl, shift) = drop_keys((false, false), (false, true), None, false);
        assert_eq!((ctrl, shift), (false, false));
        let usb = owned(&["/media/u/USB/foto.jpg"]);
        assert_eq!(
            incoming(&usb, "/home/u/Bureaublad", ctrl, shift, true, false),
            Some(Incoming::Copy)
        );
        let other_app = owned(&["/home/u/Downloads/b.pdf"]);
        assert_eq!(
            incoming(&other_app, "/home/u/Bureaublad", ctrl, shift, false, true),
            Some(Incoming::Copy)
        );
        // Keys the desktop does see still count there.
        assert_eq!(
            drop_keys((true, false), (false, true), None, false),
            (true, false)
        );
    }

    #[test]
    fn explorer_reports_ctrl_and_shift_where_hyprland_hides_them() {
        // Explorer's answer at the drop.
        assert_eq!(
            reported_keys(br#"{"ctrl":true,"shift":false}"#),
            Some((true, false))
        );
        assert_eq!(reported_keys(b"not json"), None);
        assert_eq!(reported_keys(br#"{"ctrl":true}"#), None);
        let same_drive = owned(&["/home/u/Documenten/a.txt"]);
        let desk = "/home/u/Bureaublad";
        // Hyprland: Ctrl held in Explorer copies on the same drive, Shift moves from another drive.
        let (ctrl, shift) = drop_keys((false, false), (false, true), Some((true, false)), false);
        assert_eq!(
            incoming(&same_drive, desk, ctrl, shift, true, true),
            Some(Incoming::Copy)
        );
        let usb = owned(&["/media/u/USB/foto.jpg"]);
        let (ctrl, shift) = drop_keys((false, false), (false, true), Some((false, true)), false);
        assert_eq!(
            incoming(&usb, desk, ctrl, shift, true, false),
            Some(Incoming::Move)
        );
        // GNOME keeps the compositor's choice; a report there changes nothing.
        assert_eq!(
            drop_keys((false, false), (false, false), Some((true, true)), true),
            (false, false)
        );
    }

    #[test]
    fn other_apps_copy_unless_shift() {
        let files = owned(&["/home/u/Downloads/b.pdf"]);
        assert_eq!(
            incoming(&files, "/home/u/Bureaublad", false, false, false, true),
            Some(Incoming::Copy)
        );
        assert_eq!(
            incoming(&files, "/home/u/Bureaublad", false, true, false, true),
            Some(Incoming::Move)
        );
    }

    #[test]
    fn no_drop_into_a_dragged_folder_or_the_folder_the_files_are_in() {
        let folder = owned(&["/home/u/Bureaublad/map"]);
        assert_eq!(
            incoming(&folder, "/home/u/Bureaublad/map", false, false, true, true),
            None
        );
        assert_eq!(
            incoming(
                &folder,
                "/home/u/Bureaublad/map/sub/",
                false,
                false,
                true,
                true
            ),
            None
        );
        assert_eq!(
            incoming(&folder, "/home/u/Bureaublad/mapje", true, false, true, true),
            Some(Incoming::Copy)
        );
        let here = owned(&["/home/u/Bureaublad/a.txt", "/home/u/Bureaublad/b.txt"]);
        assert_eq!(
            incoming(&here, "/home/u/Bureaublad/", false, false, true, true),
            None
        );
        assert_eq!(
            incoming(&here, "/home/u/Bureaublad", true, false, true, true),
            Some(Incoming::Copy)
        );
        let mixed = owned(&["/home/u/Bureaublad/a.txt", "/home/u/Documenten/c.txt"]);
        assert_eq!(
            incoming(&mixed, "/home/u/Bureaublad", false, false, true, true),
            Some(Incoming::Move)
        );
        assert_eq!(
            incoming(&[], "/home/u/Bureaublad", false, false, true, true),
            None
        );
    }

    #[test]
    fn selected_files_keep_order_and_specials_and_duplicate_paths_are_not_exported() {
        let items = [
            Candidate {
                key: "trash",
                path: "",
                special: true,
                selected: true,
            },
            Candidate {
                key: "home",
                path: "/home/user",
                special: true,
                selected: true,
            },
            Candidate {
                key: "first",
                path: "/tmp/a #100% één.txt",
                special: false,
                selected: true,
            },
            Candidate {
                key: "second",
                path: "/tmp/b.txt",
                special: false,
                selected: true,
            },
            Candidate {
                key: "duplicate",
                path: "/tmp/b.txt",
                special: false,
                selected: true,
            },
            Candidate {
                key: "other",
                path: "/tmp/not-selected",
                special: false,
                selected: false,
            },
        ];
        assert_eq!(
            paths("first", &items),
            Some(vec!["/tmp/a #100% één.txt", "/tmp/b.txt"])
        );
        assert_eq!(paths("home", &items), None);
        assert_eq!(paths("trash", &items), None);
        assert_eq!(paths("other", &items), Some(vec!["/tmp/not-selected"]));
    }

    #[test]
    fn relative_missing_and_special_leads_never_start_a_file_drag() {
        let items = [Candidate {
            key: "relative",
            path: "fake/file",
            special: false,
            selected: true,
        }];
        assert_eq!(paths("relative", &items), None);
        assert_eq!(paths("missing", &items), None);
        assert_eq!(paths("missing", &[]), None);
    }
}
