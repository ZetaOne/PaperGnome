//! Watch library folders (desktop only) and trigger an incremental rescan once changes settle.

use std::sync::Arc;

use crate::indexer::Indexer;

#[cfg(desktop)]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

    use crate::indexer::is_supported;

    const SETTLE: Duration = Duration::from_secs(3);

    #[derive(Default)]
    pub struct Watchers {
        map: HashMap<i64, RecommendedWatcher>,
    }

    impl Watchers {
        fn in_ignored_tree(p: &Path) -> bool {
            p.ancestors().skip(1).take(8).any(|a| a.join(crate::indexer::IGNORE_MARKER).exists())
        }

        pub fn watch(&mut self, folder_id: i64, path: &str, indexer: Arc<Indexer>) {
            self.unwatch(folder_id);
            let (tx, rx) = channel::<()>();
            let handler = move |res: notify::Result<notify::Event>| {
                let Ok(ev) = res else { return };
                // Reads (including our own hashing) emit Access events: ignore them.
                if matches!(ev.kind, EventKind::Access(_)) {
                    return;
                }
                // Changes inside PaperGnome's own Focus folders never need a rescan.
                if ev.paths.iter().any(|p| (is_supported(p) || p.extension().is_none()) && !Self::in_ignored_tree(p)) {
                    let _ = tx.send(());
                }
            };
            let mut w = match notify::recommended_watcher(handler) {
                Ok(w) => w,
                Err(err) => {
                    eprintln!("[watcher] {path}: {err}");
                    return;
                }
            };
            if let Err(err) = w.watch(Path::new(path), RecursiveMode::Recursive) {
                eprintln!("[watcher] {path}: {err}");
                return;
            }
            // Debounce: wait until no event for SETTLE, then rescan. Exits when the watcher is dropped.
            std::thread::spawn(move || {
                while rx.recv().is_ok() {
                    while rx.recv_timeout(SETTLE).is_ok() {}
                    indexer.request_scan(folder_id);
                }
            });
            self.map.insert(folder_id, w);
        }

        pub fn unwatch(&mut self, folder_id: i64) {
            self.map.remove(&folder_id);
        }
    }
}

#[cfg(mobile)]
mod imp {
    use super::*;

    /// Phones only have the app's own library folder, which changes only through imports.
    #[derive(Default)]
    pub struct Watchers;

    impl Watchers {
        pub fn watch(&mut self, _folder_id: i64, _path: &str, _indexer: Arc<Indexer>) {}
        pub fn unwatch(&mut self, _folder_id: i64) {}
    }
}

pub use imp::Watchers;
