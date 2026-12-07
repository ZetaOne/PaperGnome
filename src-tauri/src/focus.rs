//! Focus: a working folder for a paper you study closely.
//!
//! ```text
//! Focus/
//! └── Buck & Axel 1991 – A novel multigene family/
//!     ├── Buck & Axel 1991 – A novel multigene family.md   main note (written once, then yours)
//!     ├── Buck & Axel 1991 – A novel multigene family – highlights.md   rewritten by PaperGnome
//!     ├── paper.pdf        copy of the original with your highlights written in
//!     ├── ink/  figures/  references/{cited,citing}/   (downloaded references live in the library)
//! ```
//! The original file is never modified. The Focus root carries `.papergnome-ignore`, so the
//! indexer and watcher skip these copies even when the root sits inside a linked folder.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use lopdf::{dictionary, Document, Object, ObjectId, StringFormat};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::annotations::{self, Annotation};
use crate::indexer::IGNORE_MARKER;
use crate::ink;
use crate::library::{self, Paper, Res};

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

// ---- settings --------------------------------------------------------------------

pub fn setting(c: &Connection, key: &str) -> Res<Option<String>> {
    c.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional().map_err(e)
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> Res<()> {
    c.execute("INSERT INTO settings(key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])
        .map_err(e)?;
    Ok(())
}

/// Where Focus folders go: the saved setting, else `default`.
pub fn root(c: &Connection, default: &Path) -> Res<PathBuf> {
    Ok(setting(c, "focus_root")?.map(PathBuf::from).unwrap_or_else(|| default.to_path_buf()))
}

// ---- status ----------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct FocusInfo {
    pub paper_id: i64,
    /// "active" | "archived" | "dismissed" | "none"
    pub state: String,
    pub dir: Option<String>,
    pub main_note: Option<String>,
    pub highlights: i64,
    pub notes: i64,
    /// True when the paper is heavily annotated and the user has not answered the suggestion yet.
    pub suggest: bool,
}

pub fn info(c: &Connection, paper_id: i64) -> Res<FocusInfo> {
    let row: Option<(String, Option<String>)> = c
        .query_row("SELECT state, dir FROM focus WHERE paper_id = ?", [paper_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(e)?;
    let (highlights, notes) = annotations::counts(c, paper_id)?;
    let (state, dir) = row.unwrap_or(("none".into(), None));
    let suggest = state == "none"
        && (highlights >= annotations::SUGGEST_HIGHLIGHTS || notes >= annotations::SUGGEST_NOTES);
    let main_note = dir.as_ref().map(|d| {
        let name = Path::new(d).file_name().unwrap_or_default().to_string_lossy().to_string();
        Path::new(d).join(format!("{name}.md")).to_string_lossy().to_string()
    });
    Ok(FocusInfo { paper_id, state, dir, main_note, highlights, notes, suggest })
}

pub fn set_state(c: &Connection, paper_id: i64, state: &str) -> Res<()> {
    if !["active", "archived", "dismissed"].contains(&state) {
        return Err("Unknown Focus state".into());
    }
    c.execute(
        "INSERT INTO focus(paper_id, state) VALUES (?1, ?2) ON CONFLICT(paper_id) DO UPDATE SET state = ?2",
        params![paper_id, state],
    )
    .map_err(e)?;
    Ok(())
}

// ---- naming ----------------------------------------------------------------------

fn surname(author: &str) -> String {
    let a = author.trim();
    match a.split_once(',') {
        Some((last, _)) => last.trim().to_string(),
        None => a.split_whitespace().last().unwrap_or(a).to_string(),
    }
}

fn clean(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|ch| if ch.is_control() || "/\\:*?\"<>|#^[]".contains(ch) { ' ' } else { ch })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Buck & Axel 1991 – A novel multigene family"
pub fn folder_name(p: &Paper) -> String {
    let who = match p.authors.len() {
        0 => String::new(),
        1 => surname(&p.authors[0]),
        2 => format!("{} & {}", surname(&p.authors[0]), surname(&p.authors[1])),
        _ => format!("{} et al", surname(&p.authors[0])),
    };
    let year = p.year.map(|y| y.to_string()).unwrap_or_else(|| "n.d.".into());
    let title = clean(p.title.as_deref().unwrap_or("Untitled"));
    let mut short = String::new();
    for w in title.split(' ') {
        if short.chars().count() + w.chars().count() > 60 {
            break;
        }
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(w);
    }
    if short.is_empty() {
        short = title.chars().take(60).collect();
    }
    // Don't end a cut title on a dangling little word ("… receptors a").
    if short.len() < title.len() {
        const SMALL: &[&str] = &["a", "an", "the", "of", "and", "in", "on", "for", "to", "with", "by", "from", "at", "or"];
        while let Some((head, last)) = short.rsplit_once(' ') {
            if SMALL.contains(&last.to_lowercase().as_str()) { short = head.to_string() } else { break }
        }
    }
    let head = clean(&format!("{who} {year}"));
    clean(&format!("{head} – {short}")).trim_end_matches('.').to_string()
}

pub fn deep_link(paper_id: i64, page: Option<i64>) -> String {
    match page {
        Some(p) => format!("papergnome://open?paper={paper_id}&page={p}"),
        None => format!("papergnome://open?paper={paper_id}"),
    }
}

// ---- creating and syncing --------------------------------------------------------

fn main_file(p: &Paper) -> Option<String> {
    // Google Drive items count only when they have been downloaded (opened) once.
    p.files.as_ref()?.iter().filter(|f| !f.missing).find_map(|f| match crate::gdrive::parse_cloud(&f.path) {
        Some(_) => crate::gdrive::cached(&f.path).map(|p| p.to_string_lossy().to_string()),
        None => Some(f.path.clone()),
    })
}

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn main_note(p: &Paper, name: &str) -> String {
    let mut s = String::from("---\n");
    let _ = writeln!(s, "title: {}", yaml_str(p.title.as_deref().unwrap_or("Untitled")));
    if !p.authors.is_empty() {
        let _ = writeln!(s, "authors: [{}]", p.authors.iter().map(|a| yaml_str(a)).collect::<Vec<_>>().join(", "));
    }
    if let Some(y) = p.year {
        let _ = writeln!(s, "year: {y}");
    }
    if let Some(d) = &p.doi {
        let _ = writeln!(s, "doi: {}", yaml_str(d));
    }
    let _ = writeln!(s, "tags: [{}, focus]", p.kind);
    let _ = writeln!(s, "papergnome: {}", deep_link(p.id, None));
    s.push_str("---\n\n");
    let _ = writeln!(s, "# {}\n", p.title.as_deref().unwrap_or("Untitled"));
    let mut line = vec![];
    if !p.authors.is_empty() {
        line.push(p.authors.join(", "));
    }
    if let Some(y) = p.year {
        line.push(y.to_string());
    }
    line.push(format!("[Open in PaperGnome]({})", deep_link(p.id, None)));
    if let Some(d) = &p.doi {
        line.push(format!("[DOI](https://doi.org/{d})"));
    }
    let _ = writeln!(s, "{}\n", line.join(" · "));
    s.push_str("## Summary\n\n\n## Why it matters to me\n\n\n## Methods\n\n\n## Open questions\n\n\n## My thoughts\n\n\n");
    let _ = writeln!(s, "## Highlights\n\n![[{name} – highlights]]\n");
    s.push_str("## Handwritten notes & figures\n\nHandwritten notebook: `ink/notebook.pdf`. Clipped figures are listed in the highlights note and saved in `figures/`.\n");
    s
}

/// Figures clipped into `figures/`, listed in the highlights note.
fn figures_md(dir: &Path) -> String {
    let mut figs: Vec<String> = std::fs::read_dir(dir.join("figures"))
        .map(|rd| rd.flatten().map(|f| f.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".png")).collect())
        .unwrap_or_default();
    if figs.is_empty() {
        return String::new();
    }
    figs.sort_by_key(|n| {
        let num = |pre: &str| n.split(pre).nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()?.parse::<i64>().ok()).unwrap_or(0);
        (num("p"), num("fig"))
    });
    let mut s = String::from("## Figures\n\n");
    for f in figs {
        let _ = writeln!(s, "![{}](figures/{})\n", f.trim_end_matches(".png"), f.replace(' ', "%20"));
    }
    s
}

pub fn highlights_md(p: &Paper, notes: &[Annotation]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "<!-- Written by PaperGnome and rewritten whenever you highlight. Put your own words in the main note. -->\n");
    let _ = writeln!(s, "# Highlights: {}\n", p.title.as_deref().unwrap_or("Untitled"));
    if notes.is_empty() {
        s.push_str("_No highlights yet. Select text in PaperGnome's reader to add some._\n\n");
    }
    for color in annotations::COLORS {
        let group: Vec<_> = notes.iter().filter(|a| a.kind == "highlight" && a.color == *color).collect();
        if group.is_empty() {
            continue;
        }
        let _ = writeln!(s, "## {}\n", annotations::color_meaning(color));
        for a in group {
            for l in a.text.lines().filter(|l| !l.trim().is_empty()) {
                let _ = writeln!(s, "> {}", l.trim());
            }
            let _ = writeln!(s, "> — [p. {}]({})\n", a.page, deep_link(p.id, Some(a.page)));
            if !a.comment.is_empty() {
                let _ = writeln!(s, "{}\n", a.comment);
            }
        }
    }
    let sticky: Vec<_> = notes.iter().filter(|a| a.kind == "note").collect();
    if !sticky.is_empty() {
        s.push_str("## Notes on pages\n\n");
        for a in sticky {
            let _ = writeln!(s, "- [p. {}]({}) {}", a.page, deep_link(p.id, Some(a.page)), a.comment.replace('\n', " "));
        }
        s.push('\n');
    }
    s
}

