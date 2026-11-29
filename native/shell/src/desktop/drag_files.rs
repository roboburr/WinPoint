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

#[cfg(test)]
mod tests {
    use super::*;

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
