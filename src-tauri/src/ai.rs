//! "Organise with AI": PaperGnome never holds an AI login itself. It works through apps the
//! user is already signed into:
//!
//! * **Connect** writes PaperGnome's MCP server (`papergnome mcp`) into the config of the
//!   Claude desktop app, Claude Code or Codex, so the user can ask them to organise the library.
//! * **Organise** runs the Claude Code or Codex command-line tool headless with a *read-only*
//!   PaperGnome server and no other tools. It answers with a JSON plan, which the app shows
//!   for review and applies itself, so nothing changes without the user's approval.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::Db;
use crate::library::{self, PaperPatch, Res};

// ---- finding things -------------------------------------------------------------------------

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// The command other apps should run to start PaperGnome's server.
pub fn self_exe() -> String {
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        return appimage.to_string_lossy().to_string();
    }
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "papergnome".into())
}

/// Look for a command-line tool on PATH and in the usual per-user install folders
/// (apps started from a desktop menu often get a shorter PATH than a terminal).
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let h = home();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for extra in [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".cargo/bin", ".volta/bin", "bin", ".local/share/pnpm"] {
        dirs.push(h.join(extra));
    }
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"].map(PathBuf::from));
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

fn claude_desktop_config() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Claude/claude_desktop_config.json")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home).join("Claude/claude_desktop_config.json")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config"))
            .join("Claude/claude_desktop_config.json")
    }
}

fn codex_config() -> PathBuf {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("config.toml")
}

// ---- status & connections ------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Target {
    pub id: &'static str,
    pub name: &'static str,
    /// The app or tool is present on this computer.
    pub available: bool,
    /// PaperGnome is in its list of connectors.
    pub connected: bool,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct AiStatus {
    pub targets: Vec<Target>,
    /// Engines that can run "Organise with AI" here.
    pub engines: Vec<&'static str>,
    pub command: String,
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}))
}

fn claude_code_connected() -> bool {
    // User-scope MCP servers live in ~/.claude.json.
    read_json(&home().join(".claude.json"))["mcpServers"].get("papergnome").is_some()
}

fn codex_connected() -> bool {
    std::fs::read_to_string(codex_config()).map(|s| s.lines().any(|l| l.trim() == "[mcp_servers.papergnome]")).unwrap_or(false)
}

pub fn status() -> AiStatus {
    let desktop_cfg = claude_desktop_config();
    let desktop_available = desktop_cfg.parent().is_some_and(Path::exists);
    let claude = find_tool("claude");
    let codex = find_tool("codex");
    let targets = vec![
        Target {
            id: "claude_desktop",
            name: "Claude desktop app",
            available: desktop_available,
            connected: read_json(&desktop_cfg)["mcpServers"].get("papergnome").is_some(),
            detail: desktop_cfg.to_string_lossy().to_string(),
        },
        Target {
            id: "claude_code",
            name: "Claude Code",
            available: claude.is_some(),
            connected: claude.is_some() && claude_code_connected(),
            detail: claude.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        },
        Target {
            id: "codex",
            name: "Codex (ChatGPT)",
            available: codex.is_some() || codex_config().parent().is_some_and(Path::exists),
            connected: codex_connected(),
            detail: codex_config().to_string_lossy().to_string(),
        },
    ];
    let mut engines = vec![];
    if claude.is_some() {
        engines.push("claude");
    }
    if codex.is_some() {
        engines.push("codex");
    }
    AiStatus { targets, engines, command: self_exe() }
}

fn write_with_backup(path: &Path, text: &str) -> Res<()> {
    if path.exists() {
        let bak = path.with_extension(format!(
            "{}.before-papergnome",
            path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()
        ));
        if !bak.exists() {
            std::fs::copy(path, &bak).map_err(|e| e.to_string())?;
        }
    } else if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn run_ok(cmd: &mut Command) -> Res<String> {
    let out = cmd.output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(text) } else { Err(text.trim().to_string()) }
}

