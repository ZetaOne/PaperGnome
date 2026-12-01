//! Library queries and mutations. Plain functions over a connection, so they are easy to test.

use std::path::{Path, PathBuf, MAIN_SEPARATOR};

use regex::Regex;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

pub type Res<T> = Result<T, String>;

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub watch: bool,
    pub managed: bool,
    pub last_scan: Option<String>,
    pub file_count: i64,
    pub missing_count: i64,
    pub reachable: bool,
}

#[derive(Debug, Serialize)]
pub struct FileRec {
    pub id: i64,
    pub path: String,
    pub format: String,
    pub size: i64,
    pub missing: bool,
    pub folder_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Paper {
    pub id: i64,
    pub kind: String,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<i64>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub venue: Option<String>,
    #[serde(rename = "abstract")]
    pub abstract_: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub pages: Option<i64>,
    pub rating: i64,
    pub read_status: String,
    pub added_at: String,
    pub file_count: i64,
    pub file_path: Option<String>,
    pub format: Option<String>,
    pub missing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<FileRec>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collections: Option<Vec<i64>>,
}

/// An empty paper record (for building names and notes from partial data).
pub fn blank_paper() -> Paper {
    Paper {
        id: 0, kind: "paper".into(), title: None, authors: vec![], year: None, doi: None, arxiv_id: None,
        venue: None, abstract_: None, isbn: None, publisher: None, pages: None, rating: 0,
        read_status: "unread".into(), added_at: String::new(), file_count: 0, file_path: None,
        format: None, missing: false, files: None, collections: None,
    }
}

#[derive(Debug, Serialize)]
pub struct PaperPage {
    pub total: i64,
    pub items: Vec<Paper>,
}

#[derive(Debug, Serialize)]
pub struct Stats {
    pub focus: i64,
    pub hidden: i64,
    pub unfiled: i64,
    pub papers: i64,
    pub books: i64,
    pub items: i64,
    pub files: i64,
    pub missing_files: i64,
    pub folders: i64,
}

#[derive(Debug, Default, Deserialize, Clone)]
pub struct PaperPatch {
    pub kind: Option<String>,
    pub authors: Option<Vec<String>>,
    pub year: Option<i64>,
    pub title: Option<String>,
    pub rating: Option<i64>,
    pub read_status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PaperQuery {
    #[serde(default)]
    pub q: String,
    pub folder_id: Option<i64>,
    pub kind: Option<String>,
    /// Papers in this collection or any of its sub-collections.
    pub collection_id: Option<i64>,
    /// Papers in no collection.
    #[serde(default)]
    pub unfiled: bool,
    /// Papers in Focus (active).
    #[serde(default)]
    pub focus: bool,
    #[serde(default)]
    pub sort: String,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

// ---- folders -------------------------------------------------------------

pub fn list_folders(c: &Connection) -> Res<Vec<Folder>> {
    let mut st = c
        .prepare(
            "SELECT f.id, f.path, f.watch, f.managed, f.last_scan,
                    count(fi.id), coalesce(sum(fi.missing), 0)
             FROM folders f LEFT JOIN files fi ON fi.folder_id = f.id AND fi.ignored = 0
             GROUP BY f.id ORDER BY f.managed DESC, f.path",
        )
        .map_err(e)?;
    let rows = st
        .query_map([], |r| {
            let path: String = r.get(1)?;
            Ok(Folder {
                id: r.get(0)?,
                reachable: Path::new(&path).is_dir(),
                path,
                watch: r.get::<_, i64>(2)? != 0,
                managed: r.get::<_, i64>(3)? != 0,
                last_scan: r.get(4)?,
                file_count: r.get(5)?,
                missing_count: r.get(6)?,
            })
        })
        .map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

fn within(child: &str, parent: &str) -> bool {
    let parent = parent.trim_end_matches(MAIN_SEPARATOR);
    child.starts_with(&format!("{parent}{MAIN_SEPARATOR}"))
}

/// Register a folder. Rejects duplicates and folders nested inside (or containing) another.
pub fn add_folder(c: &Connection, path: &str, watch: bool, managed: bool) -> Res<i64> {
    let p: PathBuf = std::fs::canonicalize(path).map_err(|_| format!("Not a folder: {path}"))?;
    if !p.is_dir() {
        return Err(format!("Not a folder: {path}"));
    }
    let p = p.to_string_lossy().to_string();
    let existing: Vec<String> = {
        let mut st = c.prepare("SELECT path FROM folders").map_err(e)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)?
    };
    for other in existing {
        if p == other {
            return Err("This folder is already in the library.".into());
        }
        if within(&p, &other) {
            return Err(format!("Already covered by {other}."));
        }
        if within(&other, &p) {
            return Err(format!("Contains a library folder ({other}); remove that first."));
        }
    }
    c.execute(
        "INSERT INTO folders(path, watch, managed) VALUES (?, ?, ?)",
        params![p, watch as i64, managed as i64],
    )
    .map_err(e)?;
    Ok(c.last_insert_rowid())
}

pub fn folder_path(c: &Connection, id: i64) -> Res<Option<(String, bool)>> {
    c.query_row("SELECT path, watch FROM folders WHERE id = ?", [id], |r| {
        Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))
    })
    .optional()
    .map_err(e)
}

pub fn managed_folder(c: &Connection) -> Res<Option<(i64, String)>> {
    c.query_row("SELECT id, path FROM folders WHERE managed = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(e)
}

/// Remove a folder and any papers left without files. Never touches files on disk.
pub fn remove_folder(c: &Connection, id: i64) -> Res<usize> {
    let managed: Option<i64> =
        c.query_row("SELECT managed FROM folders WHERE id = ?", [id], |r| r.get(0)).optional().map_err(e)?;
    match managed {
        None => return Err("No such folder".into()),
        Some(1) => return Err("PaperGnome's own library folder can't be removed.".into()),
        _ => {}
    }
    c.execute("DELETE FROM folders WHERE id = ?", [id]).map_err(e)?;
    remove_orphans(c)
}

// ---- papers --------------------------------------------------------------

fn fts_query(q: &str) -> String {
    let re = Regex::new(r"[\w.\-/]+").unwrap();
    re.find_iter(q).map(|m| format!("\"{}\"*", m.as_str())).collect::<Vec<_>>().join(" ")
}

const PAPER_COLS: &str = "p.id, p.title, p.authors, p.year, p.doi, p.arxiv_id, p.venue, p.abstract,
    p.rating, p.read_status, p.added_at,
    (SELECT count(*) FROM files f WHERE f.paper_id = p.id),
    (SELECT f.path FROM files f WHERE f.paper_id = p.id ORDER BY f.missing, f.id LIMIT 1),
    NOT EXISTS (SELECT 1 FROM files f WHERE f.paper_id = p.id AND f.missing = 0),
    p.kind, p.isbn, p.publisher, p.pages,
    (SELECT f.format FROM files f WHERE f.paper_id = p.id ORDER BY f.missing, f.id LIMIT 1)";

fn paper_from_row(r: &Row) -> rusqlite::Result<Paper> {
    let authors: String = r.get(2)?;
    Ok(Paper {
        id: r.get(0)?,
        title: r.get(1)?,
        authors: serde_json::from_str(&authors).unwrap_or_default(),
        year: r.get(3)?,
        doi: r.get(4)?,
        arxiv_id: r.get(5)?,
        venue: r.get(6)?,
        abstract_: r.get(7)?,
        rating: r.get(8)?,
        read_status: r.get(9)?,
        added_at: r.get(10)?,
        file_count: r.get(11)?,
        file_path: r.get(12)?,
        missing: r.get::<_, i64>(13)? != 0,
        kind: r.get(14)?,
        isbn: r.get(15)?,
        publisher: r.get(16)?,
        pages: r.get(17)?,
        format: r.get(18)?,
        files: None,
        collections: None,
    })
}

pub fn list_papers(c: &Connection, q: &PaperQuery) -> Res<PaperPage> {
    let mut wh: Vec<&str> = vec![];
    let mut args: Vec<rusqlite::types::Value> = vec![];
    let fts = fts_query(&q.q);
    if !fts.is_empty() {
        wh.push("p.id IN (SELECT rowid FROM papers_fts WHERE papers_fts MATCH ?)");
        args.push(fts.into());
    }
    if let Some(kind) = q.kind.as_deref().filter(|k| !k.is_empty()) {
        wh.push("p.kind = ?");
        args.push(kind.to_string().into());
    }
    if let Some(cid) = q.collection_id {
        wh.push(
            "p.id IN (SELECT paper_id FROM paper_collections WHERE collection_id IN (
                WITH RECURSIVE sub(id) AS (SELECT ? UNION ALL SELECT c.id FROM collections c JOIN sub ON c.parent_id = sub.id)
                SELECT id FROM sub))",
        );
        args.push(cid.into());
    }
    if q.unfiled {
        wh.push("p.id NOT IN (SELECT paper_id FROM paper_collections)");
    }
    if q.focus {
        wh.push("p.id IN (SELECT paper_id FROM focus WHERE state = 'active')");
    }
    if let Some(fid) = q.folder_id {
        wh.push("p.id IN (SELECT paper_id FROM files WHERE folder_id = ?)");
        args.push(fid.into());
    }
    let w = if wh.is_empty() { String::new() } else { format!("WHERE {}", wh.join(" AND ")) };
    let order = match q.sort.as_str() {
        "title" => "p.title COLLATE NOCASE",
        "year" => "p.year DESC NULLS LAST, p.title COLLATE NOCASE",
        "rating" => "p.rating DESC, p.title COLLATE NOCASE",
        _ => "p.added_at DESC, p.id DESC",
    };
    let total: i64 = c
        .query_row(&format!("SELECT count(*) FROM papers p {w}"), params_from_iter(args.iter()), |r| r.get(0))
        .map_err(e)?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let offset = q.offset.unwrap_or(0).max(0);
    let sql = format!("SELECT {PAPER_COLS} FROM papers p {w} ORDER BY {order} LIMIT {limit} OFFSET {offset}");
    let mut st = c.prepare(&sql).map_err(e)?;
    let items = st
        .query_map(params_from_iter(args.iter()), paper_from_row)
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    Ok(PaperPage { total, items })
}

