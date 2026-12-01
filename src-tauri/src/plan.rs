//! Library plans: a JSON description of how a library should be organised.
//! Claude (or a person, or a script) writes a plan; `papergnome organize plan.json` applies it.
//!
//! ```json
//! {
//!   "folders": ["/home/me/Papers", "/data/Books"],
//!   "hide": ["/home/me/Papers/bank-statement.pdf"],
//!   "collections": [
//!     { "path": "Neuroscience/Olfaction", "files": ["/home/me/Papers/hopfield1991.pdf"] }
//!   ],
//!   "items": [
//!     { "file": "/data/Books/sporns.pdf", "kind": "book", "title": "Networks of the Brain",
//!       "authors": ["Olaf Sporns"], "year": 2010 }
//!   ]
//! }
//! ```
//! Every section is optional. Applying the same plan twice changes nothing the second time.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::indexer::{sha256_file, Indexer};
use crate::library::{self, PaperPatch};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    #[serde(default)]
    pub folders: Vec<String>,
    /// Files (paths) to keep out of the library. Also accepts bare SHA-256 hashes.
    #[serde(default, alias = "ignore")]
    pub hide: Vec<String>,
    #[serde(default)]
    pub collections: Vec<CollectionPlan>,
    #[serde(default)]
    pub items: Vec<ItemPlan>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionPlan {
    /// "Parent/Child/Grandchild"
    pub path: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemPlan {
    pub file: String,
    pub kind: Option<String>,
    pub title: Option<String>,
    pub authors: Option<Vec<String>>,
    pub year: Option<i64>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub dry_run: bool,
    pub folders_added: Vec<String>,
    pub folders_already_linked: Vec<String>,
    pub folders_failed: Vec<String>,
    pub hidden: usize,
    pub indexed_items: i64,
    pub collections: usize,
    pub filed: usize,
    pub items_updated: usize,
    /// Paths in the plan that are not in the library (outside linked folders, hidden, or missing).
    pub not_in_library: Vec<String>,
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Apply a plan. With `dry_run`, only folders are checked and nothing is written.
pub fn apply(db: &Db, indexer: &Arc<Indexer>, plan: &Plan, dry_run: bool, log: &dyn Fn(&str)) -> Result<Report, String> {
    let mut rep = Report { dry_run, ..Default::default() };

    // 1. Link folders.
    let mut to_scan: Vec<i64> = vec![];
    for f in &plan.folders {
        if !Path::new(f).is_dir() {
            rep.folders_failed.push(format!("{f}: not a folder"));
            continue;
        }
        if dry_run {
            rep.folders_added.push(f.clone());
            continue;
        }
        let res = library::add_folder(&db.lock().unwrap(), f, true, false);
        match res {
            Ok(id) => {
                rep.folders_added.push(f.clone());
                to_scan.push(id);
            }
            Err(e) if e.contains("already") || e.contains("Already covered") => rep.folders_already_linked.push(f.clone()),
            Err(e) => rep.folders_failed.push(format!("{f}: {e}")),
        }
    }
    if dry_run {
        rep.not_in_library = plan
            .collections
            .iter()
            .flat_map(|c| c.files.iter())
            .chain(plan.items.iter().map(|i| &i.file))
            .filter(|p| !Path::new(p).exists())
            .cloned()
            .collect();
        return Ok(rep);
    }

    // 2. Hide personal files (by content, so it survives renames). Done before scanning
    //    so hidden files are never extracted or shown.
    log(&format!("Hiding {} files…", plan.hide.len()));
    for h in &plan.hide {
        let sha = if is_sha256(h) {
            h.to_lowercase()
        } else {
            match sha256_file(Path::new(h)) {
                Ok(s) => s,
                Err(_) => continue, // already gone
            }
        };
        let note = (!is_sha256(h)).then_some(h.as_str());
        library::hide_hash(&db.lock().unwrap(), &sha, note)?;
        rep.hidden += 1;
    }

    // 3. Index new folders (synchronously, so the rest of the plan can find the files).
    for id in to_scan {
        let path = library::folder_path(&db.lock().unwrap(), id)?.map(|p| p.0).unwrap_or_default();
        log(&format!("Indexing {path}…"));
        indexer.scan(id)?;
    }
    rep.indexed_items = library::stats(&db.lock().unwrap())?.items;

    // 4. Metadata corrections.
    for it in &plan.items {
        let c = db.lock().unwrap();
        let Some(pid) = library::paper_for_path(&c, &it.file)? else {
            rep.not_in_library.push(it.file.clone());
            continue;
        };
        let patch = PaperPatch {
            kind: it.kind.clone(),
            title: it.title.clone(),
            authors: it.authors.clone(),
            year: it.year,
            ..Default::default()
        };
        library::patch_paper(&c, pid, &patch)?;
        rep.items_updated += 1;
    }

    // 5. Collections.
    for col in &plan.collections {
        let c = db.lock().unwrap();
        let cid = library::ensure_collection_path(&c, &col.path)?;
        rep.collections += 1;
        let mut ids = vec![];
        for f in &col.files {
            match library::paper_for_path(&c, f)? {
                Some(pid) => ids.push(pid),
                None => rep.not_in_library.push(f.clone()),
            }
        }
        rep.filed += library::add_to_collection(&c, cid, &ids)?;
    }
    rep.not_in_library.sort();
    rep.not_in_library.dedup();
    Ok(rep)
}

// ---- export ------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Export {
    pub folders: Vec<String>,
    pub collections: Vec<String>,
    pub hidden_files: i64,
    pub items: Vec<ExportItem>,
}

#[derive(Debug, Serialize)]
pub struct ExportItem {
    pub id: i64,
    pub kind: String,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<i64>,
    pub doi: Option<String>,
    pub isbn: Option<String>,
    pub pages: Option<i64>,
    pub files: Vec<String>,
    pub collections: Vec<String>,
}

/// Everything Claude needs to reason about the library, as one JSON document.
pub fn export(db: &Db) -> Result<Export, String> {
    let c = db.lock().unwrap();
    let paths = library::collection_paths(&c)?;
    let folders = library::list_folders(&c)?.into_iter().map(|f| f.path).collect();
    let mut collections: Vec<String> = paths.values().cloned().collect();
    collections.sort();
    let mut all = vec![];
    loop {
        let q = library::PaperQuery { limit: Some(1000), offset: Some(all.len() as i64), sort: "title".into(), ..Default::default() };
        let page = library::list_papers(&c, &q)?;
        let done = page.items.len() < 1000;
        all.extend(page.items);
        if done {
            break;
        }
    }
    let mut items = vec![];
    for p in all {
        let full = library::get_paper(&c, p.id)?;
        items.push(ExportItem {
            id: p.id,
            kind: p.kind,
            title: p.title,
            authors: p.authors,
            year: p.year,
            doi: p.doi,
            isbn: p.isbn,
            pages: p.pages,
            files: full.files.unwrap_or_default().into_iter().filter(|f| !f.missing).map(|f| f.path).collect(),
            collections: full.collections.unwrap_or_default().iter().filter_map(|id| paths.get(id).cloned()).collect(),
        });
    }
    Ok(Export { folders, collections, hidden_files: library::stats(&c)?.hidden, items })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::pdf_bytes;
    use std::fs;

    #[test]
    fn apply_plan_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("Documents");
        fs::create_dir_all(docs.join("reading")).unwrap();
        let hop = docs.join("reading/hopfield.pdf");
        let book = docs.join("reading/sporns.pdf");
        let bank = docs.join("bank-statement.pdf");
        fs::write(&hop, pdf_bytes("Neural networks and physical systems", "J. J. Hopfield", "1")).unwrap();
        fs::write(&book, pdf_bytes("Networks of the brain draft", "", "2")).unwrap();
        fs::write(&bank, pdf_bytes("Account statement January", "Bank", "3")).unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().to_string();

        let plan: Plan = serde_json::from_value(serde_json::json!({
            "folders": [s(&docs)],
            "hide": [s(&bank)],
            "collections": [
                { "path": "Neuroscience/Networks", "files": [s(&hop), s(&book)] },
                { "path": "Neuroscience/Networks", "files": [s(&hop)] },
                { "path": "Physics", "files": ["/nope/missing.pdf"] }
            ],
            "items": [{ "file": s(&book), "kind": "book", "title": "Networks of the Brain",
                        "authors": ["Olaf Sporns"], "year": 2010 }]
        }))
        .unwrap();

        let db = crate::db::open_in_memory().unwrap();
        let ix = Indexer::start(db.clone());
        let dry = apply(&db, &ix, &plan, true, &|_| {}).unwrap();
        assert_eq!(dry.not_in_library, vec!["/nope/missing.pdf"]);
        assert_eq!(library::stats(&db.lock().unwrap()).unwrap().folders, 0, "dry run writes nothing");

        let rep = apply(&db, &ix, &plan, false, &|_| {}).unwrap();
        assert_eq!((rep.hidden, rep.indexed_items, rep.filed, rep.items_updated), (1, 2, 2, 1));
        assert_eq!(rep.not_in_library, vec!["/nope/missing.pdf"]);

        // Hidden file is not an item, but is remembered.
        let st = library::stats(&db.lock().unwrap()).unwrap();
        assert_eq!((st.items, st.hidden, st.unfiled), (2, 1, 0));

        // Re-applying is a no-op; collection filter includes sub-collections.
        let again = apply(&db, &ix, &plan, false, &|_| {}).unwrap();
        assert_eq!(again.filed, 0);
        let c = db.lock().unwrap();
        let neuro = library::ensure_collection_path(&c, "Neuroscience").unwrap();
        let q = library::PaperQuery { collection_id: Some(neuro), ..Default::default() };
        assert_eq!(library::list_papers(&c, &q).unwrap().total, 2);
        drop(c);

        // A renamed hidden file stays hidden.
        fs::rename(&bank, docs.join("renamed.pdf")).unwrap();
        let fid = library::list_folders(&db.lock().unwrap()).unwrap()[0].id;
        ix.scan(fid).unwrap();
        assert_eq!(library::stats(&db.lock().unwrap()).unwrap().items, 2);

        let ex = export(&db).unwrap();
        let b = ex.items.iter().find(|i| i.title.as_deref() == Some("Networks of the Brain")).unwrap();
        assert_eq!((b.kind.as_str(), b.year, b.collections.clone()), ("book", Some(2010), vec!["Neuroscience/Networks".to_string()]));
        assert_eq!(ex.hidden_files, 1);

        // Unhide brings it back on the next scan.
        let sha = library::list_hidden(&db.lock().unwrap()).unwrap()[0].sha256.clone();
        library::unhide_hash(&db.lock().unwrap(), &sha).unwrap();
        ix.scan(fid).unwrap();
        assert_eq!(library::stats(&db.lock().unwrap()).unwrap().items, 3);
    }
}