/// Add (or with `on = false`, remove) PaperGnome as a connector in another app.
pub fn connect(target: &str, on: bool) -> Res<()> {
    let exe = self_exe();
    match target {
        "claude_desktop" => {
            let path = claude_desktop_config();
            let mut cfg = read_json(&path);
            if !cfg.is_object() {
                return Err(format!("{} is not a JSON object; edit it by hand", path.display()));
            }
            let servers = cfg.as_object_mut().unwrap().entry("mcpServers").or_insert_with(|| json!({}));
            let servers = servers.as_object_mut().ok_or("mcpServers in the Claude config is not an object")?;
            if on {
                servers.insert("papergnome".into(), json!({"command": exe, "args": ["mcp"]}));
            } else {
                servers.remove("papergnome");
            }
            write_with_backup(&path, &serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?)
        }
        "claude_code" => {
            let claude = find_tool("claude").ok_or("Claude Code (the `claude` command) isn't installed")?;
            if on {
                let _ = run_ok(Command::new(&claude).args(["mcp", "remove", "--scope", "user", "papergnome"]));
                run_ok(Command::new(&claude).args(["mcp", "add", "--scope", "user", "papergnome", "--"]).arg(&exe).arg("mcp")).map(|_| ())
            } else {
                run_ok(Command::new(&claude).args(["mcp", "remove", "--scope", "user", "papergnome"])).map(|_| ())
            }
        }
        "codex" => {
            let path = codex_config();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let mut kept = String::new();
            let mut skipping = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') {
                    skipping = t == "[mcp_servers.papergnome]" || t.starts_with("[mcp_servers.papergnome.");
                }
                if !skipping {
                    kept.push_str(line);
                    kept.push('\n');
                }
            }
            if on {
                if !kept.ends_with("\n\n") && !kept.is_empty() {
                    kept.push('\n');
                }
                let quoted = serde_json::to_string(&exe).unwrap(); // TOML basic strings use the same escapes
                kept.push_str(&format!("[mcp_servers.papergnome]\ncommand = {quoted}\nargs = [\"mcp\"]\n"));
            }
            write_with_backup(&path, &kept)
        }
        _ => Err(format!("Unknown app {target}")),
    }
}

