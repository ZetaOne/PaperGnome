//! SQLite storage: one shared connection (single-user app), FTS5 for search.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

pub type Db = Arc<Mutex<Connection>>;

const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS folders (
    id        INTEGER PRIMARY KEY,
    path      TEXT UNIQUE NOT NULL,
    watch     INTEGER NOT NULL DEFAULT 1,
    managed   INTEGER NOT NULL DEFAULT 0,  -- 1 = PaperGnome's own library folder
    added_at  TEXT NOT NULL DEFAULT (datetime('now')),
    last_scan TEXT
);

CREATE TABLE IF NOT EXISTS papers (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL DEFAULT 'paper',  -- 'paper' | 'book'
    title       TEXT,
    authors     TEXT NOT NULL DEFAULT '[]',
    year        INTEGER,
    doi         TEXT UNIQUE,
    arxiv_id    TEXT,
    venue       TEXT,
    abstract    TEXT,
    isbn        TEXT,
    publisher   TEXT,
    pages       INTEGER,
    rating      INTEGER NOT NULL DEFAULT 0,
    read_status TEXT NOT NULL DEFAULT 'unread',
    added_at    TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS files (
    id        INTEGER PRIMARY KEY,
    paper_id  INTEGER REFERENCES papers(id) ON DELETE SET NULL,
    folder_id INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    path      TEXT UNIQUE NOT NULL,
    format    TEXT NOT NULL DEFAULT 'pdf',
    sha256    TEXT NOT NULL,
    size      INTEGER,
    mtime     REAL,
    missing   INTEGER NOT NULL DEFAULT 0,
    ignored   INTEGER NOT NULL DEFAULT 0   -- 1 = hidden personal file (see ignored_hashes)
);

-- Files the user chose to keep out of the library, by content (so moves/renames stay hidden).
CREATE TABLE IF NOT EXISTS ignored_hashes (
    sha256    TEXT PRIMARY KEY,
    note      TEXT,
    added_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Nested collections ("Neuroscience" > "Olfaction").
CREATE TABLE IF NOT EXISTS collections (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL,
    parent_id INTEGER REFERENCES collections(id) ON DELETE CASCADE,
    position  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (parent_id, name)
);
CREATE TABLE IF NOT EXISTS paper_collections (
    paper_id      INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    PRIMARY KEY (paper_id, collection_id)
);
-- Highlights and sticky notes made in the built-in reader. Rects are PDF user-space
-- [x1, y1, x2, y2] boxes (one per line), so they survive zoom and can be written into a PDF.
CREATE TABLE IF NOT EXISTS annotations (
    id         INTEGER PRIMARY KEY,
    paper_id   INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    page       INTEGER NOT NULL,              -- 1-based
    kind       TEXT NOT NULL DEFAULT 'highlight',  -- 'highlight' | 'note'
    color      TEXT NOT NULL DEFAULT 'yellow',      -- yellow | blue | red | green | purple
    rects      TEXT NOT NULL DEFAULT '[]',
    text       TEXT NOT NULL DEFAULT '',      -- the highlighted words
    comment    TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS annotations_paper ON annotations(paper_id, page);

-- Papers given their own working folder (notes, highlights, ink, references).
CREATE TABLE IF NOT EXISTS focus (
    paper_id   INTEGER PRIMARY KEY REFERENCES papers(id) ON DELETE CASCADE,
    dir        TEXT,
    state      TEXT NOT NULL DEFAULT 'active',  -- 'active' | 'archived' | 'dismissed' (suggestion declined)
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Reference tree (OpenAlex): what a paper cites and who cites it.
CREATE TABLE IF NOT EXISTS refs (
    id          INTEGER PRIMARY KEY,
    paper_id    INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    direction   TEXT NOT NULL,              -- 'cited' | 'citing'
    position    INTEGER NOT NULL,
    openalex_id TEXT,
    doi         TEXT,                        -- lower-case, no https://doi.org/
    title       TEXT,
    authors     TEXT NOT NULL DEFAULT '[]',
    year        INTEGER,
    venue       TEXT,
    is_oa       INTEGER NOT NULL DEFAULT 0,  -- 1 = has a free PDF link
    pdf_url     TEXT,
    landing_url TEXT,
    status      TEXT NOT NULL DEFAULT 'none', -- none | downloaded | failed
    file_path   TEXT
);
CREATE INDEX IF NOT EXISTS refs_paper ON refs(paper_id, direction, position);
CREATE TABLE IF NOT EXISTS ref_meta (
    paper_id     INTEGER PRIMARY KEY REFERENCES papers(id) ON DELETE CASCADE,
    openalex_id  TEXT,
    doi          TEXT,
    citing_total INTEGER NOT NULL DEFAULT 0,
    fetched_at   TEXT NOT NULL
);

-- Handwriting. surface 'pdf' = drawn on a PDF page (PDF user-space points);
-- 'notebook' = separate notebook pages (595 x 842 pt, like A4).
CREATE TABLE IF NOT EXISTS ink (
    paper_id   INTEGER NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    surface    TEXT NOT NULL,
    page       INTEGER NOT NULL,
    strokes    TEXT NOT NULL DEFAULT '[]',
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (paper_id, surface, page)
);

-- Google Drive folders synced one way (Drive -> library) and the files fetched from them.
CREATE TABLE IF NOT EXISTS drive_folders (
    id        TEXT PRIMARY KEY,           -- Drive folder id
    name      TEXT NOT NULL,
    last_sync TEXT
);
CREATE TABLE IF NOT EXISTS drive_files (
    file_id    TEXT PRIMARY KEY,          -- Drive file id
    folder_id  TEXT NOT NULL,
    md5        TEXT NOT NULL DEFAULT '',
    modified   TEXT,
    local_path TEXT NOT NULL
);

-- First-page text kept for items whose file isn't on this computer (Google Drive), so AI
-- organising can still read it.
CREATE TABLE IF NOT EXISTS page_text (
    paper_id INTEGER PRIMARY KEY REFERENCES papers(id) ON DELETE CASCADE,
    text     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS pc_collection ON paper_collections(collection_id);
CREATE INDEX IF NOT EXISTS files_sha    ON files(sha256);
CREATE INDEX IF NOT EXISTS files_paper  ON files(paper_id);
CREATE INDEX IF NOT EXISTS files_folder ON files(folder_id);
CREATE INDEX IF NOT EXISTS papers_isbn  ON papers(isbn);
CREATE INDEX IF NOT EXISTS papers_kind  ON papers(kind);

CREATE VIRTUAL TABLE IF NOT EXISTS papers_fts USING fts5(
    title, authors, abstract, doi, venue, isbn, publisher,
    content='papers', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS papers_ai AFTER INSERT ON papers BEGIN
    INSERT INTO papers_fts(rowid, title, authors, abstract, doi, venue, isbn, publisher)
    VALUES (new.id, new.title, new.authors, new.abstract, new.doi, new.venue, new.isbn, new.publisher);
END;
CREATE TRIGGER IF NOT EXISTS papers_ad AFTER DELETE ON papers BEGIN
    INSERT INTO papers_fts(papers_fts, rowid, title, authors, abstract, doi, venue, isbn, publisher)
    VALUES ('delete', old.id, old.title, old.authors, old.abstract, old.doi, old.venue, old.isbn, old.publisher);
END;
CREATE TRIGGER IF NOT EXISTS papers_au AFTER UPDATE ON papers BEGIN
    INSERT INTO papers_fts(papers_fts, rowid, title, authors, abstract, doi, venue, isbn, publisher)
    VALUES ('delete', old.id, old.title, old.authors, old.abstract, old.doi, old.venue, old.isbn, old.publisher);
    INSERT INTO papers_fts(rowid, title, authors, abstract, doi, venue, isbn, publisher)
    VALUES (new.id, new.title, new.authors, new.abstract, new.doi, new.venue, new.isbn, new.publisher);
END;
"#;

/// Current schema version. v1 = Python prototype, v2 = 0.1.0, v3 = collections + hidden files,
/// v4 = annotations, Focus, references, ink and settings (all new tables, so v3 -> v4 needs no migration step).
const SCHEMA_VERSION: i64 = 4;

pub fn open(path: &Path) -> rusqlite::Result<Db> {
    let conn = Connection::open(path)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?; // the CLI and the app may share the file
    migrate(&conn)?;
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(Arc::new(Mutex::new(conn)))
}

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut st = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    Ok(names.iter().any(|n| n == column))
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == 2 {
        // 0.1.0 -> 0.2.0: additive. New tables come from SCHEMA; add the new column here.
        if !has_column(conn, "files", "ignored")? {
            conn.execute_batch("ALTER TABLE files ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0")?;
        }
        return Ok(());
    }
    rebuild_prototype(conn)
}

/// Pre-release databases: keep the user's linked folders, rebuild everything else.
/// The index is derived from files on disk, so a rescan restores it.
fn rebuild_prototype(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let has_folders: bool = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'folders'",
        [],
        |r| Ok(r.get::<_, i64>(0)? > 0),
    )?;
    if version >= 2 || !has_folders {
        return Ok(());
    }
    let folders: Vec<(String, i64)> = {
        let mut st = conn.prepare("SELECT path, watch FROM folders")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    conn.execute_batch(
        "DROP TABLE IF EXISTS papers_fts; DROP TABLE IF EXISTS files;
         DROP TABLE IF EXISTS papers; DROP TABLE IF EXISTS folders;",
    )?;
    conn.execute_batch(SCHEMA)?;
    for (path, watch) in folders {
        conn.execute("INSERT INTO folders(path, watch) VALUES (?, ?)", rusqlite::params![path, watch])?;
    }
    Ok(())
}

#[cfg(test)]
pub fn open_in_memory() -> rusqlite::Result<Db> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA)?;
    Ok(Arc::new(Mutex::new(conn)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn migrates_prototype_db_keeping_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("old.sqlite3");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, watch INTEGER NOT NULL DEFAULT 1);
                 CREATE TABLE papers (id INTEGER PRIMARY KEY, title TEXT);
                 INSERT INTO folders(path, watch) VALUES ('/home/me/Papers', 1);",
            )
            .unwrap();
        }
        let db = super::open(&path).unwrap();
        let c = db.lock().unwrap();
        let p: String = c.query_row("SELECT path FROM folders", [], |r| r.get(0)).unwrap();
        assert_eq!(p, "/home/me/Papers");
        c.execute("INSERT INTO papers(kind, title) VALUES ('book', 'x')", []).unwrap();
        assert!(super::has_column(&c, "files", "ignored").unwrap());
        drop(c);
        drop(db);
        // Re-opening a current database changes nothing.
        let db = super::open(&path).unwrap();
        let n: i64 = db.lock().unwrap().query_row("SELECT count(*) FROM papers", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn upgrades_v2_additively() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("v2.sqlite3");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, watch INTEGER NOT NULL DEFAULT 1,
                    managed INTEGER NOT NULL DEFAULT 0, added_at TEXT, last_scan TEXT);
                 CREATE TABLE papers (id INTEGER PRIMARY KEY, kind TEXT NOT NULL DEFAULT 'paper', title TEXT,
                    authors TEXT NOT NULL DEFAULT '[]', year INTEGER, doi TEXT UNIQUE, arxiv_id TEXT, venue TEXT,
                    abstract TEXT, isbn TEXT, publisher TEXT, pages INTEGER, rating INTEGER NOT NULL DEFAULT 0,
                    read_status TEXT NOT NULL DEFAULT 'unread', added_at TEXT, updated_at TEXT);
                 CREATE TABLE files (id INTEGER PRIMARY KEY, paper_id INTEGER, folder_id INTEGER, path TEXT UNIQUE NOT NULL,
                    format TEXT NOT NULL DEFAULT 'pdf', sha256 TEXT NOT NULL, size INTEGER, mtime REAL,
                    missing INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO papers(title, rating) VALUES ('kept', 5);
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let db = super::open(&path).unwrap();
        let c = db.lock().unwrap();
        let rating: i64 = c.query_row("SELECT rating FROM papers WHERE title = 'kept'", [], |r| r.get(0)).unwrap();
        assert_eq!(rating, 5, "0.1.0 data survives the upgrade");
        assert!(super::has_column(&c, "files", "ignored").unwrap());
        c.execute("INSERT INTO collections(name) VALUES ('Neuro')", []).unwrap();
    }
}
