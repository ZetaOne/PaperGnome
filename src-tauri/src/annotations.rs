//! Highlights and sticky notes made in the built-in reader.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::library::Res;

pub const COLORS: &[&str] = &["yellow", "blue", "red", "green", "purple"];

/// What each colour means; used to group highlights in notes.
pub fn color_meaning(color: &str) -> &'static str {
    match color {
        "yellow" => "Key findings",
        "blue" => "Methods",
        "red" => "Questions & disagreements",
        "green" => "To cite",
        _ => "Other",
    }
}

pub fn color_rgb(color: &str) -> [f32; 3] {
    match color {
        "blue" => [0.42, 0.68, 1.0],
        "red" => [1.0, 0.45, 0.45],
        "green" => [0.45, 0.85, 0.45],
        "purple" => [0.75, 0.55, 1.0],
        _ => [1.0, 0.86, 0.2],
    }
}

/// When a paper has this many highlights or notes with comments, PaperGnome suggests Focus.
pub const SUGGEST_HIGHLIGHTS: i64 = 15;
pub const SUGGEST_NOTES: i64 = 3;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Annotation {
    pub id: i64,
    pub paper_id: i64,
    pub page: i64,
    pub kind: String,
    pub color: String,
    /// PDF user-space boxes [x1, y1, x2, y2].
    pub rects: Vec<[f64; 4]>,
    pub text: String,
    pub comment: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct NewAnnotation {
    pub paper_id: i64,
    pub page: i64,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub rects: Vec<[f64; 4]>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub comment: String,
}
fn default_kind() -> String {
    "highlight".into()
}
fn default_color() -> String {
    "yellow".into()
}

#[derive(Debug, Default, Deserialize)]
pub struct AnnotationPatch {
    pub color: Option<String>,
    pub comment: Option<String>,
}

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

const COLS: &str = "id, paper_id, page, kind, color, rects, text, comment, created_at, updated_at";

fn from_row(r: &Row) -> rusqlite::Result<Annotation> {
    let rects: String = r.get(5)?;
    Ok(Annotation {
        id: r.get(0)?,
        paper_id: r.get(1)?,
        page: r.get(2)?,
        kind: r.get(3)?,
        color: r.get(4)?,
        rects: serde_json::from_str(&rects).unwrap_or_default(),
        text: r.get(6)?,
        comment: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

fn check_color(c: &str) -> Res<()> {
    if COLORS.contains(&c) { Ok(()) } else { Err(format!("Unknown colour: {c}")) }
}

pub fn list(c: &Connection, paper_id: i64) -> Res<Vec<Annotation>> {
    let mut st = c
        .prepare(&format!("SELECT {COLS} FROM annotations WHERE paper_id = ? ORDER BY page, id"))
        .map_err(e)?;
    let rows = st.query_map([paper_id], from_row).map_err(e)?.collect::<Result<_, _>>().map_err(e);
    rows
}

pub fn get(c: &Connection, id: i64) -> Res<Annotation> {
    c.query_row(&format!("SELECT {COLS} FROM annotations WHERE id = ?"), [id], from_row)
        .optional()
        .map_err(e)?
        .ok_or_else(|| "No such annotation".into())
}

pub fn add(c: &Connection, a: &NewAnnotation) -> Res<Annotation> {
    check_color(&a.color)?;
    if !["highlight", "note"].contains(&a.kind.as_str()) {
        return Err("Annotation kind must be highlight or note".into());
    }
    if a.page < 1 {
        return Err("Page numbers start at 1".into());
    }
    let rects = serde_json::to_string(&a.rects).map_err(|x| x.to_string())?;
    c.execute(
        "INSERT INTO annotations(paper_id, page, kind, color, rects, text, comment) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![a.paper_id, a.page, a.kind, a.color, rects, a.text.trim(), a.comment.trim()],
    )
    .map_err(e)?;
    get(c, c.last_insert_rowid())
}

pub fn update(c: &Connection, id: i64, p: &AnnotationPatch) -> Res<Annotation> {
    if let Some(col) = &p.color {
        check_color(col)?;
        c.execute("UPDATE annotations SET color = ?, updated_at = datetime('now') WHERE id = ?", params![col, id])
            .map_err(e)?;
    }
    if let Some(cm) = &p.comment {
        c.execute("UPDATE annotations SET comment = ?, updated_at = datetime('now') WHERE id = ?", params![cm.trim(), id])
            .map_err(e)?;
    }
    get(c, id)
}

pub fn delete(c: &Connection, id: i64) -> Res<i64> {
    let paper_id: i64 = get(c, id)?.paper_id;
    c.execute("DELETE FROM annotations WHERE id = ?", [id]).map_err(e)?;
    Ok(paper_id)
}

/// (highlights, notes-with-comments) for a paper.
pub fn counts(c: &Connection, paper_id: i64) -> Res<(i64, i64)> {
    c.query_row(
        "SELECT (SELECT count(*) FROM annotations WHERE paper_id = ?1 AND kind = 'highlight'),
                (SELECT count(*) FROM annotations WHERE paper_id = ?1 AND comment <> '')",
        [paper_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(e)
}
