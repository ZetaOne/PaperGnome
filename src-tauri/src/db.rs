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
    missing   INTEGER NOT NULL DEFAULT 0
);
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

/// Bump when SCHEMA changes incompatibly.
const SCHEMA_VERSION: i64 = 2;

pub fn open(path: &Path) -> rusqlite::Result<Db> {
    let conn = Connection::open(path)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    migrate(&conn)?;
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(Arc::new(Mutex::new(conn)))
}

/// Pre-release databases: keep the user's linked folders, rebuild everything else.
/// The index is derived from files on disk, so a rescan restores it.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let has_folders: bool = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'folders'",
        [],
        |r| Ok(r.get::<_, i64>(0)? > 0),
    )?;
    if version >= SCHEMA_VERSION || !has_folders {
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
        drop(c);
        drop(db);
        // Re-opening a current database changes nothing.
        let db = super::open(&path).unwrap();
        let n: i64 = db.lock().unwrap().query_row("SELECT count(*) FROM papers", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
