//! Handwriting storage and export. Strokes are drawn by the UI (see src/lib/ink.ts) and stored as
//! JSON per page. On export they become PDF Ink annotations (on PDF pages) or a notebook PDF.

use lopdf::{dictionary, Document, Object, Stream};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::library::Res;

pub const NOTEBOOK_W: f64 = 595.0;
pub const NOTEBOOK_H: f64 = 842.0;
pub const RULE_GAP: f64 = 24.0;
pub const MARGIN_X: f64 = 72.0;

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Stroke {
    pub t: String,
    pub c: String,
    pub w: f64,
    pub p: Vec<f64>,
}

#[derive(Debug, Serialize)]
pub struct InkPage {
    pub page: i64,
    pub strokes: Value,
}

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

pub fn load(c: &Connection, paper_id: i64, surface: &str) -> Res<Vec<InkPage>> {
    let mut st = c
        .prepare("SELECT page, strokes FROM ink WHERE paper_id = ? AND surface = ? ORDER BY page")
        .map_err(e)?;
    let rows = st
        .query_map(params![paper_id, surface], |r| {
            let s: String = r.get(1)?;
            Ok(InkPage { page: r.get(0)?, strokes: serde_json::from_str(&s).unwrap_or(Value::Array(vec![])) })
        })
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e);
    rows
}

pub fn save(c: &Connection, paper_id: i64, surface: &str, page: i64, strokes: &Value) -> Res<()> {
    if !["pdf", "notebook"].contains(&surface) {
        return Err("Unknown ink surface".into());
    }
    let parsed: Vec<Stroke> = serde_json::from_value(strokes.clone()).map_err(|x| format!("Bad strokes: {x}"))?;
    if parsed.is_empty() && surface == "pdf" {
        c.execute("DELETE FROM ink WHERE paper_id = ? AND surface = ? AND page = ?", params![paper_id, surface, page]).map_err(e)?;
        return Ok(());
    }
    let json = serde_json::to_string(&parsed).map_err(|x| x.to_string())?;
    c.execute(
        "INSERT INTO ink(paper_id, surface, page, strokes, updated_at) VALUES (?, ?, ?, ?, datetime('now'))
         ON CONFLICT(paper_id, surface, page) DO UPDATE SET strokes = excluded.strokes, updated_at = excluded.updated_at",
        params![paper_id, surface, page, json],
    )
    .map_err(e)?;
    Ok(())
}

/// Notebook pages are kept as a dense list; removing one shifts the later ones down.
pub fn delete_notebook_page(c: &Connection, paper_id: i64, page: i64) -> Res<()> {
    c.execute("DELETE FROM ink WHERE paper_id = ? AND surface = 'notebook' AND page = ?", params![paper_id, page]).map_err(e)?;
    let later: Vec<i64> = {
        let mut st = c
            .prepare("SELECT page FROM ink WHERE paper_id = ? AND surface = 'notebook' AND page > ? ORDER BY page")
            .map_err(e)?;
        let rows = st.query_map(params![paper_id, page], |r| r.get(0)).map_err(e)?.collect::<Result<_, _>>().map_err(e)?;
        rows
    };
    // Ascending order: each target slot was freed by the previous step.
    for pg in later {
        c.execute("UPDATE ink SET page = ? WHERE paper_id = ? AND surface = 'notebook' AND page = ?", params![pg - 1, paper_id, pg])
            .map_err(e)?;
    }
    Ok(())
}

pub fn strokes_by_page(c: &Connection, paper_id: i64, surface: &str) -> Res<Vec<(i64, Vec<Stroke>)>> {
    Ok(load(c, paper_id, surface)?
        .into_iter()
        .map(|p| (p.page, serde_json::from_value(p.strokes).unwrap_or_default()))
        .collect())
}

// ---- geometry -----------------------------------------------------------------------------

fn is_shape(t: &str) -> bool {
    matches!(t, "line" | "arrow" | "rect" | "ellipse")
}

/// Same expansion as `polyline` in src/lib/ink.ts.
pub fn polyline(s: &Stroke) -> Vec<(f64, f64, f64)> {
    let p = &s.p;
    if !is_shape(&s.t) {
        return p.chunks_exact(3).map(|c| (c[0], c[1], c[2])).collect();
    }
    if p.len() < 6 {
        return vec![];
    }
    let (x1, y1, x2, y2) = (p[0], p[1], p[3], p[4]);
    match s.t.as_str() {
        "line" | "arrow" => vec![(x1, y1, 0.5), (x2, y2, 0.5)],
        "rect" => vec![(x1, y1, 0.5), (x2, y1, 0.5), (x2, y2, 0.5), (x1, y2, 0.5), (x1, y1, 0.5)],
        _ => {
            let (cx, cy, rx, ry) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0, (x2 - x1).abs() / 2.0, (y2 - y1).abs() / 2.0);
            (0..=48)
                .map(|i| {
                    let a = i as f64 / 48.0 * std::f64::consts::TAU;
                    (cx + rx * a.cos(), cy + ry * a.sin(), 0.5)
                })
                .collect()
        }
    }
}

