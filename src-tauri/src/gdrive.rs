//! Google Drive: "Sign in with Google" and one-way auto-sync of chosen Drive folders into the
//! library (Drive -> computer; nothing in Drive is ever changed).
//!
//! Sign-in is Google's installed-app flow: the browser opens Google's page, the user clicks
//! Allow, and Google redirects to a one-shot listener on 127.0.0.1 (PKCE, no secrets typed).
//! Scope is `drive.readonly`. The refresh token is kept in `google-drive.json` in the app data
//! folder (owner-only permissions on Unix).
//!
//! Downloads go to `<library>/Google Drive/<folder>/<subfolders…>/file`, are indexed like any
//! imported file, and are filed into the collection "Google Drive/<folder>".

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Db;
use crate::indexer::Indexer;
use crate::library::{self, Res};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const API: &str = "https://www.googleapis.com/drive/v3";
const SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";
const MAX_FILE: u64 = 300 * 1024 * 1024;
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

// ---- the Google "app ID" (OAuth client) ---------------------------------------------------------

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
}

/// A client baked into release builds (from CI secrets), else one the user pasted in.
pub fn client(c: &Connection) -> Res<Option<ClientConfig>> {
    let saved = crate::focus::setting(c, "google_client")?.and_then(|s| serde_json::from_str::<ClientConfig>(&s).ok());
    if let Some(s) = saved.filter(|s| !s.client_id.is_empty()) {
        return Ok(Some(s));
    }
    Ok(option_env!("PAPERGNOME_GOOGLE_CLIENT_ID").filter(|s| !s.is_empty()).map(|id| ClientConfig {
        client_id: id.to_string(),
        client_secret: option_env!("PAPERGNOME_GOOGLE_CLIENT_SECRET").unwrap_or("").to_string(),
    }))
}

pub fn set_client(c: &Connection, cfg: &ClientConfig) -> Res<()> {
    let id = cfg.client_id.trim();
    if !id.is_empty() && !id.ends_with(".apps.googleusercontent.com") {
        return Err("That doesn't look like a Google client ID (it ends in .apps.googleusercontent.com).".into());
    }
    let clean = ClientConfig { client_id: id.to_string(), client_secret: cfg.client_secret.trim().to_string() };
    crate::focus::set_setting(c, "google_client", &serde_json::to_string(&clean).map_err(|x| x.to_string())?)
}

// ---- tokens ---------------------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct Tokens {
    pub refresh_token: String,
    pub email: String,
    pub name: String,
    #[serde(skip)]
    pub access_token: String,
    #[serde(skip)]
    pub expires: Option<Instant>,
}

pub struct Drive {
    pub token_file: PathBuf,
    pub tokens: Mutex<Option<Tokens>>,
    pub job: Mutex<SyncStatus>,
}

impl Drive {
    pub fn new(data_dir: &Path) -> Self {
        let token_file = data_dir.join("google-drive.json");
        let tokens = std::fs::read_to_string(&token_file).ok().and_then(|s| serde_json::from_str(&s).ok());
        Drive { token_file, tokens: Mutex::new(tokens), job: Mutex::new(SyncStatus::default()) }
    }