/// Create (or complete) the Focus folder for a paper. Safe to call again: the main note
/// is only written if missing, everything else is refreshed.
pub fn create(c: &Connection, paper_id: i64, root: &Path) -> Res<PathBuf> {
    let p = library::get_paper(c, paper_id)?;
    std::fs::create_dir_all(root).map_err(|x| format!("{}: {x}", root.display()))?;
    let marker = root.join(IGNORE_MARKER);
    if !marker.exists() {
        std::fs::write(&marker, "PaperGnome working folders. The library index skips this folder.\n")
            .map_err(|x| x.to_string())?;
    }
    let existing: Option<String> =
        c.query_row("SELECT dir FROM focus WHERE paper_id = ?", [paper_id], |r| r.get(0)).optional().map_err(e)?.flatten();
    let dir = match existing.map(PathBuf::from).filter(|d| d.exists()) {
        Some(d) => d,
        None => {
            let base = folder_name(&p);
            let mut d = root.join(&base);
            let mut n = 2;
            while d.exists() {
                d = root.join(format!("{base} ({n})"));
                n += 1;
            }
            d
        }
    };
    for sub in ["ink", "figures", "references/cited", "references/citing"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|x| x.to_string())?;
    }
    let name = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
    let note = dir.join(format!("{name}.md"));
    if !note.exists() {
        std::fs::write(&note, main_note(&p, &name)).map_err(|x| x.to_string())?;
    }
    c.execute(
        "INSERT INTO focus(paper_id, dir, state) VALUES (?1, ?2, 'active')
         ON CONFLICT(paper_id) DO UPDATE SET dir = ?2, state = 'active'",
        params![paper_id, dir.to_string_lossy()],
    )
    .map_err(e)?;
    sync(c, paper_id, true)?;
    Ok(dir)
}