pub fn get_paper(c: &Connection, id: i64) -> Res<Paper> {
    let mut p = c
        .query_row(&format!("SELECT {PAPER_COLS} FROM papers p WHERE p.id = ?"), [id], paper_from_row)
        .optional()
        .map_err(e)?
        .ok_or("No such paper")?;
    let mut st = c
        .prepare("SELECT id, path, size, missing, folder_id, format FROM files WHERE paper_id = ? ORDER BY missing, id")
        .map_err(e)?;
    let files = st
        .query_map([id], |r| {
            Ok(FileRec {
                id: r.get(0)?,
                path: r.get(1)?,
                size: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                missing: r.get::<_, i64>(3)? != 0,
                folder_id: r.get(4)?,
                format: r.get(5)?,
            })
        })
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    p.files = Some(files);
    let mut st = c.prepare("SELECT collection_id FROM paper_collections WHERE paper_id = ?").map_err(e)?;
    p.collections = Some(st.query_map([id], |r| r.get(0)).map_err(e)?.collect::<Result<_, _>>().map_err(e)?);
    Ok(p)
}

pub fn patch_paper(c: &Connection, id: i64, patch: &PaperPatch) -> Res<Paper> {
    if let Some(r) = patch.rating {
        if !(0..=5).contains(&r) {
            return Err("Rating must be 0–5".into());
        }
        c.execute("UPDATE papers SET rating = ?, updated_at = datetime('now') WHERE id = ?", params![r, id])
            .map_err(e)?;
    }
    if let Some(s) = &patch.read_status {
        if !["unread", "reading", "read"].contains(&s.as_str()) {
            return Err("Unknown reading status".into());
        }
        c.execute("UPDATE papers SET read_status = ?, updated_at = datetime('now') WHERE id = ?", params![s, id])
            .map_err(e)?;
    }
    if let Some(k) = &patch.kind {
        if !["paper", "book"].contains(&k.as_str()) {
            return Err("Kind must be paper or book".into());
        }
        c.execute("UPDATE papers SET kind = ?, updated_at = datetime('now') WHERE id = ?", params![k, id])
            .map_err(e)?;
    }
    if let Some(a) = &patch.authors {
        let json = serde_json::to_string(a).map_err(|x| x.to_string())?;
        c.execute("UPDATE papers SET authors = ?, updated_at = datetime('now') WHERE id = ?", params![json, id])
            .map_err(e)?;
    }
    if let Some(y) = patch.year {
        c.execute("UPDATE papers SET year = ?, updated_at = datetime('now') WHERE id = ?", params![y, id]).map_err(e)?;
    }
    if let Some(t) = patch.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        c.execute("UPDATE papers SET title = ?, updated_at = datetime('now') WHERE id = ?", params![t, id])
            .map_err(e)?;
    }
    get_paper(c, id)
}

