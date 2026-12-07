//! Reference tree: what a paper cites and who cites it, from OpenAlex (Crossref as a backup),
//! with open-access PDF links from OpenAlex's Unpaywall data. Free, no account needed.
//!
//! Downloads go into the PaperGnome library folder under `References/<Author Year – Title>/`, so
//! they are indexed like any other item and filed into the collection "References › <paper>".
//! For papers in Focus, one small Markdown note per reference is written to
//! `references/cited/` and `references/citing/` so they show up in Obsidian.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

use crate::focus;
use crate::library::{self, Paper, PaperPatch, Res};

const UA: &str = "PaperGnome/0.2 (local paper organiser; https://github.com/ZetaOne/PaperGnome)";
const OPENALEX: &str = "https://api.openalex.org";
const SELECT: &str = "id,doi,display_name,publication_year,authorships,primary_location,open_access,best_oa_location,locations";
/// How many citing papers to keep (most cited first).
const CITING_LIMIT: usize = 50;
const MAX_PDF: u64 = 150 * 1024 * 1024;

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent(UA)
        .build()
        .into()
}

pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn get_json(agent: &ureq::Agent, url: &str) -> Res<Value> {
    agent
        .get(url)
        .call()
        .map_err(|x| match x {
            ureq::Error::StatusCode(404) => "Not found in OpenAlex".to_string(),
            other => format!("Network error: {other}"),
        })?
        .body_mut()
        .read_json::<Value>()
        .map_err(|x| x.to_string())
}

// ---- data -----------------------------------------------------------------------------

#[derive(Debug, Serialize, Clone, Default)]
pub struct Ref {
    pub id: i64,
    pub direction: String,
    pub position: i64,
    pub openalex_id: Option<String>,
    pub doi: Option<String>,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<i64>,
    pub venue: Option<String>,
    pub is_oa: bool,
    pub pdf_url: Option<String>,
    pub landing_url: Option<String>,
    /// none | downloaded | failed
    pub status: String,
    pub file_path: Option<String>,
    /// Set when this reference is already an item in the library (matched by DOI).
    pub library_id: Option<i64>,
}

#[derive(Debug, Serialize, Default)]
pub struct RefTree {
    pub fetched_at: Option<String>,
    pub openalex_id: Option<String>,
    pub doi: Option<String>,
    pub citing_total: i64,
    pub cited: Vec<Ref>,
    pub citing: Vec<Ref>,
}

fn strip_doi(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("https://doi.org/").or_else(|| s.strip_prefix("http://doi.org/")).unwrap_or(s);
    s.to_lowercase()
}

fn short_id(s: &str) -> String {
    s.rsplit('/').next().unwrap_or(s).to_string()
}

fn work_to_ref(w: &Value) -> Ref {
    let s = |v: &Value| v.as_str().map(str::to_string).filter(|x| !x.is_empty());
    let pdf = s(&w["best_oa_location"]["pdf_url"]).or_else(|| {
        w["locations"].as_array()?.iter().find_map(|l| s(&l["pdf_url"]))
    });
    let doi = s(&w["doi"]).map(|d| strip_doi(&d));
    Ref {
        openalex_id: s(&w["id"]).map(|x| short_id(&x)),
        title: s(&w["display_name"]),
        authors: w["authorships"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| s(&x["author"]["display_name"])).collect())
            .unwrap_or_default(),
        year: w["publication_year"].as_i64(),
        venue: s(&w["primary_location"]["source"]["display_name"]),
        is_oa: w["open_access"]["is_oa"].as_bool().unwrap_or(false) && pdf.is_some(),
        landing_url: s(&w["best_oa_location"]["landing_page_url"])
            .or_else(|| doi.as_ref().map(|d| format!("https://doi.org/{d}"))),
        pdf_url: pdf,
        doi,
        status: "none".into(),
        ..Default::default()
    }
}

// ---- fetching -------------------------------------------------------------------------

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_string)
        .collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    let (wa, wb) = (words(a), words(b));
    if wa.is_empty() || wb.is_empty() {
        return 0.0;
    }
    let inter = wa.iter().filter(|w| wb.contains(w)).count() as f64;
    inter / (wa.len().max(wb.len()) as f64)
}