fn arrow_head(s: &Stroke) -> Vec<Vec<(f64, f64)>> {
    if s.t != "arrow" || s.p.len() < 6 {
        return vec![];
    }
    let (x1, y1, x2, y2) = (s.p[0], s.p[1], s.p[3], s.p[4]);
    let ang = (y2 - y1).atan2(x2 - x1);
    let len = (s.w * 6.0).max(6.0);
    [0.45f64, -0.45]
        .iter()
        .map(|d| vec![(x2 - len * (ang + d).cos(), y2 - len * (ang + d).sin()), (x2, y2)])
        .collect()
}

fn width_at(s: &Stroke, pressure: f64) -> f64 {
    match s.t.as_str() {
        "marker" => s.w * 5.0,
        t if is_shape(t) => s.w,
        _ => s.w * (0.35 + 1.3 * pressure.clamp(0.05, 1.0)),
    }
}

pub fn rgb(css: &str) -> [f32; 3] {
    let h = css.trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return [((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0];
        }
    }
    [0.1, 0.1, 0.1]
}

// ---- PDF Ink annotations (strokes drawn on PDF pages) ----------------------------------------

/// Annotation dictionaries for one page's strokes (points are already PDF user space).
pub fn annotations(strokes: &[Stroke]) -> Vec<lopdf::Dictionary> {
    let mut out = vec![];
    for s in strokes {
        let mut lines: Vec<Vec<(f64, f64)>> = vec![polyline(s).into_iter().map(|(x, y, _)| (x, y)).collect()];
        lines.extend(arrow_head(s));
        let pts: Vec<(f64, f64)> = lines.iter().flatten().copied().collect();
        if pts.is_empty() {
            continue;
        }
        let w = if s.t == "pen" {
            // Average pressure-scaled width.
            let ps = polyline(s);
            ps.iter().map(|p| width_at(s, p.2)).sum::<f64>() / ps.len().max(1) as f64
        } else {
            width_at(s, 0.5)
        };
        let pad = w + 2.0;
        let (x1, y1, x2, y2) = pts.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, p| {
            (a.0.min(p.0), a.1.min(p.1), a.2.max(p.0), a.3.max(p.1))
        });
        let ink_list: Vec<Object> = lines
            .iter()
            .map(|l| Object::Array(l.iter().flat_map(|(x, y)| [Object::Real(*x as f32), Object::Real(*y as f32)]).collect()))
            .collect();
        let c = rgb(&s.c);
        out.push(dictionary! {
            "Type" => "Annot", "Subtype" => "Ink", "F" => 4,
            "Rect" => vec![Object::Real((x1 - pad) as f32), Object::Real((y1 - pad) as f32), Object::Real((x2 + pad) as f32), Object::Real((y2 + pad) as f32)],
            "InkList" => ink_list,
            "BS" => dictionary! { "W" => Object::Real(w as f32), "S" => "S" },
            "C" => vec![Object::Real(c[0]), Object::Real(c[1]), Object::Real(c[2])],
            "CA" => Object::Real(if s.t == "marker" { 0.35 } else { 1.0 }),
            "T" => Object::string_literal("PaperGnome"),
        });
    }
    out
}

// ---- Notebook PDF --------------------------------------------------------------------------