pub fn stats(c: &Connection) -> Res<Stats> {
    c.query_row(
        "SELECT (SELECT count(*) FROM papers WHERE kind = 'paper'), (SELECT count(*) FROM papers WHERE kind = 'book'),
                (SELECT count(*) FROM papers),
                (SELECT count(*) FROM files WHERE missing = 0 AND ignored = 0),
                (SELECT count(*) FROM files WHERE missing = 1 AND ignored = 0), (SELECT count(*) FROM folders),
                (SELECT count(*) FROM ignored_hashes),
                (SELECT count(*) FROM papers WHERE id NOT IN (SELECT paper_id FROM paper_collections)),
                (SELECT count(*) FROM focus WHERE state = 'active')",
        [],
        |r| Ok(Stats {
            papers: r.get(0)?, books: r.get(1)?, items: r.get(2)?, files: r.get(3)?, missing_files: r.get(4)?,
            folders: r.get(5)?, hidden: r.get(6)?, unfiled: r.get(7)?, focus: r.get(8)?,
        }),
    )
    .map_err(e)
}

// ---- hidden (personal) files -------------------------------------------------

/// Keep every file with this content out of the library. Returns how many items disappeared.
pub fn hide_hash(c: &Connection, sha: &str, note: Option<&str>) -> Res<usize> {
    c.execute("INSERT OR IGNORE INTO ignored_hashes(sha256, note) VALUES (?, ?)", params![sha, note]).map_err(e)?;
    c.execute("UPDATE files SET ignored = 1, paper_id = NULL WHERE sha256 = ?", [sha]).map_err(e)?;
    remove_orphans(c)
}

