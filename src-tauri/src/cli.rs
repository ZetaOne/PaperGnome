//! Command-line mode, for scripts and AI assistants:
//!
//!   papergnome organize plan.json [--dry-run] [--data-dir DIR]
//!   papergnome export [-o library.json] [--data-dir DIR]
//!   papergnome --help
//!
//! Anything else (including no arguments) starts the normal app.

use std::path::PathBuf;

use crate::{db, indexer::Indexer, plan};

const HELP: &str = "\
PaperGnome command line

USAGE:
  papergnome                              Start the app
  papergnome export [-o FILE]             Write the library (folders, collections, items) as JSON
  papergnome organize PLAN.json           Apply a library plan (link folders, hide personal files,
                                          file items into collections, fix metadata)
  papergnome organize PLAN.json --dry-run Check a plan without changing anything
  papergnome mcp [--read-only]            Serve the library to AI apps over MCP (stdio). Add it to the
                                          Claude desktop app, Claude Code or Codex, or use the app's
                                          'Organise with AI' > 'Connect apps' to do it for you

OPTIONS:
  --data-dir DIR   Use a library other than the default one
  -h, --help       Show this help

The plan format is documented in docs/organize-with-claude.md.
Close the PaperGnome window before `organize`, or reopen it afterwards to see the changes.
";

/// Where the app keeps its library (mirrors Tauri's app_data_dir for identifier `app.papergnome`).
pub fn default_data_dir() -> PathBuf {
    let id = "app.papergnome";
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support").join(id)
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home).join(id)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"))
            .join(id)
    }
}

/// Returns Some(exit code) if the arguments asked for a CLI command, None to start the app.
pub fn run_if_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first()?.as_str();
    if !matches!(cmd, "organize" | "export" | "mcp" | "-h" | "--help" | "help") {
        return None;
    }
    Some(match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("papergnome: {e}");
            1
        }
    })
}

fn flag_value(args: &[String], names: &[&str]) -> Option<String> {
    args.iter().position(|a| names.contains(&a.as_str())).and_then(|i| args.get(i + 1)).cloned()
}

fn run(args: &[String]) -> Result<(), String> {
    let cmd = args[0].as_str();
    if matches!(cmd, "-h" | "--help" | "help") {
        print!("{HELP}");
        return Ok(());
    }
    let data_dir = flag_value(args, &["--data-dir"]).map(PathBuf::from).unwrap_or_else(default_data_dir);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let db = db::open(&data_dir.join("library.sqlite3")).map_err(|e| e.to_string())?;

    match cmd {
        "export" => {
            let out = serde_json::to_string_pretty(&plan::export(&db)?).map_err(|e| e.to_string())?;
            match flag_value(args, &["-o", "--output"]) {
                Some(path) => {
                    std::fs::write(&path, out).map_err(|e| e.to_string())?;
                    eprintln!("Wrote {path}");
                }
                None => println!("{out}"),
            }
            Ok(())
        }
        "organize" => {
            let path = args.get(1).filter(|a| !a.starts_with('-')).ok_or("organize needs a plan file")?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let plan: plan::Plan = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            let dry = args.iter().any(|a| a == "--dry-run");
            let indexer = Indexer::start(db.clone());
            let report = plan::apply(&db, &indexer, &plan, dry, &|msg| eprintln!("{msg}"))?;
            println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            Ok(())
        }
        "mcp" => crate::mcp::serve(db, args.iter().any(|a| a == "--read-only")),
        _ => unreachable!(),
    }
}