    fn save(&self, t: &Tokens) -> Res<()> {
        let text = serde_json::to_string_pretty(t).map_err(|x| x.to_string())?;
        std::fs::write(&self.token_file, text).map_err(|x| x.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.token_file, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn sign_out(&self) {
        *self.tokens.lock().unwrap() = None;
        let _ = std::fs::remove_file(&self.token_file);
    }

    /// A valid access token, refreshing it when needed.
    fn access_token(&self, cfg: &ClientConfig) -> Res<String> {
        let mut guard = self.tokens.lock().unwrap();
        let t = guard.as_mut().ok_or("Not signed in to Google")?;
        if !t.access_token.is_empty() && t.expires.is_some_and(|x| x > Instant::now() + Duration::from_secs(60)) {
            return Ok(t.access_token.clone());
        }
        let v = token_request(&[
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("refresh_token", t.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .map_err(|err| {
            if err.contains("invalid_grant") {
                "Google sign-in has expired. Sign in again.".to_string()
            } else {
                err
            }
        })?;
        t.access_token = v["access_token"].as_str().unwrap_or_default().to_string();
        t.expires = Some(Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(3600)));
        Ok(t.access_token.clone())
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .user_agent("PaperGnome")
        .build()
        .into()
}

fn token_request(form: &[(&str, &str)]) -> Res<Value> {
    let mut resp = agent().post(TOKEN_URL).send_form(form.iter().copied()).map_err(|x| format!("Network error: {x}"))?;
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().read_json().map_err(|x| x.to_string())?;
    if status >= 400 {
        return Err(format!(
            "Google refused the sign-in: {} {}",
            v["error"].as_str().unwrap_or(""),
            v["error_description"].as_str().unwrap_or("")
        ));
    }
    Ok(v)
}

fn api_get(token: &str, url: &str, query: &[(&str, &str)]) -> Res<Value> {
    let mut req = agent().get(url).header("Authorization", format!("Bearer {token}"));
    for (k, v) in query {
        req = req.query(*k, *v);
    }
    let mut resp = req.call().map_err(|x| format!("Network error: {x}"))?;
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().read_json().map_err(|x| x.to_string())?;
    if status >= 400 {
        return Err(format!("Google Drive: {}", v["error"]["message"].as_str().unwrap_or("request failed")));
    }
    Ok(v)
}

// ---- sign-in (installed-app flow with PKCE) ------------------------------------------------------------

fn random_b64(n: usize) -> Res<String> {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).map_err(|x| x.to_string())?;
    Ok(b64url(&buf))
}

fn b64url(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..=chunk.len() {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn pkce_challenge(verifier: &str) -> String {
    use sha2::{Digest, Sha256};
    b64url(&Sha256::digest(verifier.as_bytes()))
}

fn query_param(path: &str, key: &str) -> Option<String> {
    let q = path.split_once('?')?.1;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| crate::lib_percent_decode(&v.replace('+', " ")))
    })
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>PaperGnome</title>\
<body style='font-family:system-ui,sans-serif;display:grid;place-items:center;height:90vh;color:#333'>\
<div style='text-align:center'><div style='font-size:48px'>📚</div><h2>Signed in to PaperGnome</h2>\
<p>You can close this tab and go back to the app.</p></div>";

/// Run the browser sign-in. `open` opens a URL in the user's browser. Blocks until Google
/// redirects back (or 5 minutes pass).
pub fn sign_in(drive: &Drive, cfg: &ClientConfig, open: &dyn Fn(&str) -> Res<()>) -> Res<Tokens> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|x| x.to_string())?;
    let port = listener.local_addr().map_err(|x| x.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_b64(48)?;
    let state = random_b64(16)?;
    let url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        crate::refs::enc(&cfg.client_id),
        crate::refs::enc(&redirect),
        crate::refs::enc(SCOPE),
        pkce_challenge(&verifier),
        state
    );
    open(&url)?;

    listener.set_nonblocking(true).map_err(|x| x.to_string())?;
    let deadline = Instant::now() + SIGN_IN_WAIT;
    let code = loop {
        if Instant::now() > deadline {
            return Err("Sign-in timed out. Try again.".into());
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
            Err(err) => return Err(err.to_string()),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        let _ = BufReader::new(&stream).read_line(&mut line);
        let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
        let reply = |s: &mut std::net::TcpStream, body: &str| {
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        };
        if let Some(err) = query_param(&path, "error") {
            reply(&mut stream, "<p>Sign-in cancelled. You can close this tab.</p>");
            return Err(if err == "access_denied" { "Sign-in was cancelled.".into() } else { format!("Google said: {err}") });
        }
        match (query_param(&path, "code"), query_param(&path, "state")) {
            (Some(code), Some(s)) if s == state => {
                reply(&mut stream, DONE_PAGE);
                break code;
            }
            _ => reply(&mut stream, "<p>Waiting for Google…</p>"), // favicon requests and the like
        }
    };

    let v = token_request(&[
        ("client_id", cfg.client_id.as_str()),
        ("client_secret", cfg.client_secret.as_str()),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("grant_type", "authorization_code"),
    ])?;
    let refresh = v["refresh_token"].as_str().ok_or("Google didn't return a long-term sign-in. Try again.")?;
    let access = v["access_token"].as_str().unwrap_or_default().to_string();
    let about = api_get(&access, &format!("{API}/about"), &[("fields", "user(emailAddress,displayName)")])?;
    let t = Tokens {
        refresh_token: refresh.to_string(),
        email: about["user"]["emailAddress"].as_str().unwrap_or("").to_string(),
        name: about["user"]["displayName"].as_str().unwrap_or("").to_string(),
        access_token: access,
        expires: Some(Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(3600))),
    };
    drive.save(&t)?;
    *drive.tokens.lock().unwrap() = Some(t.clone());
    Ok(t)
}

// ---- browsing ----------------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct DriveFolder {
    pub id: String,
    pub name: String,
}

fn list_all(token: &str, q: &str, fields: &str) -> Res<Vec<Value>> {
    let mut out = vec![];
    let mut page: Option<String> = None;
    loop {
        let mut query = vec![
            ("q", q.to_string()),
            ("fields", format!("nextPageToken,files({fields})")),
            ("pageSize", "1000".to_string()),
            ("orderBy", "folder,name".to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if let Some(p) = &page {
            query.push(("pageToken", p.clone()));
        }
        let pairs: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let v = api_get(token, &format!("{API}/files"), &pairs)?;
        out.extend(v["files"].as_array().cloned().unwrap_or_default());
        match v["nextPageToken"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => return Ok(out),
        }
    }
}

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// Sub-folders of a Drive folder ("root" = My Drive, "shared" = Shared with me).
pub fn folders(drive: &Drive, cfg: &ClientConfig, parent: &str) -> Res<Vec<DriveFolder>> {
    let token = drive.access_token(cfg)?;
    let q = if parent == "shared" {
        format!("sharedWithMe and mimeType = '{FOLDER_MIME}' and trashed = false")
    } else {
        format!("'{}' in parents and mimeType = '{FOLDER_MIME}' and trashed = false", parent.replace('\'', ""))
    };
    Ok(list_all(&token, &q, "id,name")?
        .iter()
        .map(|f| DriveFolder { id: f["id"].as_str().unwrap_or("").into(), name: f["name"].as_str().unwrap_or("").into() })
        .collect())
}

// ---- synced folders -----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SyncedFolder {
    pub id: String,
    pub name: String,
    pub last_sync: Option<String>,
    pub files: i64,
}

pub fn synced(c: &Connection) -> Res<Vec<SyncedFolder>> {
    let mut st = c
        .prepare(
            "SELECT f.id, f.name, f.last_sync, (SELECT count(*) FROM drive_files d WHERE d.folder_id = f.id)
             FROM drive_folders f ORDER BY f.name COLLATE NOCASE",
        )
        .map_err(e)?;
    let rows = st
        .query_map([], |r| Ok(SyncedFolder { id: r.get(0)?, name: r.get(1)?, last_sync: r.get(2)?, files: r.get(3)? }))
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e);
    rows
}

pub fn add_folder(c: &Connection, id: &str, name: &str) -> Res<()> {
    c.execute("INSERT OR IGNORE INTO drive_folders(id, name) VALUES (?, ?)", params![id, name]).map_err(e)?;
    Ok(())
}

/// Stop syncing a folder. Files already downloaded stay in the library.
pub fn remove_folder(c: &Connection, id: &str) -> Res<()> {
    c.execute("DELETE FROM drive_files WHERE folder_id = ?", [id]).map_err(e)?;
    c.execute("DELETE FROM drive_folders WHERE id = ?", [id]).map_err(e)?;
    Ok(())
}

#[derive(Debug, Serialize, Clone, Default)]
pub struct SyncStatus {
    pub running: bool,
    pub folder: Option<String>,
    pub checked: usize,
    pub downloaded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current: Option<String>,
    pub error: Option<String>,
    pub finished_at: Option<String>,
}

fn safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() { "untitled".into() } else { s.chars().take(150).collect() }
}