/// Hide an item: all of its files' contents go on the hidden list.
pub fn hide_paper(c: &Connection, paper_id: i64) -> Res<usize> {
    let shas: Vec<(String, String)> = {
        let mut st = c.prepare("SELECT sha256, path FROM files WHERE paper_id = ?").map_err(e)?;
        let rows = st.query_map([paper_id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)?
    };
    if shas.is_empty() {
        return Err("No such item".into());
    }
    let mut n = 0;
    for (sha, path) in shas {
        n += hide_hash(c, &sha, Some(&path))?;
    }
    Ok(n)
}

#[derive(Debug, Serialize)]
pub struct HiddenFile {
    pub sha256: String,
    pub note: Option<String>,
    pub paths: Vec<String>,
}

pub fn list_hidden(c: &Connection) -> Res<Vec<HiddenFile>> {
    let mut st = c
        .prepare(
            "SELECT h.sha256, h.note, group_concat(f.path, char(10)) FROM ignored_hashes h
             LEFT JOIN files f ON f.sha256 = h.sha256 GROUP BY h.sha256 ORDER BY h.added_at DESC",
        )
        .map_err(e)?;
    let rows = st
        .query_map([], |r| {
            let paths: Option<String> = r.get(2)?;
            Ok(HiddenFile {
                sha256: r.get(0)?,
                note: r.get(1)?,
                paths: paths.map(|p| p.split('\n').map(String::from).collect()).unwrap_or_default(),
            })
        })
        .map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

/// Un-hide: forget the placeholder rows so the next scan indexes those files normally.
pub fn unhide_hash(c: &Connection, sha: &str) -> Res<Vec<i64>> {
    c.execute("DELETE FROM ignored_hashes WHERE sha256 = ?", [sha]).map_err(e)?;
    let folders: Vec<i64> = {
        let mut st = c.prepare("SELECT DISTINCT folder_id FROM files WHERE sha256 = ? AND folder_id IS NOT NULL").map_err(e)?;
        let rows = st.query_map([sha], |r| r.get(0)).map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)?
    };
    c.execute("DELETE FROM files WHERE sha256 = ? AND ignored = 1", [sha]).map_err(e)?;
    Ok(folders)
}

fn remove_orphans(c: &Connection) -> Res<usize> {
    c.execute(
        "DELETE FROM papers WHERE id NOT IN (SELECT paper_id FROM files WHERE paper_id IS NOT NULL)",
        [],
    )
    .map_err(e)
}

// ---- collections -----------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    /// Items directly in this collection.
    pub count: i64,
}

