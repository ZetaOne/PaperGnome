// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `papergnome organize …` / `papergnome export` run without opening a window.
    if let Some(code) = papergnome_lib::cli::run_if_cli() {
        std::process::exit(code);
    }
    papergnome_lib::run()
}
