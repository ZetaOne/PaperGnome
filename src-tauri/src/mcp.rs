//! `papergnome mcp`: the library as an MCP server (JSON-RPC 2.0 over stdio), so AI apps the
//! user is already signed into (the Claude desktop app, Claude Code, Codex) can read and
//! organise it. `--read-only` offers only the reading tools; the in-app "Organise with AI"
//! uses that and applies the resulting plan itself after the user approves it.
//!
//! stdout carries protocol messages only; diagnostics go to stderr.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;

use rusqlite::Connection;
use serde_json::{json, Value};

use crate::db::Db;
use crate::library::{self, PaperPatch, PaperQuery, Res};

const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "PaperGnome is the user's local library of papers and books. Items have numeric ids. \
Collections are nested and named by path, like \"Neuroscience/Olfaction\". Files on disk are never moved: \
filing only records which collections an item belongs to, and hiding keeps a personal file out of the library \
(the user can restore it from \"Hidden files\"). Use library_overview first, then search_papers to page through \
items and get_papers to read details and first-page text when a title is not enough.";

// ---- tool definitions ---------------------------------------------------------------------

fn tools(read_only: bool) -> Vec<Value> {
    let mut t = vec![
        json!({
            "name": "library_overview",
            "description": "Counts (papers, books, unfiled, hidden) and every collection with its path and item count.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "search_papers",
            "description": "List library items, 100 per page by default. Filters combine. Returns id, title, authors, year, kind, venue, doi and collection paths.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "description": "Words to search in titles, authors, DOIs, abstracts"},
                "collection": {"type": "string", "description": "Only items in this collection path (or its sub-collections)"},
                "unfiled": {"type": "boolean", "description": "Only items in no collection"},
                "kind": {"type": "string", "enum": ["paper", "book"]},
                "limit": {"type": "integer", "minimum": 1, "maximum": 200},
                "offset": {"type": "integer", "minimum": 0}
            }, "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "get_papers",
            "description": "Full details for up to 25 items: metadata, abstract, file path and the start of the first pages' text.",
            "inputSchema": {"type": "object", "properties": {
                "ids": {"type": "array", "items": {"type": "integer"}, "minItems": 1, "maxItems": 25},
                "text_chars": {"type": "integer", "minimum": 0, "maximum": 4000, "description": "First-page text per item (default 800)"}
            }, "required": ["ids"], "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        }),
    ];
    if read_only {
        return t;
    }
    t.extend([
        json!({
            "name": "file_papers",
            "description": "Add items to a collection, creating the collection path (and parents) if needed. Items keep their other collections.",
            "inputSchema": {"type": "object", "properties": {
                "collection": {"type": "string", "description": "Collection path, e.g. \"Neuroscience/Olfaction\""},
                "paper_ids": {"type": "array", "items": {"type": "integer"}, "minItems": 1}
            }, "required": ["collection", "paper_ids"], "additionalProperties": false}
        }),
        json!({
            "name": "unfile_paper",
            "description": "Remove one item from one collection (the item stays in the library).",
            "inputSchema": {"type": "object", "properties": {
                "collection": {"type": "string"}, "paper_id": {"type": "integer"}
            }, "required": ["collection", "paper_id"], "additionalProperties": false}
        }),
        json!({
            "name": "create_collection",
            "description": "Create a collection path (and parents) without filing anything.",
            "inputSchema": {"type": "object", "properties": {"collection": {"type": "string"}},
                "required": ["collection"], "additionalProperties": false}
        }),
        json!({
            "name": "rename_collection",
            "description": "Rename the last part of a collection path.",
            "inputSchema": {"type": "object", "properties": {
                "collection": {"type": "string"}, "new_name": {"type": "string"}
            }, "required": ["collection", "new_name"], "additionalProperties": false}
        }),
        json!({
            "name": "update_paper",
            "description": "Fix an item's metadata (for example a file-name title). Only the fields given change.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "integer"}, "title": {"type": "string"},
                "authors": {"type": "array", "items": {"type": "string"}},
                "year": {"type": "integer"}, "kind": {"type": "string", "enum": ["paper", "book"]}
            }, "required": ["id"], "additionalProperties": false}
        }),
        json!({
            "name": "hide_paper",
            "description": "Keep a personal, non-published document (bill, form, draft, slides) out of the library. Not deleted; the user can restore it from Hidden files.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "integer"}, "reason": {"type": "string"}
            }, "required": ["id"], "additionalProperties": false},
            "annotations": {"destructiveHint": false}
        }),
    ]);
    t
}

// ---- tool implementations ------------------------------------------------------------------

fn paths_by_id(c: &Connection) -> Res<HashMap<i64, String>> {
    library::collection_paths(c)
}

