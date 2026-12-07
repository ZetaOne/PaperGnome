//! PaperGnome: a local-first paper organiser. The whole core runs in Rust so the
//! same code works on desktop and on phones.

mod ai;
pub mod cli;
mod annotations;
mod db;
mod extract;
mod focus;
mod gdrive;
mod indexer;
mod ink;
mod library;
mod mcp;
mod plan;
mod refs;
mod watcher;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

use db::Db;
use indexer::{Indexer, ScanStatus};
use annotations::{Annotation, AnnotationPatch, NewAnnotation};
use focus::FocusInfo;
use library::{Collection, Folder, HiddenFile, Paper, PaperPage, PaperPatch, PaperQuery, Res, Stats};
use watcher::Watchers;

struct AppState {
    db: Db,
    data_dir: PathBuf,
    ai_job: ai::JobHandle,
    drive: Arc<gdrive::Drive>,
    /// Default Focus root when the user has not chosen one.
    focus_default: PathBuf,
    indexer: Arc<Indexer>,
    watchers: Mutex<Watchers>,
}

impl AppState {
    fn managed_dir(&self) -> Res<(i64, PathBuf)> {
        let c = self.db.lock().unwrap();
        library::managed_folder(&c)?
            .map(|(id, p)| (id, PathBuf::from(p)))
            .ok_or_else(|| "Library folder is not set up".to_string())
    }
}

#[derive(Serialize)]
struct PlatformInfo {
    mobile: bool,
    os: &'static str,
    library_dir: String,
    /// Shown as "~" in paths.
    home: Option<String>,
}

// ---- commands --------------------------------------------------------------

#[tauri::command]
fn platform_info(state: State<'_, AppState>) -> Res<PlatformInfo> {
    Ok(PlatformInfo {
        mobile: cfg!(mobile),
        os: std::env::consts::OS,
        library_dir: state.managed_dir()?.1.to_string_lossy().to_string(),
        home: std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok(),
    })
}

#[tauri::command]
fn list_folders(state: State<'_, AppState>) -> Res<Vec<Folder>> {
    library::list_folders(&state.db.lock().unwrap())
}

#[tauri::command]
fn add_folder(state: State<'_, AppState>, path: String) -> Res<i64> {
    if cfg!(mobile) {
        return Err("Linking folders isn't available on phones; import PDFs instead.".into());
    }
    let id = library::add_folder(&state.db.lock().unwrap(), &path, true, false)?;
    let (p, _) = library::folder_path(&state.db.lock().unwrap(), id)?.unwrap();
    state.watchers.lock().unwrap().watch(id, &p, state.indexer.clone());
    state.indexer.request_scan(id);
    Ok(id)
}

#[tauri::command]
fn remove_folder(state: State<'_, AppState>, id: i64) -> Res<usize> {
    let removed = library::remove_folder(&state.db.lock().unwrap(), id)?;
    state.watchers.lock().unwrap().unwatch(id);
    Ok(removed)
}

#[tauri::command]
fn scan_folder(state: State<'_, AppState>, id: i64) -> Res<()> {
    library::folder_path(&state.db.lock().unwrap(), id)?.ok_or("No such folder")?;
    state.indexer.request_scan(id);
    Ok(())
}

#[tauri::command]
fn scan_status(state: State<'_, AppState>) -> ScanStatus {
    state.indexer.snapshot()
}

#[tauri::command]
fn stats(state: State<'_, AppState>) -> Res<Stats> {
    library::stats(&state.db.lock().unwrap())
}

#[tauri::command]
fn list_papers(state: State<'_, AppState>, query: PaperQuery) -> Res<PaperPage> {
    library::list_papers(&state.db.lock().unwrap(), &query)
}

#[tauri::command]
fn get_paper(state: State<'_, AppState>, id: i64) -> Res<Paper> {
    library::get_paper(&state.db.lock().unwrap(), id)
}

#[tauri::command]
fn patch_paper(state: State<'_, AppState>, id: i64, patch: PaperPatch) -> Res<Paper> {
    library::patch_paper(&state.db.lock().unwrap(), id, &patch)
}