struct Found {
    id: String,
    rel: PathBuf,
    md5: String,
    size: u64,
    modified: String,
}

fn walk(token: &str, folder: &str, rel: &Path, out: &mut Vec<Found>, depth: usize) -> Res<()> {
    if depth > 12 {
        return Ok(());
    }
    let q = format!("'{}' in parents and trashed = false", folder.replace('\'', ""));
    for f in list_all(token, &q, "id,name,mimeType,size,md5Checksum,modifiedTime")? {
        let name = f["name"].as_str().unwrap_or("");
        let id = f["id"].as_str().unwrap_or("").to_string();
        let mime = f["mimeType"].as_str().unwrap_or("");
        if mime == FOLDER_MIME {
            walk(token, &id, &rel.join(safe(name)), out, depth + 1)?;
        } else if !mime.starts_with("application/vnd.google-apps.")
            && crate::extract::format_of(Path::new(name)).is_some()
        {
            out.push(Found {
                id,
                rel: rel.join(safe(name)),
                md5: f["md5Checksum"].as_str().unwrap_or("").to_string(),
                size: f["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
                modified: f["modifiedTime"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    Ok(())
}

fn download(token: &str, id: &str, dest: &Path) -> Res<()> {
    let mut resp = agent()
        .get(&format!("{API}/files/{id}"))
        .query("alt", "media")
        .query("supportsAllDrives", "true")
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|x| x.to_string())?;
    if resp.status().as_u16() >= 400 {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = resp.body_mut().with_config().limit(MAX_FILE).read_to_vec().map_err(|x| x.to_string())?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|x| x.to_string())?;
    }
    let tmp = dest.with_extension("part");
    std::fs::write(&tmp, bytes).map_err(|x| x.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|x| x.to_string())
}

fn bump(drive: &Drive, f: impl FnOnce(&mut SyncStatus)) {
    f(&mut drive.job.lock().unwrap());
}

/// Download new or changed files from every synced folder (blocking; run on a worker thread).
/// One-way: files deleted in Drive stay in the library.
pub fn sync_all(drive: &Drive, cfg: &ClientConfig, db: &Db, indexer: &Indexer) -> Res<()> {
    {
        let mut j = drive.job.lock().unwrap();
        if j.running {
            return Err("A Google Drive sync is already running".into());
        }
        *j = SyncStatus { running: true, ..Default::default() };
    }
    let result = sync_inner(drive, cfg, db, indexer);
    bump(drive, |j| {
        j.running = false;
        j.current = None;
        j.folder = None;
        j.finished_at = Some(chrono_now());
        if let Err(err) = &result {
            j.error = Some(err.clone());
        }
    });
    result
}

fn chrono_now() -> String {
    // Local wall-clock for display, via SQLite (no date crate needed).
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT datetime('now', 'localtime')", [], |r| r.get(0)))
        .unwrap_or_default()
}

fn sync_inner(drive: &Drive, cfg: &ClientConfig, db: &Db, indexer: &Indexer) -> Res<()> {
    let (folders, managed) = {
        let c = db.lock().unwrap();
        (synced(&c)?, library::managed_folder(&c)?.ok_or("Library folder is not set up")?)
    };
    let base = PathBuf::from(&managed.1).join("Google Drive");
    let mut new_files: Vec<(String, String)> = vec![]; // (folder name, local path)
    for folder in &folders {
        bump(drive, |j| j.folder = Some(folder.name.clone()));
        let token = drive.access_token(cfg)?;
        let mut found = vec![];
        walk(&token, &folder.id, Path::new(""), &mut found, 0)?;
        let known: HashMap<String, (String, String)> = {
            let c = db.lock().unwrap();
            let mut st = c.prepare("SELECT file_id, md5, local_path FROM drive_files WHERE folder_id = ?").map_err(e)?;
            let rows = st
                .query_map([&folder.id], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get::<_, String>(2)?))))
                .map_err(e)?
                .collect::<Result<_, _>>()
                .map_err(e)?;
            rows
        };
        let root = base.join(safe(&folder.name));
        for f in found {
            bump(drive, |j| j.checked += 1);
            if let Some((md5, path)) = known.get(&f.id) {
                if *md5 == f.md5 && Path::new(path).exists() {
                    bump(drive, |j| j.skipped += 1);
                    continue;
                }
            }
            if f.size > MAX_FILE {
                bump(drive, |j| j.failed += 1);
                continue;
            }
            let dest = known.get(&f.id).map(|(_, p)| PathBuf::from(p)).unwrap_or_else(|| root.join(&f.rel));
            bump(drive, |j| j.current = Some(f.rel.to_string_lossy().to_string()));
            let token = drive.access_token(cfg)?;
            match download(&token, &f.id, &dest) {
                Ok(()) => {
                    let p = dest.to_string_lossy().to_string();
                    db.lock()
                        .unwrap()
                        .execute(
                            "INSERT INTO drive_files(file_id, folder_id, md5, modified, local_path) VALUES (?1, ?2, ?3, ?4, ?5)
                             ON CONFLICT(file_id) DO UPDATE SET folder_id = ?2, md5 = ?3, modified = ?4, local_path = ?5",
                            params![f.id, folder.id, f.md5, f.modified, p],
                        )
                        .map_err(e)?;
                    new_files.push((folder.name.clone(), p));
                    bump(drive, |j| j.downloaded += 1);
                }
                Err(err) => {
                    eprintln!("[drive] {}: {err}", f.rel.display());
                    bump(drive, |j| j.failed += 1);
                }
            }
        }
        db.lock()
            .unwrap()
            .execute("UPDATE drive_folders SET last_sync = datetime('now', 'localtime') WHERE id = ?", [&folder.id])
            .map_err(e)?;
    }
    if !new_files.is_empty() {
        bump(drive, |j| j.current = Some("Indexing…".into()));
        indexer.scan(managed.0)?;
        let c = db.lock().unwrap();
        for (folder, path) in &new_files {
            if let Some(pid) = library::paper_for_path(&c, path)? {
                let col = library::ensure_collection_path(&c, &format!("Google Drive/{}", safe(folder).replace('/', "_")))?;
                library::add_to_collection(&c, col, &[pid])?;
            }
        }
    }
    Ok(())
}

// ---- status for the UI ------------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct DriveStatus {
    pub configured: bool,
    /// The client came from the build (users never see the setup step).
    pub built_in_client: bool,
    pub client_id: String,
    pub signed_in: bool,
    pub email: String,
    pub name: String,
    pub folders: Vec<SyncedFolder>,
    pub sync: SyncStatus,
}