fn page_content(strokes: &[Stroke]) -> String {
    let mut s = String::new();
    // Ruled paper: light blue lines and a red margin, matching the notebook in the app.
    s.push_str("q 0.79 0.84 0.91 RG 0.5 w\n");
    let mut y = RULE_GAP * 3.0;
    while y < NOTEBOOK_H - RULE_GAP {
        s.push_str(&format!("0 {:.2} m {NOTEBOOK_W} {:.2} l S\n", NOTEBOOK_H - y, NOTEBOOK_H - y));
        y += RULE_GAP;
    }
    s.push_str(&format!("0.93 0.6 0.6 RG {MARGIN_X} 0 m {MARGIN_X} {NOTEBOOK_H} l S Q\n"));
    let fy = |y: f64| NOTEBOOK_H - y; // notebook y grows downward
    for st in strokes {
        let c = rgb(&st.c);
        s.push_str("q 1 J 1 j\n");
        if st.t == "marker" {
            s.push_str("/GSm gs\n");
        }
        s.push_str(&format!("{} {} {} RG\n", c[0], c[1], c[2]));
        let pts = polyline(st);
        if st.t == "pen" && pts.len() > 1 {
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                s.push_str(&format!(
                    "{:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
                    width_at(st, (a.2 + b.2) / 2.0), a.0, fy(a.1), b.0, fy(b.1)
                ));
            }
        } else if pts.len() == 1 {
            let (x, y, p) = pts[0];
            s.push_str(&format!("{:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n", width_at(st, p), x, fy(y), x + 0.01, fy(y)));
        } else {
            let mut lines: Vec<Vec<(f64, f64)>> = vec![pts.iter().map(|p| (p.0, p.1)).collect()];
            lines.extend(arrow_head(st));
            s.push_str(&format!("{:.2} w\n", width_at(st, 0.5)));
            for l in lines {
                for (i, (x, y)) in l.iter().enumerate() {
                    s.push_str(&format!("{:.2} {:.2} {}\n", x, fy(*y), if i == 0 { "m" } else { "l" }));
                }
                s.push_str("S\n");
            }
        }
        s.push_str("Q\n");
    }
    s
}

/// Write the notebook pages as a PDF (ruled A4 pages with the handwriting as vector paths).
pub fn notebook_pdf(pages: &[Vec<Stroke>], dest: &std::path::Path) -> Res<()> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let gs = doc.add_object(dictionary! { "Type" => "ExtGState", "CA" => Object::Real(0.35) });
    let resources = doc.add_object(dictionary! { "ExtGState" => dictionary! { "GSm" => gs } });
    let mut kids = vec![];
    for strokes in pages {
        let content = doc.add_object(Stream::new(dictionary! {}, page_content(strokes).into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Resources" => resources,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(NOTEBOOK_W as f32), Object::Real(NOTEBOOK_H as f32)],
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.compress();
    let tmp = dest.with_extension("pdf.part");
    doc.save(&tmp).map_err(|x| x.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|x| x.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pen() -> Stroke {
        Stroke { t: "pen".into(), c: "#1a5fb4".into(), w: 1.6, p: vec![10.0, 10.0, 0.3, 50.0, 40.0, 0.9, 90.0, 20.0, 0.5] }
    }

    #[test]
    fn store_and_export() {
        let db = crate::db::open_in_memory().unwrap();
        let c = db.lock().unwrap();
        c.execute("INSERT INTO papers(title) VALUES ('x')", []).unwrap();
        let strokes = serde_json::to_value(vec![pen(), Stroke { t: "arrow".into(), c: "#c01c28".into(), w: 1.6, p: vec![0.0, 0.0, 0.5, 100.0, 100.0, 0.5] }]).unwrap();
        save(&c, 1, "notebook", 0, &strokes).unwrap();
        save(&c, 1, "notebook", 1, &serde_json::json!([])).unwrap();
        save(&c, 1, "pdf", 3, &strokes).unwrap();
        save(&c, 1, "pdf", 3, &serde_json::json!([])).unwrap();
        assert!(load(&c, 1, "pdf").unwrap().is_empty(), "empty PDF page ink is removed");
        let nb = strokes_by_page(&c, 1, "notebook").unwrap();
        assert_eq!(nb.len(), 2);
        assert!(save(&c, 1, "pdf", 1, &serde_json::json!([{"t": "pen"}])).is_err());

        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("notebook.pdf");
        notebook_pdf(&nb.into_iter().map(|p| p.1).collect::<Vec<_>>(), &out).unwrap();
        let doc = Document::load(&out).unwrap();
        assert_eq!(doc.get_pages().len(), 2);

        let ann = annotations(&[pen()]);
        assert_eq!(ann.len(), 1);
        assert!(matches!(ann[0].get(b"InkList").unwrap(), Object::Array(a) if a.len() == 1));
    }

    #[test]
    fn delete_shifts_notebook_pages() {
        let db = crate::db::open_in_memory().unwrap();
        let c = db.lock().unwrap();
        c.execute("INSERT INTO papers(title) VALUES ('x')", []).unwrap();
        for pg in 0..4 {
            save(&c, 1, "notebook", pg, &serde_json::to_value(vec![Stroke { w: pg as f64 + 1.0, ..pen() }]).unwrap()).unwrap();
        }
        delete_notebook_page(&c, 1, 1).unwrap();
        let pages = strokes_by_page(&c, 1, "notebook").unwrap();
        let summary: Vec<(i64, f64)> = pages.iter().map(|(p, s)| (*p, s[0].w)).collect();
        assert_eq!(summary, vec![(0, 1.0), (1, 3.0), (2, 4.0)]);
    }
}