/// Desktop: copy documents from anywhere into the PaperGnome library folder.
#[tauri::command]
fn import_files(state: State<'_, AppState>, paths: Vec<String>) -> Res<usize> {
    let (id, dir) = state.managed_dir()?;
    let mut n = 0;
    for p in paths {
        let src = PathBuf::from(&p);
        if extract::format_of(&src).is_none() {
            return Err(format!("Unsupported file type: {p}"));
        }
        let name = library::safe_file_name(&src.file_name().unwrap_or_default().to_string_lossy(), "pdf");
        std::fs::copy(&src, library::unique_path(&dir, &name)).map_err(|e| format!("{p}: {e}"))?;
        n += 1;
    }
    state.indexer.request_scan(id);
    Ok(n)
}

/// Phones: the picker hands the UI content:// URIs; the UI reads them and sends raw bytes here.
/// The file name travels percent-encoded in the `x-file-name` header.
#[tauri::command]
fn import_bytes(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Res<()> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected raw file bytes".into());
    };
    let format = library::sniff_format(data)
        .ok_or("Unsupported file. PaperGnome takes PDF, EPUB, MOBI/AZW3, DjVu and FB2.")?;
    let raw_name = request.headers().get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = library::safe_file_name(&percent_decode(raw_name), format);
    let (id, dir) = state.managed_dir()?;
    std::fs::write(library::unique_path(&dir, &name), data).map_err(|e| e.to_string())?;
    state.indexer.request_scan(id);
    Ok(())
}

