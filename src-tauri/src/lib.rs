//! PaperGnome: a local-first paper organiser. The whole core runs in Rust so the
//! same code works on desktop and on phones.

mod db;
mod extract;
mod indexer;
mod library;
mod watcher;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

use db::Db;
use indexer::{Indexer, ScanStatus};
use library::{Folder, Paper, PaperPage, PaperPatch, PaperQuery, Res, Stats};
use watcher::Watchers;

struct AppState {
    db: Db,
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
}

// ---- commands --------------------------------------------------------------

#[tauri::command]
fn platform_info(state: State<'_, AppState>) -> Res<PlatformInfo> {
    Ok(PlatformInfo {
        mobile: cfg!(mobile),
        os: std::env::consts::OS,
        library_dir: state.managed_dir()?.1.to_string_lossy().to_string(),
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

#[tauri::command]
fn open_path(app: tauri::AppHandle, path: String) -> Res<()> {
    app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_path(app: tauri::AppHandle, path: String) -> Res<()> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

// ---- startup ---------------------------------------------------------------

fn init_state(data_dir: PathBuf) -> Result<AppState, Box<dyn std::error::Error>> {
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
    Ok(AppState { db, indexer, watchers: Mutex::new(watchers) })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let state = init_state(app.path().app_data_dir()?)?;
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