pub fn status(drive: &Drive, c: &Connection) -> Res<DriveStatus> {
    let cfg = client(c)?;
    let saved = crate::focus::setting(c, "google_client")?.is_some_and(|s| s.contains("apps.googleusercontent.com"));
    let t = drive.tokens.lock().unwrap().clone();
    Ok(DriveStatus {
        configured: cfg.is_some(),
        built_in_client: cfg.is_some() && !saved,
        client_id: cfg.map(|c| c.client_id).unwrap_or_default(),
        signed_in: t.is_some(),
        email: t.as_ref().map(|t| t.email.clone()).unwrap_or_default(),
        name: t.map(|t| t.name).unwrap_or_default(),
        folders: synced(c)?,
        sync: drive.job.lock().unwrap().clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_and_helpers() {
        // RFC 7636 appendix B test vector.
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(b64url(b"hi?"), "aGk_");
        assert_eq!(random_b64(48).unwrap().len(), 64);
        assert_eq!(query_param("/?state=abc&code=4%2F0Ab", "code").as_deref(), Some("4/0Ab"));
        assert_eq!(query_param("/favicon.ico", "code"), None);
        assert_eq!(safe("a/b:c?.pdf"), "a_b_c_.pdf");
        assert_eq!(safe(".."), "untitled");
    }

    #[test]
    fn client_and_folders() {
        let db = crate::db::open_in_memory().unwrap();
        let c = db.lock().unwrap();
        assert!(set_client(&c, &ClientConfig { client_id: "nope".into(), client_secret: String::new() }).is_err());
        set_client(&c, &ClientConfig { client_id: " 123-abc.apps.googleusercontent.com ".into(), client_secret: "s".into() }).unwrap();
        assert_eq!(client(&c).unwrap().unwrap().client_id, "123-abc.apps.googleusercontent.com");
        add_folder(&c, "F1", "Papers").unwrap();
        add_folder(&c, "F1", "Papers").unwrap();
        c.execute("INSERT INTO drive_files(file_id, folder_id, md5, local_path) VALUES ('x', 'F1', 'm', '/tmp/x.pdf')", []).unwrap();
        let s = synced(&c).unwrap();
        assert_eq!((s.len(), s[0].files), (1, 1));
        remove_folder(&c, "F1").unwrap();
        assert!(synced(&c).unwrap().is_empty());
    }

    #[test]
    fn sign_in_listener_flow() {
        // Simulate the browser: read the URL PaperGnome would open, then "redirect" back with
        // a wrong state (ignored) and then an error, which must end the wait.
        let tmp = tempfile::tempdir().unwrap();
        let drive = Drive::new(tmp.path());
        let cfg = ClientConfig { client_id: "id.apps.googleusercontent.com".into(), client_secret: String::new() };
        let opener = |url: &str| -> Res<()> {
            assert!(url.contains("code_challenge_method=S256") && url.contains("drive.readonly"));
            let port: u16 = url.split("127.0.0.1%3A").nth(1).unwrap().split('&').next().unwrap().parse().unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                for path in ["/?code=x&state=wrong", "/?error=access_denied"] {
                    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                    let mut buf = String::new();
                    let _ = std::io::Read::read_to_string(&mut s, &mut buf);
                    assert!(buf.starts_with("HTTP/1.1 200"));
                }
            });
            Ok(())
        };
        let err = sign_in(&drive, &cfg, &opener).unwrap_err();
        assert_eq!(err, "Sign-in was cancelled.");
    }
}
