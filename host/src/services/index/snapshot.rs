//! index.search for a host that is not Alles (the panel: the files in Start's Alle and Bestanden tabs). Only Alles
//! runs the index worker, the one writer of `<cache>/index`: a second worker's persist would hard-link the base the
//! other one installed under its own overlay, whose row numbers belong to the base it mapped. So this host searches
//! the index Alles last saved, read-only: the mapped columns (cache.rs `Data::load`), with the same query language
//! and the same answer as the worker (engine.rs `search_data`). It is as new as Alles's last save (when Alles closes,
//! and every 15 minutes while it runs).
//!
//! Alles saves by installing a new directory (cache.rs `install`), so another inode or another meta.json means a
//! newer index: the next search maps that one. The old mapping stays valid while a search still uses it (Linux keeps
//! a removed file that is mapped). A snapshot that no search used for [`IDLE`] is dropped, so the panel keeps no
//! mapping between searches. As in the worker, a newer query on the same channel cancels the one under way.
use super::{cache::Data, engine, query::Error};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// How long an unused snapshot stays mapped.
pub(super) const IDLE: Duration = Duration::from_secs(180);

/// What tells one saved index from another: the directory's device and inode, meta.json's change time.
type Key = (u64, u64, i64, i64);

struct Mapped {
    key: Key,
    data: Arc<Data>,
    generation: u64,
    used: Instant,
}

#[derive(Default)]
pub(super) struct Snapshot {
    slot: Mutex<Option<Mapped>>,
    loads: AtomicU64,
    /// channel → the query key of its latest search (engine.rs `qkey`)
    latest: Mutex<HashMap<String, String>>,
}

fn key(cache: &Path) -> Option<Key> {
    let dir = fs::metadata(cache.join("index")).ok()?;
    let meta = fs::metadata(cache.join("index").join("meta.json")).ok()?;
    Some((dir.dev(), dir.ino(), meta.ctime(), meta.ctime_nsec()))
}