// ---- plans -----------------------------------------------------------------------------------

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct PlanCollection {
    pub path: String,
    #[serde(default)]
    pub paper_ids: Vec<i64>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct PlanHide {
    pub id: i64,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct PlanUpdate {
    pub id: i64,
    pub title: Option<String>,
    pub authors: Option<Vec<String>>,
    pub year: Option<i64>,
    pub kind: Option<String>,
}

/// What the AI proposes. The app may trim it (the user unticks items) before applying.
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct AiPlan {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub collections: Vec<PlanCollection>,
    #[serde(default)]
    pub hide: Vec<PlanHide>,
    #[serde(default)]
    pub updates: Vec<PlanUpdate>,
}

#[derive(Debug, Serialize, Clone)]
pub struct PreviewPaper {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
}

#[derive(Debug, Serialize, Clone)]
pub struct PreviewCollection {
    pub path: String,
    pub exists: bool,
    pub papers: Vec<PreviewPaper>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Preview {
    pub plan: AiPlan,
    pub collections: Vec<PreviewCollection>,
    pub hide: Vec<(PreviewPaper, String)>,
    pub updates: Vec<(PreviewPaper, PlanUpdate)>,
    /// Ids the AI mentioned that are not in the library (dropped).
    pub unknown_ids: Vec<i64>,
}

/// The JSON object in an AI reply: a ```json fence if there is one, else the outermost braces.
pub fn extract_json(text: &str) -> Option<Value> {
    if let Some(start) = text.find("```json") {
        let rest = &text[start + 7..];
        if let Some(end) = rest.find("```") {
            if let Ok(v) = serde_json::from_str(rest[..end].trim()) {
                return Some(v);
            }
        }
    }
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str(&text[a..=b]).ok()
}

fn clean_path(p: &str) -> String {
    p.split('/').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")
}

/// Check the plan against the library: drop unknown ids and empty entries, attach titles.
pub fn preview(c: &Connection, mut plan: AiPlan) -> Res<Preview> {
    let mut titles: HashMap<i64, PreviewPaper> = HashMap::new();
    let mut unknown: HashSet<i64> = HashSet::new();
    let mut lookup = |id: i64| -> Option<PreviewPaper> {
        if let Some(p) = titles.get(&id) {
            return Some(p.clone());
        }
        match library::get_paper(c, id) {
            Ok(p) => {
                let pp = PreviewPaper { id, title: p.title.unwrap_or_else(|| "Untitled".into()), year: p.year };
                titles.insert(id, pp.clone());
                Some(pp)
            }
            Err(_) => {
                unknown.insert(id);
                None
            }
        }
    };
    let existing: HashSet<String> = library::collection_paths(c)?.into_values().collect();
    let mut cols = vec![];
    for col in plan.collections.iter_mut() {
        col.path = clean_path(&col.path);
        let mut seen = HashSet::new();
        col.paper_ids.retain(|id| seen.insert(*id));
        let papers: Vec<PreviewPaper> = col.paper_ids.iter().filter_map(|id| lookup(*id)).collect();
        col.paper_ids = papers.iter().map(|p| p.id).collect();
        if !col.path.is_empty() && !papers.is_empty() {
            cols.push(PreviewCollection { exists: existing.contains(&col.path), path: col.path.clone(), papers });
        }
    }
    plan.collections.retain(|c| !c.path.is_empty() && !c.paper_ids.is_empty());
    let hide: Vec<(PreviewPaper, String)> = plan.hide.iter().filter_map(|h| Some((lookup(h.id)?, h.reason.clone()))).collect();
    plan.hide.retain(|h| hide.iter().any(|(p, _)| p.id == h.id));
    let updates: Vec<(PreviewPaper, PlanUpdate)> = plan.updates.iter().filter_map(|u| Some((lookup(u.id)?, u.clone()))).collect();
    plan.updates.retain(|u| updates.iter().any(|(p, _)| p.id == u.id));
    let mut unknown_ids: Vec<i64> = unknown.into_iter().collect();
    unknown_ids.sort();
    Ok(Preview { plan, collections: cols, hide, updates, unknown_ids })
}

#[derive(Debug, Serialize, Default)]
pub struct ApplyReport {
    pub collections_created: usize,
    pub filed: usize,
    pub hidden: usize,
    pub updated: usize,
}

pub fn apply(c: &Connection, plan: &AiPlan) -> Res<ApplyReport> {
    let mut r = ApplyReport::default();
    let before: HashSet<String> = library::collection_paths(c)?.into_values().collect();
    for u in &plan.updates {
        let patch = PaperPatch { title: u.title.clone(), authors: u.authors.clone(), year: u.year, kind: u.kind.clone(), ..Default::default() };
        if library::patch_paper(c, u.id, &patch).is_ok() {
            r.updated += 1;
        }
    }
    for col in &plan.collections {
        let path = clean_path(&col.path);
        if path.is_empty() || col.paper_ids.is_empty() {
            continue;
        }
        let id = library::ensure_collection_path(c, &path)?;
        r.filed += library::add_to_collection(c, id, &col.paper_ids)?;
    }
    for h in &plan.hide {
        if library::hide_paper(c, h.id).is_ok() {
            r.hidden += 1;
        }
    }
    let after: HashSet<String> = library::collection_paths(c)?.into_values().collect();
    r.collections_created = after.difference(&before).count();
    Ok(r)
}

// ---- the organise job --------------------------------------------------------------------------

#[derive(Debug, Deserialize, Clone)]
pub struct OrganizeRequest {
    /// "claude" | "codex"
    pub engine: String,
    /// "unfiled" | "all" | "collection"
    pub scope: String,
    pub collection: Option<String>,
    #[serde(default)]
    pub instructions: String,
}

#[derive(Debug, Serialize, Clone, Default)]
pub struct JobStatus {
    pub running: bool,
    pub engine: String,
    pub seconds: u64,
    pub log: Vec<String>,
    pub error: Option<String>,
    pub preview: Option<Preview>,
    /// Items in scope.
    pub total: usize,
    /// 0..1, measured from what the AI has read and written (estimated for Codex).
    pub progress: f32,
    pub phase: String,
    pub eta_seconds: Option<u64>,
}

/// What we can observe of a run, for the progress bar.
#[derive(Default)]
struct Track {
    listed: usize,
    inspected: usize,
    out_chars: usize,
    best: f32,
    eta: Option<f64>,
}

impl Track {
    /// Rough size of the final JSON plan for `n` items (ids, collection paths, summary).
    fn expected_chars(n: usize) -> f64 {
        500.0 + n as f64 * 6.5 + (n as f64 / 12.0 + 8.0) * 70.0
    }

    fn update(&mut self, n: usize, elapsed: f64, engine: &str, running: bool) -> (f32, String, Option<u64>) {
        let n1 = n.max(1);
        // Prior for an untouched run: start-up plus a little per item.
        let prior = 25.0 + 0.16 * n as f64;
        let (raw, phase) = if engine != "claude" {
            ((elapsed / prior).min(0.95) as f32, "Working…".to_string())
        } else {
            let read = (self.listed as f32 / n1 as f32).min(1.0);
            let look = (self.inspected as f32 / (n1 as f32 / 60.0).max(1.0)).min(1.0);
            let write = (self.out_chars as f64 / Self::expected_chars(n)).min(0.97) as f32;
            let p = 0.04 + 0.34 * read + 0.10 * look + 0.50 * write;
            let phase = if self.out_chars > 40 {
                "Writing the plan".to_string()
            } else if self.inspected > 0 && read >= 1.0 {
                "Looking closely at unclear items".to_string()
            } else if self.listed > 0 {
                format!("Reading your library ({} of {})", self.listed.min(n), n)
            } else {
                "Starting".to_string()
            };
            // Between signals, creep forward on time so the bar never looks stuck.
            let creep = ((elapsed / prior) as f32 * 0.6).min(0.9);
            (p.max(creep.min(p + 0.08)), phase)
        };
        if !running {
            return (1.0, "Done".into(), None);
        }
        self.best = self.best.max(raw.min(0.98));
        let p = self.best as f64;
        let est = if p > 0.12 && elapsed > 8.0 { elapsed * (1.0 - p) / p } else { (prior - elapsed).max(10.0) };
        let eta = match self.eta {
            Some(prev) => 0.7 * prev + 0.3 * est,
            None => est,
        };
        self.eta = Some(eta);
        (self.best, phase, Some(eta.round() as u64))
    }
}

#[derive(Default)]
pub struct Job {
    status: JobStatus,
    started: Option<Instant>,
    child: Option<Child>,
    track: Track,
}

pub type JobHandle = Arc<Mutex<Job>>;

fn prompt(req: &OrganizeRequest, overview: &Value) -> String {
    let scope = match req.scope.as_str() {
        "all" => "the WHOLE library. You may move items into better collections; an item may also stay where it is".to_string(),
        "collection" => format!(
            "only the items in the collection \"{}\" (use search_papers with collection=\"{}\"). You may file them into sub-collections or other collections",
            req.collection.clone().unwrap_or_default(),
            req.collection.clone().unwrap_or_default()
        ),
        _ => "only the UNFILED items (search_papers with unfiled=true). Put each one into an existing collection when one fits, or a new one".to_string(),
    };
    let wishes = if req.instructions.trim().is_empty() {
        "(none given; infer the user's field from the library)".to_string()
    } else {
        req.instructions.trim().to_string()
    };
    format!(
        "You are organising a researcher's PaperGnome library (papers and books) using the `papergnome` tools, which are read-only.\n\n\
Scope: {scope}.\n\
The user's wishes: {wishes}\n\n\
Current library: {overview}\n\n\
How to work:\n\
1. Page through the items in scope with search_papers (limit 200, follow next_offset until it is null).\n\
2. When a title is missing, a file name, or ambiguous, read details with get_papers (up to 25 ids per call).\n\
3. Design collections as paths 2-3 levels deep (e.g. \"Neuroscience/Olfaction/Receptors\"), shaped around the user's field, plus a \"General Reading\" branch for non-work books. Reuse existing collection paths exactly when they fit. Aim for collections of at least 3 items.\n\
4. File every item in scope into exactly one best collection.\n\
5. Only suggest hiding an item when it is clearly a personal, unpublished document (bill, form, receipt, CV, slides, draft, exam, poster). Published papers, preprints, books and chapters are never hidden.\n\
6. Suggest metadata updates only for items whose title is clearly wrong (a file name, \"untitled\", \"Microsoft Word - ...\"), using what the first-page text shows.\n\n\
When finished, reply with ONLY one JSON object in a ```json fence, no other text, in exactly this shape:\n\
```json\n{{\"summary\": \"2-4 sentences on how you organised it\",\n \"collections\": [{{\"path\": \"A/B\", \"paper_ids\": [1, 2]}}],\n \"hide\": [{{\"id\": 3, \"reason\": \"bank statement\"}}],\n \"updates\": [{{\"id\": 4, \"title\": \"Correct title\", \"authors\": [\"First Last\"], \"year\": 2001, \"kind\": \"paper\"}}]}}\n```\n\
Use the numeric item ids from the tools. Leave out fields of an update that need no change.",
        overview = overview
    )
}

fn push_log(job: &JobHandle, line: String) {
    let mut j = job.lock().unwrap();
    j.status.log.push(line);
    let n = j.status.log.len();
    if n > 300 {
        j.status.log.drain(..n - 300);
    }
}

fn tool_label(name: &str, input: &Value) -> String {
    let short = name.rsplit("__").next().unwrap_or(name);
    match short {
        "search_papers" => {
            let mut s = "Reading the library".to_string();
            if let Some(o) = input.get("offset").and_then(Value::as_i64).filter(|o| *o > 0) {
                s.push_str(&format!(" (from item {o})"));
            }
            s
        }
        "get_papers" => format!("Looking closely at {} item(s)", input.get("ids").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0)),
        "library_overview" => "Checking the collections".into(),
        other => format!("Using {other}"),
    }
}

pub fn start(db: Db, job: JobHandle, req: OrganizeRequest, data_dir: PathBuf) -> Res<()> {
    {
        let j = job.lock().unwrap();
        if j.status.running {
            return Err("An AI run is already in progress".into());
        }
    }
    let (overview, total) = {
        let c = db.lock().unwrap();
        let mut q = library::PaperQuery { limit: Some(1), ..Default::default() };
        match req.scope.as_str() {
            "unfiled" => q.unfiled = true,
            "collection" => {
                q.collection_id = crate::mcp::collection_id(&c, req.collection.as_deref().unwrap_or(""))?;
            }
            _ => {}
        }
        (crate::mcp::overview(&c)?, library::list_papers(&c, &q)?.total as usize)
    };
    if total == 0 {
        return Err("Nothing to organise in that scope.".into());
    }
    let text = prompt(&req, &overview);
    let exe = self_exe();
    let data = data_dir.to_string_lossy().to_string();
    let out_file = std::env::temp_dir().join(format!("papergnome-codex-{}.txt", std::process::id()));
    let mut cmd = match req.engine.as_str() {
        "claude" => {
            let claude = find_tool("claude").ok_or("Claude Code (the `claude` command) isn't installed")?;
            let mcp = json!({"mcpServers": {"papergnome": {"command": exe, "args": ["mcp", "--read-only", "--data-dir", data]}}});
            let mut c = Command::new(claude);
            c.arg("-p")
                .arg(&text)
                .args(["--output-format", "stream-json", "--verbose", "--include-partial-messages"])
                .args(["--strict-mcp-config", "--mcp-config"])
                .arg(mcp.to_string())
                // No built-in tools (no shell, no file access): only PaperGnome's read-only tools.
                .args(["--tools", "", "--allowedTools", "mcp__papergnome", "--permission-mode", "dontAsk"]);
            c
        }
        "codex" => {
            let codex = find_tool("codex").ok_or("Codex (the `codex` command) isn't installed")?;
            let _ = std::fs::remove_file(&out_file);
            let mut c = Command::new(codex);
            c.args(["exec", "--skip-git-repo-check", "--sandbox", "read-only", "--json"])
                .arg("-c")
                .arg(format!("mcp_servers.papergnome.command={}", serde_json::to_string(&exe).unwrap()))
                .arg("-c")
                .arg(format!("mcp_servers.papergnome.args={}", json!(["mcp", "--read-only", "--data-dir", data])))
                .arg("--output-last-message")
                .arg(&out_file)
                .arg(&text);
            c
        }
        other => return Err(format!("Unknown AI tool {other}")),
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir(std::env::temp_dir());
    let mut child = cmd.spawn().map_err(|e| format!("Couldn't start {}: {e}", req.engine))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    {
        let mut j = job.lock().unwrap();
        j.status = JobStatus { running: true, engine: req.engine.clone(), total, ..Default::default() };
        j.track = Track::default();
        j.started = Some(Instant::now());
        j.child = Some(child);
    }
    push_log(&job, format!("Started {} with read-only access to the library", if req.engine == "claude" { "Claude Code" } else { "Codex" }));

    let err_tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let err_tail2 = err_tail.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let mut t = err_tail2.lock().unwrap();
            t.push(line);
            if t.len() > 20 {
                t.remove(0);
            }
        }
    });

    let engine = req.engine.clone();
    std::thread::spawn(move || {
        let mut final_text: Option<String> = None;
        let mut failure: Option<String> = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
            if engine == "claude" {
                match ev["type"].as_str() {
                    Some("stream_event") => {
                        let d = &ev["event"]["delta"];
                        if ev["event"]["type"] == "content_block_delta" && d["type"] == "text_delta" {
                            job.lock().unwrap().track.out_chars += d["text"].as_str().map(str::len).unwrap_or(0);
                        }
                    }
                    Some("assistant") => {
                        for block in ev["message"]["content"].as_array().into_iter().flatten() {
                            match block["type"].as_str() {
                                Some("tool_use") => {
                                    let name = block["name"].as_str().unwrap_or("");
                                    {
                                        let mut j = job.lock().unwrap();
                                        if name.ends_with("search_papers") {
                                            let i = &block["input"];
                                            let seen = (i["offset"].as_u64().unwrap_or(0) + i["limit"].as_u64().unwrap_or(100)) as usize;
                                            j.track.listed = j.track.listed.max(seen);
                                        } else if name.ends_with("get_papers") {
                                            j.track.inspected += 1;
                                        }
                                    }
                                    push_log(&job, tool_label(name, &block["input"]))
                                }
                                Some("text") => {
                                    let t = block["text"].as_str().unwrap_or("").trim();
                                    if !t.is_empty() && !t.starts_with('{') && !t.starts_with("```") {
                                        push_log(&job, t.lines().next().unwrap_or("").chars().take(160).collect());
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Some("result") => {
                        if ev["is_error"].as_bool() == Some(true) {
                            failure = Some(ev["result"].as_str().unwrap_or("Claude Code reported an error").to_string());
                        } else {
                            final_text = ev["result"].as_str().map(str::to_string);
                        }
                    }
                    _ => {}
                }
            } else if let Some(kind) = ev["type"].as_str().or(ev["msg"]["type"].as_str()) {
                if kind.contains("mcp_tool_call") || kind.contains("tool") {
                    let name = ev["item"]["tool"].as_str().or(ev["msg"]["invocation"]["tool"].as_str()).unwrap_or("a tool");
                    push_log(&job, tool_label(name, &Value::Null));
                }
            }
        }
        let status = job.lock().unwrap().child.as_mut().and_then(|c| c.wait().ok());
        if engine == "codex" {
            final_text = std::fs::read_to_string(&out_file).ok();
            let _ = std::fs::remove_file(&out_file);
        }
        let cancelled = job.lock().unwrap().status.error.as_deref() == Some("Cancelled");
        let result: Result<Preview, String> = if cancelled {
            Err("Cancelled".into())
        } else if let Some(f) = failure {
            Err(f)
        } else if let Some(text) = final_text {
            match extract_json(&text) {
                Some(v) => serde_json::from_value::<AiPlan>(v)
                    .map_err(|e| format!("The AI's plan wasn't in the expected shape: {e}"))
                    .and_then(|plan| preview(&db.lock().unwrap(), plan)),
                None => Err(format!("The AI didn't return a plan. Its last words: {}", text.chars().take(400).collect::<String>())),
            }
        } else {
            let tail = err_tail.lock().unwrap().join("\n");
            let code = status.map(|s| s.to_string()).unwrap_or_default();
            Err(if tail.trim().is_empty() {
                format!("The AI tool stopped without an answer ({code}). Is it signed in? Try running it once in a terminal.")
            } else {
                format!("The AI tool stopped: {}", tail.trim())
            })
        };
        let mut j = job.lock().unwrap();
        j.status.running = false;
        j.status.seconds = j.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
        j.child = None;
        match result {
            Ok(p) => {
                j.status.log.push(format!(
                    "Plan ready: {} collections, {} items to file",
                    p.collections.len(),
                    p.collections.iter().map(|c| c.papers.len()).sum::<usize>()
                ));
                j.status.preview = Some(p);
            }
            Err(e) => j.status.error = Some(e),
        }
    });
    Ok(())
}

pub fn job_status(job: &JobHandle) -> JobStatus {
    let mut j = job.lock().unwrap();
    let mut s = j.status.clone();
    let elapsed = j.started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
    if s.running {
        s.seconds = elapsed as u64;
    }
    if s.running || s.preview.is_some() {
        let (p, phase, eta) = j.track.update(s.total, elapsed, &s.engine, s.running);
        s.progress = p;
        s.phase = phase;
        s.eta_seconds = eta;
    }
    s
}

pub fn cancel(job: &JobHandle) {
    let mut j = job.lock().unwrap();
    if let Some(c) = j.child.as_mut() {
        let _ = c.kill();
    }
    if j.status.running {
        j.status.error = Some("Cancelled".into());
    }
}

pub fn clear(job: &JobHandle) {
    let mut j = job.lock().unwrap();
    if !j.status.running {
        j.status = JobStatus::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_parsing_preview_and_apply() {
        let reply = "Done.\n```json\n{\"summary\": \"By topic\", \"collections\": [{\"path\": \" Neuro / Olfaction \", \"paper_ids\": [1, 1, 99]}, {\"path\": \"Empty\", \"paper_ids\": [77]}], \"hide\": [{\"id\": 2, \"reason\": \"bill\"}], \"updates\": [{\"id\": 1, \"title\": \"Odor coding\"}]}\n```";
        let plan: AiPlan = serde_json::from_value(extract_json(reply).unwrap()).unwrap();
        let db = crate::db::open_in_memory().unwrap();
        let c = db.lock().unwrap();
        c.execute("INSERT INTO papers(title) VALUES ('odor.pdf')", []).unwrap();
        c.execute("INSERT INTO papers(title) VALUES ('Bank statement')", []).unwrap();
        let p = preview(&c, plan).unwrap();
        assert_eq!(p.collections.len(), 1);
        assert_eq!(p.collections[0].path, "Neuro/Olfaction");
        assert_eq!(p.collections[0].papers.len(), 1);
        assert_eq!(p.unknown_ids, vec![77, 99]);
        assert_eq!(p.plan.collections.len(), 1);
        let r = apply(&c, &p.plan).unwrap();
        assert_eq!((r.collections_created, r.filed, r.updated), (2, 1, 1));
        assert_eq!(library::get_paper(&c, 1).unwrap().title.as_deref(), Some("Odor coding"));
        assert!(extract_json("no json here").is_none());
    }

    #[test]
    fn progress_is_monotonic_and_finishes() {
        let mut t = Track::default();
        let n = 1300;
        let (p0, phase0, eta0) = t.update(n, 1.0, "claude", true);
        assert!(p0 < 0.1 && phase0 == "Starting" && eta0.unwrap() > 100);
        t.listed = 600;
        let (p1, phase1, _) = t.update(n, 30.0, "claude", true);
        assert!(p1 > p0 && phase1.starts_with("Reading your library (600 of 1300)"));
        t.listed = 1400;
        t.out_chars = (Track::expected_chars(n) / 2.0) as usize;
        let (p2, phase2, eta2) = t.update(n, 120.0, "claude", true);
        assert!(p2 > p1 && p2 < 0.98 && phase2 == "Writing the plan" && eta2.is_some());
        t.out_chars = 0; // never goes backwards
        assert!(t.update(n, 121.0, "claude", true).0 >= p2);
        assert_eq!(t.update(n, 130.0, "claude", false).0, 1.0);
        let (pc, _, _) = Track::default().update(100, 20.0, "codex", true);
        assert!(pc > 0.0 && pc < 0.95);
    }

    #[test]
    fn codex_toml_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        // SAFETY: test-only; no other threads read CODEX_HOME.
        unsafe { std::env::set_var("CODEX_HOME", tmp.path()) };
        std::fs::write(codex_config(), "model = \"x\"\n\n[mcp_servers.other]\ncommand = \"o\"\n").unwrap();
        connect("codex", true).unwrap();
        connect("codex", true).unwrap();
        let t = std::fs::read_to_string(codex_config()).unwrap();
        assert_eq!(t.matches("[mcp_servers.papergnome]").count(), 1);
        assert!(t.contains("[mcp_servers.other]") && codex_connected());
        connect("codex", false).unwrap();
        let t = std::fs::read_to_string(codex_config()).unwrap();
        assert!(!t.contains("papergnome") && t.contains("[mcp_servers.other]"));
        assert!(tmp.path().join("config.toml.before-papergnome").exists());
    }
}