pub fn list_collections(c: &Connection) -> Res<Vec<Collection>> {
    let mut st = c
        .prepare(
            "SELECT c.id, c.name, c.parent_id, count(pc.paper_id) FROM collections c
             LEFT JOIN paper_collections pc ON pc.collection_id = c.id
             GROUP BY c.id ORDER BY c.position, c.name COLLATE NOCASE",
        )
        .map_err(e)?;
    let rows = st
        .query_map([], |r| Ok(Collection { id: r.get(0)?, name: r.get(1)?, parent_id: r.get(2)?, count: r.get(3)? }))
        .map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

fn find_collection(c: &Connection, name: &str, parent: Option<i64>) -> Res<Option<i64>> {
    c.query_row(
        "SELECT id FROM collections WHERE name = ?1 AND parent_id IS ?2",
        params![name, parent],
        |r| r.get(0),
    )
    .optional()
    .map_err(e)
}

pub fn create_collection(c: &Connection, name: &str, parent: Option<i64>) -> Res<i64> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') {
        return Err("Collection names can't be empty or contain '/'.".into());
    }
    if let Some(id) = find_collection(c, name, parent)? {
        return Ok(id);
    }
    c.execute("INSERT INTO collections(name, parent_id) VALUES (?, ?)", params![name, parent]).map_err(e)?;
    Ok(c.last_insert_rowid())
}

/// Create (if needed) every level of "A/B/C" and return C's id.
pub fn ensure_collection_path(c: &Connection, path: &str) -> Res<i64> {
    let mut parent = None;
    for part in path.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        parent = Some(create_collection(c, part, parent)?);
    }
    parent.ok_or_else(|| "Empty collection path".to_string())
}

/// "A/B/C" for every collection, by id.
pub fn collection_paths(c: &Connection) -> Res<std::collections::HashMap<i64, String>> {
    let all = list_collections(c)?;
    let by_id: std::collections::HashMap<i64, &Collection> = all.iter().map(|x| (x.id, x)).collect();
    let mut out = std::collections::HashMap::new();
    for col in &all {
        let mut parts = vec![col.name.clone()];
        let mut cur = col.parent_id;
        while let Some(pid) = cur {
            let Some(p) = by_id.get(&pid) else { break };
            parts.push(p.name.clone());
            cur = p.parent_id;
        }
        parts.reverse();
        out.insert(col.id, parts.join("/"));
    }
    Ok(out)
}

pub fn rename_collection(c: &Connection, id: i64, name: &str) -> Res<()> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') {
        return Err("Collection names can't be empty or contain '/'.".into());
    }
    c.execute("UPDATE collections SET name = ? WHERE id = ?", params![name, id]).map_err(e)?;
    Ok(())
}

/// Deletes the collection and its sub-collections. Items stay in the library.
pub fn delete_collection(c: &Connection, id: i64) -> Res<()> {
    c.execute("DELETE FROM collections WHERE id = ?", [id]).map_err(e)?;
    Ok(())
}