impl Snapshot {
    /// The saved index and its generation (one more for every newer index mapped); None while there is none (Alles
    /// never ran) or it cannot be read.
    fn current(&self, cache: &Path) -> Option<(Arc<Data>, u64)> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        // a save between the stat and the mapping: map the newer one (twice at most)
        for _ in 0..3 {
            let Some(k) = key(cache) else {
                *slot = None;
                return None;
            };
            if let Some(m) = slot.as_mut().filter(|m| m.key == k) {
                m.used = Instant::now();
                return Some((m.data.clone(), m.generation));
            }
            let loaded = Data::load(cache);
            if key(cache) != Some(k) {
                continue;
            }
            let Ok(data) = loaded else {
                *slot = None;
                return None;
            };
            let generation = self.loads.fetch_add(1, Ordering::Relaxed) + 1;
            let data = Arc::new(data);
            *slot = Some(Mapped {
                key: k,
                data: data.clone(),
                generation,
                used: Instant::now(),
            });
            return Some((data, generation));
        }
        None
    }

    /// index.search over the saved index; Ok(None) when there is none.
    #[allow(clippy::result_large_err)] // the host's ApiError, as every index.* answer
    pub(super) fn search(&self, cache: &Path, args: &Value) -> Result<Option<Value>, Error> {
        let channel = args["channel"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_owned();
        let query = engine::qkey(args);
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(channel.clone(), query.clone());
        let Some((data, generation)) = self.current(cache) else {
            return Ok(None);
        };
        let cancel = || {
            self.latest
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&channel)
                .is_some_and(|latest| *latest != query)
        };
        let result = engine::search_data(Some(&data), args, &cancel, "ready", generation);
        drop(data);
        // the match list of a big index is large and short-lived: give it back, as the worker does
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0);
        }
        result.map(Some)
    }

    /// Unmaps the snapshot when no search used it for `idle`.
    pub(super) fn drop_idle(&self, idle: Duration) {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|m| m.used.elapsed() >= idle) {
            *slot = None;
        }
    }

    #[cfg(test)]
    fn mapped(&self) -> bool {
        self.slot.lock().unwrap().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::cache;
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;

    fn tree(root: &Path, files: &[&str]) {
        for f in files {
            let p = root.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"x").unwrap();
        }
    }

    fn build(cache_dir: &Path, root: &Path) {
        let roots = [root.to_string_lossy().into_owned()];
        cache::build(cache_dir, &roots, &[], &AtomicBool::new(false), &|_, _| {}).unwrap();
    }

    fn names(v: &Value) -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn start_searches_the_index_alles_saved_and_follows_a_newer_one() {
        let base =
            std::env::temp_dir().join(format!("win11-index-snapshot-{}", crate::events::nonce()));
        let (cache_dir, root) = (base.join("cache"), base.join("files"));
        fs::create_dir_all(&cache_dir).unwrap();
        tree(
            &root,
            &[
                "Documenten/verslag.odt",
                "Foto's/vakantie.jpg",
                "Foto's/verslag-foto.png",
            ],
        );
        let snap = Snapshot::default();
        let args = json!({"query":"verslag","limit":10,"channel":"start"});
        // Alles never ran: no index, nothing mapped
        assert_eq!(snap.search(&cache_dir, &args).unwrap(), None);
        assert!(!snap.mapped());

        build(&cache_dir, &root);
        let first = snap.search(&cache_dir, &args).unwrap().expect("an answer");
        assert_eq!(first["total"], 2);
        assert_eq!(names(&first), ["verslag-foto.png", "verslag.odt"]);
        assert_eq!(first["state"], "ready");
        assert!(
            first["highlight"]["terms"]
                .as_array()
                .unwrap()
                .contains(&json!("verslag"))
        );
        // the same language as Alles: a modifier and a filter
        let ext = snap
            .search(&cache_dir, &json!({"query":"ext:jpg","channel":"start"}))
            .unwrap()
            .unwrap();
        assert_eq!(names(&ext), ["vakantie.jpg"]);
        let folders = snap
            .search(
                &cache_dir,
                &json!({"query":"o","filter":"folder","channel":"start"}),
            )
            .unwrap()
            .unwrap();
        assert_eq!(names(&folders), ["Documenten", "Foto's"]);
        // a bad query is Alles's own error
        let bad = snap
            .search(&cache_dir, &json!({"query":"size:abc"}))
            .unwrap_err();
        assert_eq!(bad.code, "bad_query");

        // Alles saves a newer index: the next search maps it, with a new generation
        tree(&root, &["Documenten/verslag-2.odt"]);
        build(&cache_dir, &root);
        let second = snap.search(&cache_dir, &args).unwrap().unwrap();
        assert_eq!(second["total"], 3);
        assert_ne!(second["generation"], first["generation"]);

        // unused: unmapped, and mapped again by the next search
        snap.drop_idle(Duration::from_secs(3600));
        assert!(snap.mapped());
        snap.drop_idle(Duration::ZERO);
        assert!(!snap.mapped());
        assert_eq!(snap.search(&cache_dir, &args).unwrap().unwrap()["total"], 3);

        // the index is gone (cache emptied): no answer, nothing mapped
        fs::remove_dir_all(cache_dir.join("index")).unwrap();
        assert_eq!(snap.search(&cache_dir, &args).unwrap(), None);
        assert!(!snap.mapped());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn start_finds_an_extension_newest_first_and_a_dot_name_only_when_asked() {
        let base =
            std::env::temp_dir().join(format!("win11-index-dotnames-{}", crate::events::nonce()));
        let (cache_dir, root) = (base.join("cache"), base.join("files"));
        fs::create_dir_all(&cache_dir).unwrap();
        tree(
            &root,
            &[
                "Video/oud.mp4",
                "Video/nieuw.mp4",
                "Video/notes.mp4.txt",
                ".bashrc",
                ".config/app.conf",
                ".cache/thumb.mp4",
                "app.config",
            ],
        );
        let at = |path: &str, secs: u64| {
            let f = fs::File::options()
                .write(true)
                .open(root.join(path))
                .unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
        };
        at("Video/oud.mp4", 1_600_000_000);
        at("Video/nieuw.mp4", 1_700_000_000);
        build(&cache_dir, &root);
        let snap = Snapshot::default();
        // as Start asks (start/alles.rs): ".mp4" ends a name or starts a dot name, newest first
        let start = |query: &str, dot: bool| {
            let args = json!({"query":query,"sort":"modified","desc":true,"dotNames":dot,"channel":"start"});
            names(&snap.search(&cache_dir, &args).unwrap().unwrap())
        };
        assert_eq!(
            start("*.mp4 | .mp4*", true),
            ["nieuw.mp4", "oud.mp4"],
            "not notes.mp4.txt, nor what .cache holds"
        );
        assert_eq!(start("*.bashrc | .bashrc*", true), [".bashrc"]);
        let mut config = start("*.config | .config*", true);
        config.sort();
        assert_eq!(config, [".config", "app.config"]);
        // without a dot: no hidden items, as in Windows
        assert_eq!(start("bashrc", false), Vec::<String>::new());
        assert_eq!(start("conf", false), ["app.config"]);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn only_another_query_cancels_a_search_on_its_channel_not_another_page() {
        // the cancel test compares query keys (engine.rs qkey): paging keeps the key, typing on changes it
        let typed = json!({"query":"ab","channel":"start"});
        assert_eq!(
            engine::qkey(&json!({"query":"ab","channel":"start","offset":200,"limit":50})),
            engine::qkey(&typed)
        );
        assert_ne!(
            engine::qkey(&json!({"query":"a","channel":"start"})),
            engine::qkey(&typed)
        );
        assert_ne!(
            engine::qkey(&json!({"query":"ab","filter":"folder"})),
            engine::qkey(&typed)
        );
    }
}