/// Find the paper in OpenAlex by DOI, arXiv id, or (carefully) by title.
pub fn find_work(agent: &ureq::Agent, p: &Paper) -> Res<Value> {
    let doi = p.doi.clone().or_else(|| p.arxiv_id.as_ref().map(|a| format!("10.48550/arXiv.{a}")));
    if let Some(d) = doi {
        return get_json(agent, &format!("{OPENALEX}/works/https://doi.org/{}", strip_doi(&d)));
    }
    let title = p.title.as_deref().filter(|t| t.len() > 10).ok_or("This item has no DOI and too short a title to look up")?;
    let res = get_json(agent, &format!("{OPENALEX}/works?search={}&per-page=10", enc(title)))?;
    // OpenAlex often has duplicate records for old papers; among good title matches prefer the
    // one with a DOI and the most citations (that is the record with the reference list).
    let best = res["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| {
            let mut score = similarity(title, w["display_name"].as_str().unwrap_or(""));
            if let (Some(y), Some(wy)) = (p.year, w["publication_year"].as_i64()) {
                if (y - wy).abs() > 1 {
                    score -= 0.3;
                }
            }
            score >= 0.8
        })
        .max_by_key(|w| (w["doi"].is_string(), w["referenced_works_count"].as_i64().unwrap_or(0) > 0, w["cited_by_count"].as_i64().unwrap_or(0)));
    match best {
        Some(w) => Ok(w.clone()),
        None => Err("Couldn't find this paper online by its title. Add its DOI (edit the item) and try again.".into()),
    }
}

fn batch_works(agent: &ureq::Agent, filter_key: &str, ids: &[String]) -> Res<Vec<Value>> {
    let mut out = vec![];
    for chunk in ids.chunks(50) {
        let url = format!(
            "{OPENALEX}/works?filter={filter_key}:{}&per-page=50&select={SELECT}",
            enc(&chunk.join("|"))
        );
        let res = get_json(agent, &url)?;
        out.extend(res["results"].as_array().cloned().unwrap_or_default());
    }
    Ok(out)
}

/// Download the reference list and citing papers, replace what is stored, and return the tree.
pub fn fetch(db: &crate::db::Db, paper_id: i64) -> Res<RefTree> {
    let paper = library::get_paper(&db.lock().unwrap(), paper_id)?;
    let agent = agent();
    let work = find_work(&agent, &paper)?;
    let wid = work["id"].as_str().map(short_id).ok_or("OpenAlex returned no id")?;
    let doi = work["doi"].as_str().map(strip_doi);

    // Cited (the reference list), in the paper's order where OpenAlex has it.
    let ids: Vec<String> = work["referenced_works"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(short_id)).collect())
        .unwrap_or_default();
    let mut cited: Vec<Ref> = vec![];
    if !ids.is_empty() {
        let mut by_id: HashMap<String, Ref> =
            batch_works(&agent, "openalex_id", &ids)?.iter().map(work_to_ref).filter_map(|r| Some((r.openalex_id.clone()?, r))).collect();
        cited = ids.iter().filter_map(|i| by_id.remove(i)).collect();
    } else if let Some(d) = &doi {
        cited = crossref_refs(&agent, d)?;
    }

    // Citing: most-cited first.
    let res = get_json(
        &agent,
        &format!("{OPENALEX}/works?filter=cites:{wid}&sort=cited_by_count:desc&per-page={CITING_LIMIT}&select={SELECT}"),
    )?;
    let citing_total = res["meta"]["count"].as_i64().unwrap_or(0);
    let citing: Vec<Ref> = res["results"].as_array().into_iter().flatten().map(work_to_ref).collect();

    let c = db.lock().unwrap();
    // Keep download state for references we already had.
    let old: HashMap<String, (String, Option<String>)> = {
        let mut st = c.prepare("SELECT coalesce(doi, openalex_id, title), status, file_path FROM refs WHERE paper_id = ?").map_err(e)?;
        st.query_map([paper_id], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), (r.get(1)?, r.get(2)?))))
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?
    };
    c.execute("DELETE FROM refs WHERE paper_id = ?", [paper_id]).map_err(e)?;
    for (dir, list) in [("cited", &cited), ("citing", &citing)] {
        for (i, r) in list.iter().enumerate() {
            let key = r.doi.clone().or(r.openalex_id.clone()).or(r.title.clone()).unwrap_or_default();
            let (status, file) = old.get(&key).cloned().unwrap_or(("none".into(), None));
            c.execute(
                "INSERT INTO refs(paper_id, direction, position, openalex_id, doi, title, authors, year, venue, is_oa, pdf_url, landing_url, status, file_path)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    paper_id, dir, i as i64, r.openalex_id, r.doi, r.title,
                    serde_json::to_string(&r.authors).unwrap_or_else(|_| "[]".into()),
                    r.year, r.venue, r.is_oa, r.pdf_url, r.landing_url, status, file
                ],
            )
            .map_err(e)?;
        }
    }
    c.execute(
        "INSERT INTO ref_meta(paper_id, openalex_id, doi, citing_total, fetched_at) VALUES (?1, ?2, ?3, ?4, datetime('now'))
         ON CONFLICT(paper_id) DO UPDATE SET openalex_id = ?2, doi = ?3, citing_total = ?4, fetched_at = datetime('now')",
        params![paper_id, wid, doi, citing_total],
    )
    .map_err(e)?;
    // Fill in a DOI we discovered by title (ignored if another item already has it).
    if paper.doi.is_none() {
        if let Some(d) = &doi {
            let _ = c.execute("UPDATE papers SET doi = ? WHERE id = ? AND doi IS NULL", params![d, paper_id]);
        }
    }
    let tree = list(&c, paper_id)?;
    write_focus_notes(&c, paper_id, &tree)?;
    Ok(tree)
}