/// Refresh the highlights note (cheap) and, if asked, the annotated PDF copy.
/// Does nothing for papers that are not in Focus.
pub fn sync(c: &Connection, paper_id: i64, with_pdf: bool) -> Res<()> {
    let row: Option<(String, Option<String>)> = c
        .query_row("SELECT state, dir FROM focus WHERE paper_id = ?", [paper_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(e)?;
    let Some((state, Some(dir))) = row else { return Ok(()) };
    if state == "dismissed" {
        return Ok(());
    }
    let dir = PathBuf::from(dir);
    if !dir.exists() {
        return Ok(()); // the user removed it; recreate on the next "Focus" click
    }
    let p = library::get_paper(c, paper_id)?;
    let notes = annotations::list(c, paper_id)?;
    let name = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
    let md = highlights_md(&p, &notes) + &figures_md(&dir);
    std::fs::write(dir.join(format!("{name} – highlights.md")), md).map_err(|x| x.to_string())?;
    if with_pdf {
        let pdf_ink = ink::strokes_by_page(c, paper_id, "pdf")?;
        let notebook: Vec<Vec<ink::Stroke>> = ink::strokes_by_page(c, paper_id, "notebook")?.into_iter().map(|p| p.1).collect();
        if notebook.iter().any(|p| !p.is_empty()) {
            std::fs::create_dir_all(dir.join("ink")).map_err(|x| x.to_string())?;
            ink::notebook_pdf(&notebook, &dir.join("ink").join("notebook.pdf"))?;
        }
        if let Some(src) = main_file(&p) {
            let ext = Path::new(&src).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext == "pdf" {
                let dest = dir.join("paper.pdf");
                if let Err(err) = write_annotated_pdf(Path::new(&src), &dest, &notes, &pdf_ink) {
                    // An unusual or encrypted PDF: fall back to a plain copy so the folder is still complete.
                    eprintln!("[focus] annotating {src}: {err}");
                    std::fs::copy(&src, &dest).map_err(|x| x.to_string())?;
                }
            } else if !dir.join(format!("paper.{ext}")).exists() {
                std::fs::copy(&src, dir.join(format!("paper.{ext}"))).map_err(|x| x.to_string())?;
            }
        }
    }
    Ok(())
}

// ---- writing highlights into a PDF -------------------------------------------------

fn text_string(s: &str) -> Object {
    if s.is_ascii() {
        return Object::String(s.as_bytes().to_vec(), StringFormat::Literal);
    }
    let mut b = vec![0xFE, 0xFF];
    for u in s.encode_utf16() {
        b.extend_from_slice(&u.to_be_bytes());
    }
    Object::String(b, StringFormat::Hexadecimal)
}

fn reals(v: &[f64]) -> Object {
    Object::Array(v.iter().map(|x| Object::Real(*x as f32)).collect())
}

fn push_annot(doc: &mut Document, page: ObjectId, annot: ObjectId) -> Res<()> {
    let existing = doc.get_dictionary(page).map_err(|x| x.to_string())?.get(b"Annots").ok().cloned();
    match existing {
        Some(Object::Reference(r)) => {
            if let Ok(Object::Array(a)) = doc.get_object_mut(r) {
                a.push(Object::Reference(annot));
                return Ok(());
            }
            doc.get_dictionary_mut(page).map_err(|x| x.to_string())?.set("Annots", vec![Object::Reference(annot)]);
        }
        Some(Object::Array(mut a)) => {
            a.push(Object::Reference(annot));
            doc.get_dictionary_mut(page).map_err(|x| x.to_string())?.set("Annots", a);
        }
        _ => {
            doc.get_dictionary_mut(page).map_err(|x| x.to_string())?.set("Annots", vec![Object::Reference(annot)]);
        }
    }
    Ok(())
}

/// Copy `src` to `dest` with each highlight/note added as a standard PDF annotation, so the
/// highlights show up in any PDF reader. The source file is only read.
pub fn write_annotated_pdf(src: &Path, dest: &Path, notes: &[Annotation], pen: &[(i64, Vec<ink::Stroke>)]) -> Res<()> {
    let mut doc = Document::load(src).map_err(|x| x.to_string())?;
    if doc.is_encrypted() {
        return Err("encrypted PDF".into());
    }
    let pages = doc.get_pages();
    for a in notes {
        let Some(&page) = pages.get(&(a.page as u32)) else { continue };
        let rgb = annotations::color_rgb(&a.color);
        let color = Object::Array(rgb.iter().map(|x| Object::Real(*x)).collect());
        let dict = if a.kind == "highlight" && !a.rects.is_empty() {
            let (mut x1, mut y1, mut x2, mut y2) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            let mut quads = vec![];
            for r in &a.rects {
                let (l, b, rr, t) = (r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3]));
                x1 = x1.min(l);
                y1 = y1.min(b);
                x2 = x2.max(rr);
                y2 = y2.max(t);
                quads.extend_from_slice(&[l, t, rr, t, l, b, rr, b]);
            }
            dictionary! {
                "Type" => "Annot", "Subtype" => "Highlight", "F" => 4,
                "Rect" => reals(&[x1, y1, x2, y2]), "QuadPoints" => reals(&quads),
                "C" => color, "CA" => Object::Real(0.45),
                "Contents" => text_string(&a.comment), "T" => text_string("PaperGnome"),
                "NM" => text_string(&format!("papergnome-{}", a.id)),
            }
        } else {
            let (x, y) = a.rects.first().map(|r| (r[0], r[1])).unwrap_or((36.0, 36.0));
            dictionary! {
                "Type" => "Annot", "Subtype" => "Text", "F" => 4, "Name" => "Comment",
                "Rect" => reals(&[x, y, x + 20.0, y + 20.0]), "C" => color,
                "Contents" => text_string(&a.comment), "T" => text_string("PaperGnome"),
                "NM" => text_string(&format!("papergnome-{}", a.id)),
            }
        };
        let id = doc.add_object(dict);
        push_annot(&mut doc, page, id)?;
    }
    // Handwriting on PDF pages becomes Ink annotations.
    for (pg, strokes) in pen {
        let Some(&page) = pages.get(&(*pg as u32)) else { continue };
        for dict in ink::annotations(strokes) {
            let id = doc.add_object(dict);
            push_annot(&mut doc, page, id)?;
        }
    }
    let tmp = dest.with_extension("pdf.part");
    doc.save(&tmp).map_err(|x| x.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|x| x.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotations::NewAnnotation;

    #[test]
    fn names() {
        let mut p = library::tests::paper_stub();
        p.authors = vec!["Linda Buck".into(), "Richard Axel".into()];
        p.year = Some(1991);
        p.title = Some("A novel multigene family may encode odorant receptors: a molecular basis for odor recognition".into());
        assert_eq!(folder_name(&p), "Buck & Axel 1991 – A novel multigene family may encode odorant receptors");
        p.authors = vec!["Hodgkin, Alan".into(), "Huxley".into(), "Katz".into()];
        p.title = Some("A/B: test?".into());
        assert_eq!(folder_name(&p), "Hodgkin et al 1991 – A B test");
    }

    #[test]
    fn focus_folder_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let pdf = docs.join("buck.pdf");
        std::fs::write(&pdf, library::tests::pdf_bytes("Odorant receptors", "Linda Buck", "x")).unwrap();
        let original = std::fs::read(&pdf).unwrap();

        let db = crate::db::open_in_memory().unwrap();
        let ix = crate::indexer::Indexer::start(db.clone());
        let fid = library::add_folder(&db.lock().unwrap(), &docs.to_string_lossy(), false, false).unwrap();
        ix.scan(fid).unwrap();
        let c = db.lock().unwrap();
        let pid = library::paper_for_path(&c, &pdf.to_string_lossy()).unwrap().unwrap();

        for i in 0..3 {
            annotations::add(&c, &NewAnnotation {
                paper_id: pid, page: 1, kind: "highlight".into(), color: ["yellow", "red", "blue"][i].into(),
                rects: vec![[50.0, 700.0, 300.0, 712.0]], text: format!("finding {i}"), comment: if i == 1 { "why?".into() } else { String::new() },
            }).unwrap();
        }
        // The root lives inside the linked folder: its copies must not be indexed.
        let root = docs.join("PaperGnome").join("Focus");
        let dir = create(&c, pid, &root).unwrap();
        assert!(root.join(IGNORE_MARKER).exists());
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let note = std::fs::read_to_string(dir.join(format!("{name}.md"))).unwrap();
        assert!(note.contains("papergnome://open?paper="));
        std::fs::write(dir.join(format!("{name}.md")), "my own words").unwrap();
        let hl = std::fs::read_to_string(dir.join(format!("{name} – highlights.md"))).unwrap();
        assert!(hl.contains("## Key findings") && hl.contains("## Questions & disagreements") && hl.contains("why?"));

        let annotated = Document::load(dir.join("paper.pdf")).unwrap();
        let page = *annotated.get_pages().get(&1).unwrap();
        assert_eq!(annotated.get_page_annotations(page).unwrap().len(), 3);
        assert_eq!(std::fs::read(&pdf).unwrap(), original, "original untouched");

        // Re-creating keeps the user's note.
        create(&c, pid, &root).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(format!("{name}.md"))).unwrap(), "my own words");
        drop(c);
        ix.scan(fid).unwrap();
        let n: i64 = db.lock().unwrap().query_row("SELECT count(*) FROM files", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "Focus copies are skipped by the indexer");
        assert_eq!(info(&db.lock().unwrap(), pid).unwrap().state, "active");
    }
}