pub(crate) fn lib_percent_decode(s: &str) -> String {
    percent_decode(s)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

// ---- collections ---------------------------------------------------------------

#[tauri::command]
fn list_collections(state: State<'_, AppState>) -> Res<Vec<Collection>> {
    library::list_collections(&state.db.lock().unwrap())
}

#[tauri::command]
fn create_collection(state: State<'_, AppState>, name: String, parent_id: Option<i64>) -> Res<i64> {
    library::create_collection(&state.db.lock().unwrap(), &name, parent_id)
}

#[tauri::command]
fn rename_collection(state: State<'_, AppState>, id: i64, name: String) -> Res<()> {
    library::rename_collection(&state.db.lock().unwrap(), id, &name)
}

#[tauri::command]
fn delete_collection(state: State<'_, AppState>, id: i64) -> Res<()> {
    library::delete_collection(&state.db.lock().unwrap(), id)
}

#[tauri::command]
fn add_to_collection(state: State<'_, AppState>, collection_id: i64, paper_ids: Vec<i64>) -> Res<usize> {
    library::add_to_collection(&state.db.lock().unwrap(), collection_id, &paper_ids)
}

#[tauri::command]
fn remove_from_collection(state: State<'_, AppState>, collection_id: i64, paper_id: i64) -> Res<()> {
    library::remove_from_collection(&state.db.lock().unwrap(), collection_id, paper_id)
}

// ---- hidden (personal) files ------------------------------------------------------

#[tauri::command]
fn hide_paper(state: State<'_, AppState>, id: i64) -> Res<usize> {
    library::hide_paper(&state.db.lock().unwrap(), id)
}

#[tauri::command]
fn list_hidden(state: State<'_, AppState>) -> Res<Vec<HiddenFile>> {
    library::list_hidden(&state.db.lock().unwrap())
}

#[tauri::command]
fn unhide(state: State<'_, AppState>, sha256: String) -> Res<()> {
    let folders = library::unhide_hash(&state.db.lock().unwrap(), &sha256)?;
    for f in folders {
        state.indexer.request_scan(f);
    }
    Ok(())
}

// ---- reader: files, annotations, Focus -------------------------------------------------

/// Raw bytes of a library file for the built-in reader. Only files PaperGnome indexed (or a
/// Focus copy) can be read this way.
#[tauri::command]
fn read_paper_file(state: State<'_, AppState>, path: String) -> Res<tauri::ipc::Response> {
    {
        let c = state.db.lock().unwrap();
        let known = library::paper_for_path(&c, &path)?.is_some();
        let root = focus::root(&c, &state.focus_default)?;
        let p = std::path::Path::new(&path);
        if !known && !p.starts_with(&root) && !gdrive::is_cache_path(p) {
            return Err("That file is not in the library".into());
        }
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn list_annotations(state: State<'_, AppState>, paper_id: i64) -> Res<Vec<Annotation>> {
    annotations::list(&state.db.lock().unwrap(), paper_id)
}

#[tauri::command]
fn add_annotation(state: State<'_, AppState>, annotation: NewAnnotation) -> Res<Annotation> {
    let c = state.db.lock().unwrap();
    let a = annotations::add(&c, &annotation)?;
    focus::sync(&c, a.paper_id, false)?;
    Ok(a)
}

#[tauri::command]
fn update_annotation(state: State<'_, AppState>, id: i64, patch: AnnotationPatch) -> Res<Annotation> {
    let c = state.db.lock().unwrap();
    let a = annotations::update(&c, id, &patch)?;
    focus::sync(&c, a.paper_id, false)?;
    Ok(a)
}

#[tauri::command]
fn delete_annotation(state: State<'_, AppState>, id: i64) -> Res<()> {
    let c = state.db.lock().unwrap();
    let paper_id = annotations::delete(&c, id)?;
    focus::sync(&c, paper_id, false)
}

#[tauri::command]
fn focus_info(state: State<'_, AppState>, paper_id: i64) -> Res<FocusInfo> {
    focus::info(&state.db.lock().unwrap(), paper_id)
}

/// Create or refresh the Focus folder; returns its info.
#[tauri::command]
fn make_focus(state: State<'_, AppState>, paper_id: i64) -> Res<FocusInfo> {
    // A Drive item needs its file on disk for the annotated copy.
    let cloud = library::get_paper(&state.db.lock().unwrap(), paper_id)?.file_path.filter(|p| gdrive::parse_cloud(p).is_some());
    if let Some(p) = cloud {
        let cfg = gdrive::client(&state.db.lock().unwrap())?;
        gdrive::local_copy(&state.drive, cfg.as_ref(), &p)?;
    }
    let c = state.db.lock().unwrap();
    let root = focus::root(&c, &state.focus_default)?;
    focus::create(&c, paper_id, &root)?;
    focus::info(&c, paper_id)
}

/// "archived" | "dismissed" | "active"
#[tauri::command]
fn set_focus_state(state: State<'_, AppState>, paper_id: i64, value: String) -> Res<FocusInfo> {
    let c = state.db.lock().unwrap();
    focus::set_state(&c, paper_id, &value)?;
    focus::info(&c, paper_id)
}

/// Write highlights into the Focus copy of the PDF (called when the reader closes).
#[tauri::command]
fn sync_focus(state: State<'_, AppState>, paper_id: i64) -> Res<()> {
    focus::sync(&state.db.lock().unwrap(), paper_id, true)
}

#[tauri::command]
fn get_focus_root(state: State<'_, AppState>) -> Res<String> {
    Ok(focus::root(&state.db.lock().unwrap(), &state.focus_default)?.to_string_lossy().to_string())
}

#[tauri::command]
fn set_focus_root(state: State<'_, AppState>, path: String) -> Res<()> {
    focus::set_setting(&state.db.lock().unwrap(), "focus_root", &path)
}

// ---- Google Drive ------------------------------------------------------------------------------

fn drive_client(state: &AppState) -> Res<gdrive::ClientConfig> {
    gdrive::client(&state.db.lock().unwrap())?.ok_or_else(|| "Set up Google sign-in first".to_string())
}

#[tauri::command]
fn drive_status(state: State<'_, AppState>) -> Res<gdrive::DriveStatus> {
    gdrive::status(&state.drive, &state.db.lock().unwrap())
}

#[tauri::command]
fn drive_set_client(state: State<'_, AppState>, client_id: String, client_secret: String) -> Res<()> {
    gdrive::set_client(&state.db.lock().unwrap(), &gdrive::ClientConfig { client_id, client_secret })
}

/// Opens Google's sign-in page in the browser and waits (up to 5 minutes) for the user to allow.
#[tauri::command]
async fn drive_sign_in(app: tauri::AppHandle, state: State<'_, AppState>) -> Res<String> {
    if cfg!(mobile) {
        return Err("Google Drive sign-in needs the desktop app for now.".into());
    }
    let cfg = drive_client(&state)?;
    let drive = state.drive.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let open = |url: &str| app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string());
        gdrive::sign_in(&drive, &cfg, &open).map(|t| t.email)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A local path for a library file: Google Drive items are downloaded on demand (and only the
/// most recently opened ones are kept).
#[tauri::command]
async fn local_file(state: State<'_, AppState>, path: String) -> Res<String> {
    if gdrive::parse_cloud(&path).is_none() {
        return Ok(path);
    }
    let cfg = gdrive::client(&state.db.lock().unwrap())?;
    let drive = state.drive.clone();
    tauri::async_runtime::spawn_blocking(move || gdrive::local_copy(&drive, cfg.as_ref(), &path).map(|p| p.to_string_lossy().to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn drive_sign_out(state: State<'_, AppState>) {
    state.drive.sign_out();
}

#[tauri::command]
async fn drive_folders(state: State<'_, AppState>, parent: String) -> Res<Vec<gdrive::DriveFolder>> {
    let cfg = drive_client(&state)?;
    let drive = state.drive.clone();
    tauri::async_runtime::spawn_blocking(move || gdrive::folders(&drive, &cfg, &parent)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn drive_add_folder(state: State<'_, AppState>, id: String, name: String) -> Res<()> {
    gdrive::add_folder(&state.db.lock().unwrap(), &id, &name)?;
    start_drive_sync(&state)
}

#[tauri::command]
fn drive_remove_folder(state: State<'_, AppState>, id: String) -> Res<()> {
    gdrive::remove_folder(&state.db.lock().unwrap(), &id)
}

#[tauri::command]
fn drive_sync(state: State<'_, AppState>) -> Res<()> {
    start_drive_sync(&state)
}

fn start_drive_sync(state: &AppState) -> Res<()> {
    let cfg = drive_client(state)?;
    if state.drive.tokens.lock().unwrap().is_none() {
        return Err("Sign in to Google first".into());
    }
    if state.drive.job.lock().unwrap().running {
        return Ok(());
    }
    let (drive, db, indexer) = (state.drive.clone(), state.db.clone(), state.indexer.clone());
    std::thread::spawn(move || {
        if let Err(e) = gdrive::sync_all(&drive, &cfg, &db, &indexer) {
            eprintln!("[drive] sync: {e}");
        }
    });
    Ok(())
}

// ---- AI assistants --------------------------------------------------------------------------

/// Changes whenever another process (an AI app using `papergnome mcp`) writes the library.
#[tauri::command]
fn library_version(state: State<'_, AppState>) -> Res<i64> {
    state.db.lock().unwrap().query_row("PRAGMA data_version", [], |r| r.get(0)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn ai_status() -> Res<ai::AiStatus> {
    tauri::async_runtime::spawn_blocking(ai::status).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn ai_connect(target: String, on: bool) -> Res<ai::AiStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        ai::connect(&target, on)?;
        Ok(ai::status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn ai_organize_start(state: State<'_, AppState>, request: ai::OrganizeRequest) -> Res<()> {
    if cfg!(mobile) {
        return Err("Organising with AI needs the desktop app.".into());
    }
    ai::start(state.db.clone(), state.ai_job.clone(), request, state.data_dir.clone())
}

#[tauri::command]
fn ai_organize_status(state: State<'_, AppState>) -> ai::JobStatus {
    ai::job_status(&state.ai_job)
}

#[tauri::command]
fn ai_organize_cancel(state: State<'_, AppState>) {
    ai::cancel(&state.ai_job)
}

#[tauri::command]
fn ai_organize_clear(state: State<'_, AppState>) {
    ai::clear(&state.ai_job)
}

#[tauri::command]
fn ai_apply_plan(state: State<'_, AppState>, plan: ai::AiPlan) -> Res<ai::ApplyReport> {
    ai::apply(&state.db.lock().unwrap(), &plan)
}

// ---- handwriting & figures ------------------------------------------------------------------

#[tauri::command]
fn get_ink(state: State<'_, AppState>, paper_id: i64, surface: String) -> Res<Vec<ink::InkPage>> {
    ink::load(&state.db.lock().unwrap(), paper_id, &surface)
}

#[tauri::command]
fn save_ink(state: State<'_, AppState>, paper_id: i64, surface: String, page: i64, strokes: serde_json::Value) -> Res<()> {
    ink::save(&state.db.lock().unwrap(), paper_id, &surface, page, &strokes)
}

#[tauri::command]
fn delete_notebook_page(state: State<'_, AppState>, paper_id: i64, page: i64) -> Res<()> {
    ink::delete_notebook_page(&state.db.lock().unwrap(), paper_id, page)
}

/// Save a clipped figure (PNG bytes) into the paper's Focus folder, creating the folder if needed.
/// Headers: x-paper-id, x-page.
#[tauri::command]
fn save_figure(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> Res<String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected PNG bytes".into());
    };
    if !data.starts_with(b"\x89PNG") {
        return Err("expected a PNG image".into());
    }
    let header = |k: &str| request.headers().get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
    let paper_id = header("x-paper-id").ok_or("missing paper id")?;
    let page = header("x-page").unwrap_or(0);
    let c = state.db.lock().unwrap();
    let info = focus::info(&c, paper_id)?;
    let dir = match (info.state.as_str(), info.dir) {
        ("active", Some(d)) if std::path::Path::new(&d).exists() => PathBuf::from(d),
        _ => focus::create(&c, paper_id, &focus::root(&c, &state.focus_default)?)?,
    };
    let figs = dir.join("figures");
    std::fs::create_dir_all(&figs).map_err(|e| e.to_string())?;
    let mut n = 1;
    let path = loop {
        let p = figs.join(format!("p{page}-fig{n}.png"));
        if !p.exists() {
            break p;
        }
        n += 1;
    };
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    focus::sync(&c, paper_id, false)?;
    Ok(path.to_string_lossy().to_string())
}

// ---- reference tree ------------------------------------------------------------------------

#[tauri::command]
fn list_references(state: State<'_, AppState>, paper_id: i64) -> Res<refs::RefTree> {
    refs::list(&state.db.lock().unwrap(), paper_id)
}

/// Network: look the paper up in OpenAlex and store its references and citing papers.
#[tauri::command]
async fn fetch_references(state: State<'_, AppState>, paper_id: i64) -> Res<refs::RefTree> {
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || refs::fetch(&db, paper_id)).await.map_err(|e| e.to_string())?
}

/// Start downloading these open-access references in the background; poll `references_job`.
#[tauri::command]
fn download_references(state: State<'_, AppState>, paper_id: i64, ids: Vec<i64>) -> Res<()> {
    if refs::job_status().running {
        return Err("A download is already running".into());
    }
    let db = state.db.clone();
    let indexer = state.indexer.clone();
    *refs::JOB.lock().unwrap() = Some(refs::JobStatus { running: true, paper_id: Some(paper_id), total: ids.len(), ..Default::default() });
    std::thread::spawn(move || {
        if let Err(e) = refs::download(&db, &indexer, paper_id, &ids) {
            eprintln!("[refs] download: {e}");
            if let Some(j) = refs::JOB.lock().unwrap().as_mut() {
                j.running = false;
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn references_job() -> refs::JobStatus {
    refs::job_status()
}

#[tauri::command]
fn open_path(app: tauri::AppHandle, path: String) -> Res<()> {
    app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_path(app: tauri::AppHandle, path: String) -> Res<()> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

// ---- startup ---------------------------------------------------------------

fn init_state(data_dir: PathBuf, focus_default: PathBuf) -> Result<AppState, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&data_dir)?;
    let library_dir = data_dir.join("Library");
    std::fs::create_dir_all(&library_dir)?;

    let db = db::open(&data_dir.join("library.sqlite3"))?;
    let indexer = Indexer::start(db.clone());
    let mut watchers = Watchers::default();

    let folders = {
        let c = db.lock().unwrap();
        if library::managed_folder(&c)?.is_none() {
            library::add_folder(&c, &library_dir.to_string_lossy(), true, true)?;
        }
        library::list_folders(&c)?
    };
    for f in folders {
        if f.watch && f.reachable {
            watchers.watch(f.id, &f.path, indexer.clone());
        }
        indexer.request_scan(f.id); // catch up on changes made while closed
    }
    let drive = Arc::new(gdrive::Drive::new(&data_dir));
    gdrive::init_cache(&data_dir);
    Ok(AppState { db, drive, data_dir, ai_job: Default::default(), focus_default, indexer, watchers: Mutex::new(watchers) })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();
    // Desktop: a second launch (e.g. clicking a papergnome:// link) hands its URL to the running app.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            // Desktop: ~/Documents/PaperGnome/Focus, easy to open as an Obsidian vault. Phones: app storage.
            let focus_default = if cfg!(mobile) {
                data_dir.join("Focus")
            } else {
                app.path()
                    .document_dir()
                    .or_else(|_| app.path().home_dir().map(|h| h.join("Documents")))
                    .unwrap_or_else(|_| data_dir.clone())
                    .join("PaperGnome")
                    .join("Focus")
            };
            let state = init_state(data_dir, focus_default)?;
            // Auto-sync chosen Google Drive folders at start-up (desktop, signed in, any folders).
            if cfg!(desktop) {
                let has_folders = gdrive::synced(&state.db.lock().unwrap()).map(|f| !f.is_empty()).unwrap_or(false);
                if has_folders && state.drive.tokens.lock().unwrap().is_some() {
                    let _ = start_drive_sync(&state);
                }
            }
            // Installed builds register papergnome:// via their .desktop file; this covers dev and portable runs.
            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Err(e) = app.deep_link().register_all() {
                    eprintln!("[deep-link] {e}");
                }
            }
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            platform_info,
            list_folders,
            add_folder,
            remove_folder,
            scan_folder,
            scan_status,
            stats,
            list_papers,
            get_paper,
            patch_paper,
            import_files,
            import_bytes,
            list_collections,
            create_collection,
            rename_collection,
            delete_collection,
            add_to_collection,
            remove_from_collection,
            hide_paper,
            list_hidden,
            unhide,
            read_paper_file,
            list_annotations,
            add_annotation,
            update_annotation,
            delete_annotation,
            focus_info,
            make_focus,
            set_focus_state,
            sync_focus,
            get_focus_root,
            set_focus_root,
            drive_status,
            drive_set_client,
            drive_sign_in,
            drive_sign_out,
            local_file,
            drive_folders,
            drive_add_folder,
            drive_remove_folder,
            drive_sync,
            library_version,
            ai_status,
            ai_connect,
            ai_organize_start,
            ai_organize_status,
            ai_organize_cancel,
            ai_organize_clear,
            ai_apply_plan,
            get_ink,
            save_ink,
            delete_notebook_page,
            save_figure,
            list_references,
            fetch_references,
            download_references,
            references_job,
            open_path,
            reveal_path,
        ])
        .run(tauri::generate_context!())
        .expect("error while running PaperGnome");
}

#[cfg(test)]
mod tests {
    #[test]
    fn percent_decoding() {
        assert_eq!(super::percent_decode("Caf%C3%A9%20paper.pdf"), "Café paper.pdf");
        assert_eq!(super::percent_decode("100%"), "100%");
        assert_eq!(super::percent_decode("bad%zz"), "bad%zz");
    }
}