pub fn add_to_collection(c: &Connection, collection_id: i64, paper_ids: &[i64]) -> Res<usize> {
    let mut n = 0;
    for pid in paper_ids {
        n += c
            .execute("INSERT OR IGNORE INTO paper_collections(paper_id, collection_id) VALUES (?, ?)", params![pid, collection_id])
            .map_err(e)?;
    }
    Ok(n)
}

pub fn remove_from_collection(c: &Connection, collection_id: i64, paper_id: i64) -> Res<()> {
    c.execute("DELETE FROM paper_collections WHERE paper_id = ? AND collection_id = ?", params![paper_id, collection_id])
        .map_err(e)?;
    Ok(())
}

/// The item that owns a file at this path (paths are compared as stored, then canonicalised).
pub fn paper_for_path(c: &Connection, path: &str) -> Res<Option<i64>> {
    let mut candidates = vec![path.to_string()];
    if let Ok(canon) = std::fs::canonicalize(path) {
        candidates.push(canon.to_string_lossy().to_string());
    }
    for p in candidates {
        let hit: Option<Option<i64>> = c
            .query_row("SELECT paper_id FROM files WHERE path = ?", [&p], |r| r.get(0))
            .optional()
            .map_err(e)?;
        if let Some(Some(id)) = hit {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

// ---- importing into the managed library folder ---------------------------

/// Identify a document from its first bytes (phones give us bytes without a trustworthy name).
pub fn sniff_format(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"%PDF") {
        Some("pdf")
    } else if b.starts_with(b"PK") && b.get(30..58) == Some(b"mimetypeapplication/epub+zip") {
        Some("epub")
    } else if b.get(60..68) == Some(b"BOOKMOBI") {
        Some("mobi")
    } else if b.starts_with(b"AT&TFORM") {
        Some("djvu")
    } else if b.starts_with(b"<?xml") && String::from_utf8_lossy(&b[..b.len().min(1024)]).contains("FictionBook") {
        Some("fb2")
    } else {
        None
    }
}

/// A filename that is safe on every platform, keeping the original name where possible.
/// `default_ext` is added when the name has no supported extension.
pub fn safe_file_name(name: &str, default_ext: &str) -> String {
    let base = Path::new(name).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|ch| if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) { '_' } else { ch })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    let cleaned = if cleaned.is_empty() { format!("item.{default_ext}") } else { cleaned };
    if crate::extract::format_of(Path::new(&cleaned)).is_some() { cleaned } else { format!("{cleaned}.{default_ext}") }
}