/// Crossref backup when OpenAlex has no reference list: DOIs are looked up in OpenAlex for
/// details and open-access links; references without a DOI are kept as plain text.
fn crossref_refs(agent: &ureq::Agent, doi: &str) -> Res<Vec<Ref>> {
    let res = match get_json(agent, &format!("https://api.crossref.org/works/{}", enc(doi))) {
        Ok(r) => r,
        Err(_) => return Ok(vec![]),
    };
    let items = res["message"]["reference"].as_array().cloned().unwrap_or_default();
    let dois: Vec<String> = items.iter().filter_map(|r| r["DOI"].as_str().map(strip_doi)).collect();
    let mut by_doi: HashMap<String, Ref> = batch_works(agent, "doi", &dois)?
        .iter()
        .map(work_to_ref)
        .filter_map(|r| Some((r.doi.clone()?, r)))
        .collect();
    Ok(items
        .iter()
        .map(|it| {
            if let Some(r) = it["DOI"].as_str().map(strip_doi).and_then(|d| by_doi.remove(&d)) {
                return r;
            }
            let d = it["DOI"].as_str().map(strip_doi);
            Ref {
                title: it["article-title"].as_str().or(it["unstructured"].as_str()).map(str::to_string),
                authors: it["author"].as_str().map(|a| vec![a.to_string()]).unwrap_or_default(),
                year: it["year"].as_str().and_then(|y| y.get(..4)?.parse().ok()),
                venue: it["journal-title"].as_str().map(str::to_string),
                landing_url: d.as_ref().map(|d| format!("https://doi.org/{d}")),
                doi: d,
                status: "none".into(),
                ..Default::default()
            }
        })
        .collect())
}

// ---- stored tree ------------------------------------------------------------------------

