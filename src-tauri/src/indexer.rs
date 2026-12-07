//! Index PDFs where they live. Files are tracked by content hash, so moves and
//! renames keep their paper, copies attach to the same paper, and files that
//! disappear are flagged missing (the drive may just be unplugged).

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::db::Db;
use crate::extract::extract;

#[derive(Debug, Default, Clone, Serialize)]
pub struct ScanStatus {
    pub running: bool,
    pub folder_id: Option<i64>,
    pub folder: Option<String>,
    pub seen: u64,
    pub added: u64,
    pub updated: u64,
    pub moved: u64,
    pub duplicates: u64,
    pub missing: u64,
    pub hidden: u64,
    pub errors: Vec<String>,
    pub queued: usize,
}

pub struct Indexer {
    db: Db,
    status: Mutex<ScanStatus>,
    pending: Mutex<HashSet<i64>>,
    tx: Mutex<Option<Sender<i64>>>,
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// PDFs, e-books and DjVu files are indexed; everything else is ignored.
pub fn is_supported(path: &Path) -> bool {
    crate::extract::format_of(path).is_some()
}

/// Hidden folders, and software/package folders full of manuals that are nobody's library.
fn skip_dir(name: &std::ffi::OsStr) -> bool {
    const SKIP: &[&str] = &[
        "node_modules", "site-packages", "dist-packages", "__pycache__", "__MACOSX", "x86_64-pc-linux-gnu-library",
        "texmf-dist", "miniconda3", "anaconda3", "renv",
    ];
    let n = name.to_string_lossy();
    n.starts_with('.') || SKIP.contains(&n.as_ref())
}

/// PaperGnome's own working folders (Focus) carry this marker so their PDF copies are not indexed.
pub const IGNORE_MARKER: &str = ".papergnome-ignore";

fn has_ignore_marker(e: &walkdir::DirEntry) -> bool {
    e.file_type().is_dir() && e.path().join(IGNORE_MARKER).exists()
}

fn mtime(meta: &std::fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl Indexer {
    /// Create the indexer and its background worker thread.
    pub fn start(db: Db) -> Arc<Self> {
        let (tx, rx) = channel::<i64>();
        let ix = Arc::new(Indexer {
            db,
            status: Mutex::new(ScanStatus::default()),
            pending: Mutex::new(HashSet::new()),
            tx: Mutex::new(Some(tx)),
        });
        let worker = Arc::clone(&ix);
        std::thread::Builder::new()
            .name("indexer".into())
            .spawn(move || {
                for folder_id in rx {
                    {
                        let mut p = worker.pending.lock().unwrap();
                        p.remove(&folder_id);
                        worker.status.lock().unwrap().queued = p.len();
                    }
                    if let Err(e) = worker.scan(folder_id) {
                        worker.status.lock().unwrap().errors.push(e);
                    }
                    worker.status.lock().unwrap().running = false;
                }
            })
            .expect("spawn indexer");
        ix
    }

    pub fn request_scan(&self, folder_id: i64) {
        {
            let mut p = self.pending.lock().unwrap();
            if !p.insert(folder_id) {
                return;
            }
            self.status.lock().unwrap().queued = p.len();
        }
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(folder_id);
        }
    }

    pub fn snapshot(&self) -> ScanStatus {
        self.status.lock().unwrap().clone()
    }

    fn bump(&self, f: impl FnOnce(&mut ScanStatus)) {
        f(&mut self.status.lock().unwrap());
    }

    /// Scan one folder synchronously (the worker calls this; tests call it directly).
    pub fn scan(&self, folder_id: i64) -> Result<(), String> {
        let root: Option<String> = {
            let c = self.db.lock().unwrap();
            c.query_row("SELECT path FROM folders WHERE id = ?", [folder_id], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?
        };
        let Some(root) = root else { return Ok(()) };
        {
            let queued = self.pending.lock().unwrap().len();
            *self.status.lock().unwrap() = ScanStatus {
                running: true,
                folder_id: Some(folder_id),
                folder: Some(root.clone()),
                queued,
                ..Default::default()
            };
        }

        let mut seen: HashSet<String> = HashSet::new();
        if Path::new(&root).is_dir() {
            let walker = WalkDir::new(&root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| e.depth() == 0 || !(skip_dir(e.file_name()) || has_ignore_marker(e)));
            for entry in walker.filter_map(Result::ok) {
                let path = entry.path();
                if !entry.file_type().is_file() || !is_supported(path) {
                    continue;
                }
                let p = path.to_string_lossy().to_string();
                seen.insert(p.clone());
                self.bump(|s| s.seen += 1);
                if let Err(e) = self.index_file(folder_id, path) {
                    self.bump(|s| {
                        if s.errors.len() < 50 {
                            s.errors.push(format!("{p}: {e}"));
                        }
                    });
                }
            }
        } else {
            self.bump(|s| s.errors.push(format!("Folder is not reachable (unmounted drive?): {root}")));
        }

        let mut c = self.db.lock().unwrap();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let known: Vec<(i64, String)> = {
            let mut st = tx
                .prepare("SELECT id, path FROM files WHERE folder_id = ? AND missing = 0")
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        let mut gone = 0;
        for (id, path) in known {
            if !seen.contains(&path) {
                tx.execute("UPDATE files SET missing = 1 WHERE id = ?", [id]).map_err(|e| e.to_string())?;
                gone += 1;
            }
        }
        tx.execute("UPDATE folders SET last_scan = datetime('now') WHERE id = ?", [folder_id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        self.bump(|s| s.missing = gone);
        Ok(())
    }

    fn index_file(&self, folder_id: i64, path: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        let size = meta.len() as i64;
        let mt = mtime(&meta);
        let p = path.to_string_lossy().to_string();
        let format = crate::extract::format_of(path).unwrap_or_else(|| "pdf".into());

        let existing: Option<(i64, i64, f64, i64)> = {
            let c = self.db.lock().unwrap();
            c.query_row(
                "SELECT id, size, mtime, missing FROM files WHERE path = ?",
                [&p],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        };
        if let Some((id, s, m, missing)) = existing {
            if s == size && m == mt {
                if missing != 0 {
                    let c = self.db.lock().unwrap();
                    c.execute("UPDATE files SET missing = 0 WHERE id = ?", [id]).map_err(|e| e.to_string())?;
                }
                return Ok(());
            }
        }

        let digest = sha256_file(path).map_err(|e| e.to_string())?;
        let hidden: bool = {
            let c = self.db.lock().unwrap();
            c.query_row("SELECT 1 FROM ignored_hashes WHERE sha256 = ?", [&digest], |_| Ok(()))
                .optional()
                .map_err(|e| e.to_string())?
                .is_some()
        };

        if let Some((id, ..)) = existing {
            let c = self.db.lock().unwrap();
            c.execute(
                "UPDATE files SET sha256 = ?, size = ?, mtime = ?, missing = 0, ignored = ?,
                    paper_id = CASE WHEN ? THEN NULL ELSE paper_id END WHERE id = ?",
                params![digest, size, mt, hidden, hidden, id],
            )
            .map_err(|e| e.to_string())?;
            drop(c);
            self.bump(|s| s.updated += 1);
            return Ok(());
        }

        let same: Vec<(i64, String, Option<i64>)> = {
            let c = self.db.lock().unwrap();
            let mut st = c
                .prepare("SELECT id, path, paper_id FROM files WHERE sha256 = ? ORDER BY id")
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map([&digest], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        for (id, old_path, _) in &same {
            // Google Drive items aren't files on disk; a local copy is linked, not "moved".
            if !old_path.starts_with("gdrive:") && !Path::new(old_path).exists() {
                let c = self.db.lock().unwrap();
                c.execute(
                    "UPDATE files SET path = ?, folder_id = ?, size = ?, mtime = ?, missing = 0 WHERE id = ?",
                    params![p, folder_id, size, mt, id],
                )
                .map_err(|e| e.to_string())?;
                drop(c);
                self.bump(|s| s.moved += 1);
                return Ok(());
            }
        }
        if hidden {
            // Personal file the user keeps out of the library: remember it so rescans skip it fast.
            let c = self.db.lock().unwrap();
            c.execute(
                "INSERT INTO files(paper_id, folder_id, path, format, sha256, size, mtime, ignored)
                 VALUES (NULL,?,?,?,?,?,?,1)",
                params![folder_id, p, format, digest, size, mt],
            )
            .map_err(|e| e.to_string())?;
            drop(c);
            self.bump(|s| s.hidden += 1);
            return Ok(());
        }
        if let Some((_, _, paper_id)) = same.first() {
            let c = self.db.lock().unwrap();
            c.execute(
                "INSERT INTO files(paper_id, folder_id, path, format, sha256, size, mtime) VALUES (?,?,?,?,?,?,?)",
                params![paper_id, folder_id, p, format, digest, size, mt],
            )
            .map_err(|e| e.to_string())?;
            drop(c);
            self.bump(|s| s.duplicates += 1);
            return Ok(());
        }

        let ex = extract(path); // slow part: done without holding the DB lock
        let mut c = self.db.lock().unwrap();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let mut paper_id: Option<i64> = None;
        // Same DOI (or, for books, same ISBN) means the same work in another file.
        if let Some(doi) = &ex.doi {
            paper_id = tx
                .query_row("SELECT id FROM papers WHERE doi = ?", [doi], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?;
        }
        if let (None, Some(isbn)) = (paper_id, &ex.isbn) {
            paper_id = tx
                .query_row("SELECT id FROM papers WHERE isbn = ?", [isbn], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?;
        }
        let paper_id = match paper_id {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO papers(kind, title, authors, doi, arxiv_id, isbn, publisher, year, pages)
                     VALUES (?,?,?,?,?,?,?,?,?)",
                    params![
                        ex.kind.as_str(), ex.title, serde_json::to_string(&ex.authors).unwrap(),
                        ex.doi, ex.arxiv_id, ex.isbn, ex.publisher, ex.year, ex.pages
                    ],
                )
                .map_err(|e| e.to_string())?;
                tx.last_insert_rowid()
            }
        };
        tx.execute(
            "INSERT INTO files(paper_id, folder_id, path, format, sha256, size, mtime) VALUES (?,?,?,?,?,?,?)",
            params![paper_id, folder_id, p, ex.format, digest, size, mt],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        drop(c);
        self.bump(|s| s.added += 1);
        Ok(())
    }
}