/// Pick `dir/name`, or `dir/name (2).ext` etc. if taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "pdf".into());
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{db, indexer::Indexer};
    use std::fs;

    pub fn paper_stub() -> Paper {
        Paper { id: 1, ..blank_paper() }
    }

    /// A minimal, valid one-page PDF with an Info dictionary.
    pub fn pdf_bytes(title: &str, author: &str, marker: &str) -> Vec<u8> {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content = Stream::new(dictionary! {}, format!("% {marker}").into_bytes());
        let content_id = doc.add_object(content);
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        });
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1,
        }));
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        let info_id = doc.add_object(dictionary! {
            "Title" => Object::string_literal(title), "Author" => Object::string_literal(author),
        });
        doc.trailer.set("Root", catalog_id);
        doc.trailer.set("Info", info_id);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn index_search_move_duplicate_missing_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = tmp.path().join("papers");
        fs::create_dir_all(lib.join("sub")).unwrap();
        fs::write(lib.join("a.pdf"), pdf_bytes("Attention Is All You Need Revisited", "Ada Lovelace; Alan Turing", "a")).unwrap();
        fs::write(lib.join("sub/b.pdf"), pdf_bytes("Graph Neural Networks for Proteins", "Grace Hopper", "b")).unwrap();
        fs::write(lib.join(".hidden.pdf"), b"not indexed").unwrap();

        let db = db::open_in_memory().unwrap();
        let ix = Indexer::start(db.clone());
        let fid = add_folder(&db.lock().unwrap(), lib.to_str().unwrap(), false, false).unwrap();
        ix.scan(fid).unwrap();

        let all = list_papers(&db.lock().unwrap(), &PaperQuery::default()).unwrap();
        assert_eq!(all.total, 2);
        let attention = all.items.iter().find(|p| p.title.as_deref().unwrap().starts_with("Attention")).unwrap();
        assert_eq!(attention.authors, vec!["Ada Lovelace", "Alan Turing"]);

        let hits = list_papers(&db.lock().unwrap(), &PaperQuery { q: "graph prot".into(), ..Default::default() }).unwrap();
        assert_eq!(hits.items.len(), 1);
        let pid = hits.items[0].id;

        // nested and duplicate folders are rejected
        assert!(add_folder(&db.lock().unwrap(), lib.join("sub").to_str().unwrap(), false, false).is_err());
        assert!(add_folder(&db.lock().unwrap(), lib.to_str().unwrap(), false, false).is_err());

        // move + rename keeps the paper
        fs::rename(lib.join("sub/b.pdf"), lib.join("renamed.pdf")).unwrap();
        ix.scan(fid).unwrap();
        assert_eq!(ix.snapshot().moved, 1);
        let p = get_paper(&db.lock().unwrap(), pid).unwrap();
        assert!(p.files.unwrap()[0].path.ends_with("renamed.pdf"));

        // identical copy attaches to the same paper
        fs::copy(lib.join("renamed.pdf"), lib.join("copy.pdf")).unwrap();
        ix.scan(fid).unwrap();
        assert_eq!(ix.snapshot().duplicates, 1);
        assert_eq!(list_papers(&db.lock().unwrap(), &PaperQuery::default()).unwrap().total, 2);

        // deleted file is flagged, not dropped
        fs::remove_file(lib.join("a.pdf")).unwrap();
        ix.scan(fid).unwrap();
        let all = list_papers(&db.lock().unwrap(), &PaperQuery::default()).unwrap();
        assert!(all.items.iter().any(|p| p.missing));

        // e-books are indexed as books; kind filter works
        fs::write(lib.join("dl.epub"), crate::extract::tests::epub_bytes("Deep Learning", "Ian Goodfellow", "9780262035613")).unwrap();
        ix.scan(fid).unwrap();
        let books = list_papers(&db.lock().unwrap(), &PaperQuery { kind: Some("book".into()), ..Default::default() }).unwrap();
        assert_eq!(books.items.len(), 1);
        assert_eq!(books.items[0].format.as_deref(), Some("epub"));
        let s = stats(&db.lock().unwrap()).unwrap();
        assert_eq!((s.papers, s.books), (2, 1));
        let hit = list_papers(&db.lock().unwrap(), &PaperQuery { q: "9780262035613".into(), ..Default::default() }).unwrap();
        assert_eq!(hit.total, 1, "ISBN is searchable");

        // edits
        let patched = patch_paper(&db.lock().unwrap(), pid, &PaperPatch { rating: Some(4), read_status: Some("read".into()), kind: Some("book".into()), ..Default::default() }).unwrap();
        assert_eq!((patched.rating, patched.read_status.as_str(), patched.kind.as_str()), (4, "read", "book"));
        assert!(patch_paper(&db.lock().unwrap(), pid, &PaperPatch { rating: Some(9), ..Default::default() }).is_err());

        // removing the folder removes its papers but not the files
        assert_eq!(remove_folder(&db.lock().unwrap(), fid).unwrap(), 3);
        assert_eq!(stats(&db.lock().unwrap()).unwrap().items, 0);
        assert!(lib.join("renamed.pdf").exists());
    }

    #[test]
    fn file_names() {
        assert_eq!(safe_file_name("../../etc/passwd", "pdf"), "passwd.pdf");
        assert_eq!(safe_file_name("a:b?.PDF", "pdf"), "a_b_.PDF");
        assert_eq!(safe_file_name("novel.epub", "pdf"), "novel.epub");
        assert_eq!(safe_file_name("", "epub"), "item.epub");
        assert_eq!(sniff_format(b"%PDF-1.7"), Some("pdf"));
        assert_eq!(sniff_format(b"hello"), None);
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("x.pdf"), b"").unwrap();
        assert_eq!(unique_path(tmp.path(), "x.pdf"), tmp.path().join("x (2).pdf"));
    }
}