pub fn list(c: &Connection, paper_id: i64) -> Res<RefTree> {
    let meta: Option<(Option<String>, Option<String>, i64, String)> = c
        .query_row(
            "SELECT openalex_id, doi, citing_total, fetched_at FROM ref_meta WHERE paper_id = ?",
            [paper_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(e)?;
    let mut tree = RefTree::default();
    if let Some((oa, doi, total, at)) = meta {
        tree.openalex_id = oa;
        tree.doi = doi;
        tree.citing_total = total;
        tree.fetched_at = Some(at);
    }
    let mut st = c
        .prepare(
            "SELECT r.id, r.direction, r.position, r.openalex_id, r.doi, r.title, r.authors, r.year, r.venue, r.is_oa,
                    r.pdf_url, r.landing_url, r.status, r.file_path,
                    (SELECT p.id FROM papers p WHERE r.doi IS NOT NULL AND lower(p.doi) = r.doi AND p.id <> r.paper_id)
             FROM refs r WHERE r.paper_id = ? ORDER BY r.direction, r.position",
        )
        .map_err(e)?;
    let rows = st
        .query_map([paper_id], |r| {
            let authors: String = r.get(6)?;
            Ok(Ref {
                id: r.get(0)?,
                direction: r.get(1)?,
                position: r.get(2)?,
                openalex_id: r.get(3)?,
                doi: r.get(4)?,
                title: r.get(5)?,
                authors: serde_json::from_str(&authors).unwrap_or_default(),
                year: r.get(7)?,
                venue: r.get(8)?,
                is_oa: r.get::<_, i64>(9)? != 0,
                pdf_url: r.get(10)?,
                landing_url: r.get(11)?,
                status: r.get(12)?,
                file_path: r.get(13)?,
                library_id: r.get(14)?,
            })
        })
        .map_err(e)?;
    for r in rows {
        let mut r = r.map_err(e)?;
        // A downloaded file that has since been indexed counts as "in library".
        if r.library_id.is_none() {
            if let Some(f) = &r.file_path {
                r.library_id = library::paper_for_path(c, f)?;
            }
        }
        if r.direction == "cited" { tree.cited.push(r) } else { tree.citing.push(r) }
    }
    Ok(tree)
}

// ---- downloading ------------------------------------------------------------------------

#[derive(Debug, Serialize, Clone, Default)]
pub struct JobStatus {
    pub running: bool,
    pub paper_id: Option<i64>,
    pub total: usize,
    pub done: usize,
    pub ok: usize,
    pub failed: usize,
    pub current: Option<String>,
}

pub static JOB: Mutex<Option<JobStatus>> = Mutex::new(None);

pub fn job_status() -> JobStatus {
    JOB.lock().unwrap().clone().unwrap_or_default()
}

fn ref_label(r: &Ref) -> String {
    let p = Paper {
        title: r.title.clone(),
        authors: r.authors.clone(),
        year: r.year,
        ..library::blank_paper()
    };
    focus::folder_name(&p)
}

/// Fetch one PDF. Rejects HTML landing pages so a "download" is always a real PDF.
pub fn download_pdf(agent: &ureq::Agent, url: &str, dest: &Path) -> Res<()> {
    let mut resp = agent.get(url).header("Accept", "application/pdf,*/*;q=0.8").call().map_err(|x| x.to_string())?;
    let bytes = resp.body_mut().with_config().limit(MAX_PDF).read_to_vec().map_err(|x| x.to_string())?;
    if !bytes.starts_with(b"%PDF") {
        return Err("the link gave a web page, not a PDF".into());
    }
    let tmp = dest.with_extension("pdf.part");
    std::fs::write(&tmp, &bytes).map_err(|x| x.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|x| x.to_string())
}

/// Download the given open-access references (blocking; run on a worker thread).
pub fn download(db: &crate::db::Db, indexer: &crate::indexer::Indexer, paper_id: i64, ids: &[i64]) -> Res<()> {
    let (paper, managed, refs) = {
        let c = db.lock().unwrap();
        let tree = list(&c, paper_id)?;
        let refs: Vec<Ref> = tree
            .cited
            .into_iter()
            .chain(tree.citing)
            .filter(|r| ids.contains(&r.id) && r.pdf_url.is_some() && r.library_id.is_none())
            .collect();
        (library::get_paper(&c, paper_id)?, library::managed_folder(&c)?.ok_or("Library folder is not set up")?, refs)
    };
    let name = focus::folder_name(&paper);
    let dir = PathBuf::from(&managed.1).join("References").join(&name);
    std::fs::create_dir_all(&dir).map_err(|x| x.to_string())?;
    *JOB.lock().unwrap() = Some(JobStatus { running: true, paper_id: Some(paper_id), total: refs.len(), ..Default::default() });
    let agent = agent();
    let mut saved: Vec<(Ref, String)> = vec![];
    for r in &refs {
        if let Some(j) = JOB.lock().unwrap().as_mut() {
            j.current = r.title.clone();
        }
        let file = library::unique_path(&dir, &format!("{}.pdf", ref_label(r)));
        let result = download_pdf(&agent, r.pdf_url.as_deref().unwrap_or_default(), &file);
        let c = db.lock().unwrap();
        match &result {
            Ok(()) => {
                c.execute("UPDATE refs SET status = 'downloaded', file_path = ? WHERE id = ?", params![file.to_string_lossy(), r.id]).map_err(e)?;
                saved.push((r.clone(), file.to_string_lossy().to_string()));
            }
            Err(err) => {
                eprintln!("[refs] {}: {err}", r.pdf_url.as_deref().unwrap_or(""));
                c.execute("UPDATE refs SET status = 'failed' WHERE id = ?", [r.id]).map_err(e)?;
            }
        }
        if let Some(j) = JOB.lock().unwrap().as_mut() {
            j.done += 1;
            if result.is_ok() { j.ok += 1 } else { j.failed += 1 }
        }
    }
    // Index the new files now, then give them the metadata we already know and file them.
    if !saved.is_empty() {
        indexer.scan(managed.0)?;
        let c = db.lock().unwrap();
        let col = library::ensure_collection_path(&c, &format!("References/{name}"))?;
        for (r, path) in &saved {
            if let Some(pid) = library::paper_for_path(&c, path)? {
                let patch = PaperPatch { title: r.title.clone(), authors: Some(r.authors.clone()).filter(|a| !a.is_empty()), year: r.year, ..Default::default() };
                library::patch_paper(&c, pid, &patch)?;
                if let Some(d) = &r.doi {
                    let _ = c.execute("UPDATE papers SET doi = ? WHERE id = ? AND doi IS NULL", params![d, pid]);
                }
                library::add_to_collection(&c, col, &[pid])?;
            }
        }
        let tree = list(&c, paper_id)?;
        write_focus_notes(&c, paper_id, &tree)?;
    }
    if let Some(j) = JOB.lock().unwrap().as_mut() {
        j.running = false;
        j.current = None;
    }
    Ok(())
}

// ---- Focus notes ------------------------------------------------------------------------

const MARK: &str = "papergnome-ref: true";

/// One note per reference in `references/cited` and `references/citing`, plus an index.
/// Only notes PaperGnome wrote (they carry `papergnome-ref: true`) are replaced.
pub fn write_focus_notes(c: &Connection, paper_id: i64, tree: &RefTree) -> Res<()> {
    let info = focus::info(c, paper_id)?;
    let (Some(dir), "active") = (info.dir, info.state.as_str()) else { return Ok(()) };
    let base = PathBuf::from(dir).join("references");
    let mut index = String::from("<!-- Written by PaperGnome. -->\n\n# References\n\n");
    for (sub, list, heading) in [("cited", &tree.cited, "Cited by this paper"), ("citing", &tree.citing, "Papers citing this one")] {
        let d = base.join(sub);
        std::fs::create_dir_all(&d).map_err(|x| x.to_string())?;
        for f in std::fs::read_dir(&d).map_err(|x| x.to_string())?.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|x| x == "md")
                && std::fs::read_to_string(&p).map(|s| s.contains(MARK)).unwrap_or(false)
            {
                let _ = std::fs::remove_file(&p);
            }
        }
        let oa = list.iter().filter(|r| r.is_oa).count();
        let _ = writeln!(index, "## {heading} ({}, {oa} open access)\n", list.len());
        let mut used: HashMap<String, usize> = HashMap::new();
        for r in list.iter() {
            let mut name = ref_label(r);
            let n = used.entry(name.clone()).or_insert(0);
            *n += 1;
            if *n > 1 {
                name = format!("{name} ({n})");
            }
            let _ = std::fs::write(d.join(format!("{name}.md")), ref_note(r));
            let badge = if r.library_id.is_some() { " 📗" } else if r.is_oa { " 🔓" } else { "" };
            let _ = writeln!(index, "- [[{sub}/{name}|{name}]]{badge}");
        }
        index.push('\n');
    }
    index.push_str("📗 in your library · 🔓 free to download\n");
    std::fs::write(base.join("References.md"), index).map_err(|x| x.to_string())
}