pub fn collection_id(c: &Connection, path: &str) -> Res<Option<i64>> {
    let want = path.trim().trim_matches('/');
    Ok(paths_by_id(c)?.into_iter().find(|(_, p)| p == want).map(|(id, _)| id))
}

fn int(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(Value::as_i64)
}
fn string(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

pub fn overview(c: &Connection) -> Res<Value> {
    let stats = library::stats(c)?;
    let paths = paths_by_id(c)?;
    let mut cols: Vec<Value> = library::list_collections(c)?
        .into_iter()
        .map(|col| json!({"path": paths.get(&col.id).cloned().unwrap_or(col.name), "items": col.count}))
        .collect();
    cols.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(json!({
        "items": stats.items, "papers": stats.papers, "books": stats.books,
        "unfiled": stats.unfiled, "hidden_files": stats.hidden, "collections": cols
    }))
}

pub fn search(c: &Connection, a: &Value) -> Res<Value> {
    let collection_id = match string(a, "collection") {
        Some(p) => Some(collection_id(c, &p)?.ok_or_else(|| format!("No collection named \"{p}\""))?),
        None => None,
    };
    let q = PaperQuery {
        q: string(a, "query").unwrap_or_default(),
        kind: string(a, "kind"),
        collection_id,
        unfiled: a.get("unfiled").and_then(Value::as_bool).unwrap_or(false),
        sort: "title".into(),
        limit: Some(int(a, "limit").unwrap_or(100).clamp(1, 200)),
        offset: Some(int(a, "offset").unwrap_or(0).max(0)),
        ..Default::default()
    };
    let page = library::list_papers(c, &q)?;
    let paths = paths_by_id(c)?;
    let mut st = c.prepare("SELECT collection_id FROM paper_collections WHERE paper_id = ?").map_err(|e| e.to_string())?;
    let items: Vec<Value> = page
        .items
        .iter()
        .map(|p| {
            let cols: Vec<String> = st
                .query_map([p.id], |r| r.get::<_, i64>(0))
                .map(|rows| rows.flatten().filter_map(|id| paths.get(&id).cloned()).collect())
                .unwrap_or_default();
            let mut authors: Vec<String> = p.authors.iter().take(4).cloned().collect();
            if p.authors.len() > 4 {
                authors.push("et al.".into());
            }
            json!({"id": p.id, "title": p.title, "authors": authors, "year": p.year, "kind": p.kind,
                   "venue": p.venue, "doi": p.doi, "collections": cols})
        })
        .collect();
    let offset = q.offset.unwrap_or(0);
    Ok(json!({"total": page.total, "offset": offset, "returned": items.len(),
              "next_offset": if offset + (items.len() as i64) < page.total { Some(offset + items.len() as i64) } else { None },
              "items": items}))
}

pub fn get_many(c: &Connection, a: &Value) -> Res<Value> {
    let ids: Vec<i64> = a.get("ids").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if ids.is_empty() || ids.len() > 25 {
        return Err("Give 1 to 25 ids".into());
    }
    let chars = int(a, "text_chars").unwrap_or(800).clamp(0, 4000) as usize;
    let paths = paths_by_id(c)?;
    let mut out = vec![];
    for id in ids {
        match library::get_paper(c, id) {
            Ok(p) => {
                let text = if chars > 0 {
                    let stored: Option<String> =
                        c.query_row("SELECT text FROM page_text WHERE paper_id = ?", [id], |r| r.get(0)).ok();
                    stored.map(|t| t.chars().take(chars).collect()).or_else(|| {
                        p.file_path
                            .as_deref()
                            .filter(|f| !p.missing && !f.starts_with("gdrive:"))
                            .and_then(|f| crate::extract::first_page_text(Path::new(f), chars))
                    })
                } else {
                    None
                };
                let cols: Vec<String> = p.collections.clone().unwrap_or_default().iter().filter_map(|i| paths.get(i).cloned()).collect();
                out.push(json!({
                    "id": p.id, "title": p.title, "authors": p.authors, "year": p.year, "kind": p.kind,
                    "doi": p.doi, "arxiv": p.arxiv_id, "isbn": p.isbn, "venue": p.venue, "publisher": p.publisher,
                    "pages": p.pages, "abstract": p.abstract_, "file": p.file_path, "collections": cols,
                    "first_page_text": text
                }));
            }
            Err(_) => out.push(json!({"id": id, "error": "no such item"})),
        }
    }
    Ok(json!({"items": out}))
}

fn call_tool(db: &Db, name: &str, a: &Value, read_only: bool) -> Res<Value> {
    let c = db.lock().unwrap();
    let write = !matches!(name, "library_overview" | "search_papers" | "get_papers");
    if write && read_only {
        return Err(format!("{name} is not available in read-only mode"));
    }
    match name {
        "library_overview" => overview(&c),
        "search_papers" => search(&c, a),
        "get_papers" => get_many(&c, a),
        "create_collection" => {
            let p = string(a, "collection").ok_or("collection is required")?;
            let id = library::ensure_collection_path(&c, &p)?;
            Ok(json!({"created": p, "id": id}))
        }
        "file_papers" => {
            let p = string(a, "collection").ok_or("collection is required")?;
            let ids: Vec<i64> = a.get("paper_ids").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
            let col = library::ensure_collection_path(&c, &p)?;
            let n = library::add_to_collection(&c, col, &ids)?;
            Ok(json!({"collection": p, "filed": n, "already_there": ids.len() - n}))
        }
        "unfile_paper" => {
            let p = string(a, "collection").ok_or("collection is required")?;
            let col = collection_id(&c, &p)?.ok_or_else(|| format!("No collection named \"{p}\""))?;
            library::remove_from_collection(&c, col, int(a, "paper_id").ok_or("paper_id is required")?)?;
            Ok(json!({"ok": true}))
        }
        "rename_collection" => {
            let p = string(a, "collection").ok_or("collection is required")?;
            let col = collection_id(&c, &p)?.ok_or_else(|| format!("No collection named \"{p}\""))?;
            library::rename_collection(&c, col, &string(a, "new_name").ok_or("new_name is required")?)?;
            Ok(json!({"ok": true}))
        }
        "update_paper" => {
            let id = int(a, "id").ok_or("id is required")?;
            let patch = PaperPatch {
                title: string(a, "title"),
                authors: a.get("authors").and_then(Value::as_array).map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
                year: int(a, "year"),
                kind: string(a, "kind"),
                ..Default::default()
            };
            let p = library::patch_paper(&c, id, &patch)?;
            Ok(json!({"id": p.id, "title": p.title, "authors": p.authors, "year": p.year, "kind": p.kind}))
        }
        "hide_paper" => {
            let id = int(a, "id").ok_or("id is required")?;
            let n = library::hide_paper(&c, id)?;
            Ok(json!({"hidden_items": n}))
        }
        other => Err(format!("Unknown tool {other}")),
    }
}

// ---- JSON-RPC loop -------------------------------------------------------------------------

fn handle(db: &Db, msg: &Value, read_only: bool) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    id.as_ref()?; // notifications get no reply
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = if PROTOCOL_VERSIONS.contains(&asked) { asked } else { PROTOCOL_VERSIONS[0] };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "papergnome", "title": "PaperGnome", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools(read_only)})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match call_tool(db, name, &args, read_only) {
                Ok(v) => json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        "resources/list" => Ok(json!({"resources": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
    })
}

pub fn serve(db: Db, read_only: bool) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(&db, m, read_only)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => handle(&db, &msg, read_only),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("Parse error: {e}")}})),
        };
        if let Some(r) = reply {
            writeln!(stdout, "{r}").map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_and_tools() {
        let db = crate::db::open_in_memory().unwrap();
        {
            let c = db.lock().unwrap();
            c.execute("INSERT INTO papers(title, authors, year) VALUES ('Odor coding in the bulb', '[\"A B\"]', 2001)", []).unwrap();
            c.execute("INSERT INTO papers(title, kind) VALUES ('Bank statement', 'paper')", []).unwrap();
        }
        let init = handle(&db, &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), false).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(handle(&db, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), false).is_none());

        let ro = handle(&db, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), true).unwrap();
        assert_eq!(ro["result"]["tools"].as_array().unwrap().len(), 3);
        let rw = handle(&db, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), false).unwrap();
        assert!(rw["result"]["tools"].as_array().unwrap().len() > 3);

        let call = |name: &str, args: Value, ro: bool| {
            handle(&db, &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": name, "arguments": args}}), ro).unwrap()["result"].clone()
        };
        let r = call("file_papers", json!({"collection": "Neuro/Olfaction", "paper_ids": [1]}), true);
        assert_eq!(r["isError"], true, "writes refused when read-only");
        let r = call("file_papers", json!({"collection": "Neuro/Olfaction", "paper_ids": [1]}), false);
        assert_eq!(r["structuredContent"]["filed"], 1);
        let r = call("search_papers", json!({"unfiled": true}), true);
        assert_eq!(r["structuredContent"]["total"], 1);
        let r = call("search_papers", json!({"collection": "Neuro"}), true);
        assert_eq!(r["structuredContent"]["items"][0]["collections"][0], "Neuro/Olfaction");
        let r = call("library_overview", json!({}), true);
        assert_eq!(r["structuredContent"]["unfiled"], 1);
        let r = call("get_papers", json!({"ids": [1, 99]}), true);
        assert_eq!(r["structuredContent"]["items"][1]["error"], "no such item");
        let bad = handle(&db, &json!({"jsonrpc": "2.0", "id": 4, "method": "nope"}), false).unwrap();
        assert_eq!(bad["error"]["code"], -32601);
    }
}
