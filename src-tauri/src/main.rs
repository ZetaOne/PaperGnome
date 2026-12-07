// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `papergnome organize …` / `papergnome export` run without opening a window.
    if let Some(code) = papergnome_lib::cli::run_if_cli() {
        std::process::exit(code);
    }
    // WebKitGTK's DMA-BUF GPU renderer aborts at start ("Could not create GBM EGL display")
    // with some NVIDIA setups, e.g. after a driver update before a reboot. The fallback
    // renderer is reliable and fast enough for this app. Users can still opt back in by
    // setting the variable themselves.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: single-threaded here, before Tauri or WebKit start any threads.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    papergnome_lib::run()
}