fn yaml(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn ref_note(r: &Ref) -> String {
    let mut s = String::from("---\n");
    let _ = writeln!(s, "{MARK}");
    let _ = writeln!(s, "title: {}", yaml(r.title.as_deref().unwrap_or("Untitled")));
    if !r.authors.is_empty() {
        let _ = writeln!(s, "authors: [{}]", r.authors.iter().take(20).map(|a| yaml(a)).collect::<Vec<_>>().join(", "));
    }
    if let Some(y) = r.year {
        let _ = writeln!(s, "year: {y}");
    }
    if let Some(d) = &r.doi {
        let _ = writeln!(s, "doi: {}", yaml(d));
    }
    let _ = writeln!(s, "open_access: {}", r.is_oa);
    let _ = writeln!(s, "tags: [reference]\n---\n");
    let _ = writeln!(s, "# {}\n", r.title.as_deref().unwrap_or("Untitled"));
    let mut line = vec![];
    if !r.authors.is_empty() {
        let mut a = r.authors.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
        if r.authors.len() > 6 {
            a.push_str(" et al.");
        }
        line.push(a);
    }
    if let Some(y) = r.year {
        line.push(y.to_string());
    }
    if let Some(v) = &r.venue {
        line.push(format!("*{v}*"));
    }
    let _ = writeln!(s, "{}\n", line.join(" · "));
    if let Some(id) = r.library_id {
        let _ = writeln!(s, "- 📗 In your library: [open in PaperGnome]({})", focus::deep_link(id, None));
    }
    if let Some(d) = &r.doi {
        let _ = writeln!(s, "- DOI: [{d}](https://doi.org/{d})");
    }
    if let Some(u) = &r.pdf_url {
        let _ = writeln!(s, "- 🔓 Free PDF: <{u}>");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openalex_work() {
        let w: Value = serde_json::json!({
            "id": "https://openalex.org/W2045", "doi": "https://doi.org/10.1016/0092-8674(91)90418-X",
            "display_name": "A novel multigene family", "publication_year": 1991,
            "authorships": [{"author": {"display_name": "Linda B. Buck"}}, {"author": {"display_name": "Richard Axel"}}],
            "primary_location": {"source": {"display_name": "Cell"}},
            "open_access": {"is_oa": true}, "best_oa_location": {"pdf_url": "https://x.org/a.pdf", "landing_page_url": "https://x.org/a"},
        });
        let r = work_to_ref(&w);
        assert_eq!(r.openalex_id.as_deref(), Some("W2045"));
        assert_eq!(r.doi.as_deref(), Some("10.1016/0092-8674(91)90418-x"));
        assert!(r.is_oa);
        assert_eq!(r.venue.as_deref(), Some("Cell"));
        assert_eq!(ref_label(&r), "Buck & Axel 1991 – A novel multigene family");
        // OA flag without a PDF link is not downloadable.
        let mut w2 = w.clone();
        w2["best_oa_location"] = Value::Null;
        assert!(!work_to_ref(&w2).is_oa);
    }

    /// Live check against OpenAlex: `cargo test live_fetch -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_fetch() {
        let db = crate::db::open_in_memory().unwrap();
        let pid = {
            let c = db.lock().unwrap();
            c.execute("INSERT INTO papers(title, doi, year) VALUES ('Simple model of spiking neurons', '10.1109/tnn.2003.820440', 2003)", []).unwrap();
            c.last_insert_rowid()
        };
        let t = fetch(&db, pid).unwrap();
        let oa = t.cited.iter().filter(|r| r.is_oa).count();
        println!("cited {} ({oa} OA), citing {} of {}", t.cited.len(), t.citing.len(), t.citing_total);
        assert!(!t.cited.is_empty() && !t.citing.is_empty());
        let r = t.cited.iter().chain(&t.citing).find(|r| r.is_oa).expect("some OA");
        let tmp = tempfile::tempdir().unwrap();
        match download_pdf(&agent(), r.pdf_url.as_ref().unwrap(), &tmp.path().join("x.pdf")) {
            Ok(()) => println!("downloaded {:?}", r.title),
            Err(e) => println!("download failed (publisher may block bots): {e}"),
        }
        // Title-only lookup.
        let c = db.lock().unwrap();
        c.execute("INSERT INTO papers(title, year) VALUES ('Neural networks and physical systems with emergent collective computational abilities', 1982)", []).unwrap();
        let p = library::get_paper(&c, c.last_insert_rowid()).unwrap();
        drop(c);
        let w = find_work(&agent(), &p).unwrap();
        println!("title match: {} {}", w["display_name"], w["doi"]);
    }

    #[test]
    fn title_matching() {
        assert!(similarity("Simple model of spiking neurons", "Simple Model of Spiking Neurons") > 0.99);
        assert!(similarity("Simple model of spiking neurons", "Spiking neuron models: a review") < 0.8);
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn focus_notes_keep_user_files() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::open_in_memory().unwrap();
        let c = db.lock().unwrap();
        c.execute("INSERT INTO papers(title, authors, year) VALUES ('Root paper', '[\"Ann Lee\"]', 2020)", []).unwrap();
        let pid = c.last_insert_rowid();
        let dir = focus::create(&c, pid, tmp.path()).unwrap();
        let mine = dir.join("references/cited/my own.md");
        std::fs::write(&mine, "mine").unwrap();
        let r = Ref { title: Some("A cited work".into()), authors: vec!["Bo Kim".into()], year: Some(2001), doi: Some("10.1/x".into()), is_oa: true, pdf_url: Some("https://x/y.pdf".into()), status: "none".into(), direction: "cited".into(), ..Default::default() };
        let tree = RefTree { cited: vec![r.clone(), r], ..Default::default() };
        write_focus_notes(&c, pid, &tree).unwrap();
        write_focus_notes(&c, pid, &tree).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.join("references/cited")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(mine.exists());
        let idx = std::fs::read_to_string(dir.join("references/References.md")).unwrap();
        assert!(idx.contains("(2, 2 open access)"));
    }
}
