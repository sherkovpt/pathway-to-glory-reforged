//! Command-line modes used by the launcher (`Launcher.bat`). They run before any window is opened.
//!
//! ```text
//! PathwayToGloryReforged.exe --check-data <data.pak>
//! PathwayToGloryReforged.exe --generate-hd --realesrgan <dir> [--out <dir>] [--work <dir>] [--batch <files>]
//! ```
//! Output is line based so the launcher can parse it: `PROGRESS <done> <total> <work done> <work total>`
//! (images, then Real-ESRGAN work in padded source pixels, used for the time estimate), `OK ...`, `ERROR ...`.

use crate::assets::gamedata::GameDatabase;
use crate::assets::pak::PakArchive;
use crate::assets::tee::TeeLevel;
use crate::hd_pipeline::{self, HdOptions};
use std::io::Write;
use std::path::PathBuf;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Returns `Some(exit_code)` when a command-line mode ran, `None` to start the game normally.
pub fn run_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        say(&format!("Pathway to Glory: Reforged {}", env!("CARGO_PKG_VERSION")));
        return Some(0);
    }
    if let Some(path) = arg_value(&args, "--check-data") {
        return Some(check_data(&path));
    }
    if args.iter().any(|a| a == "--generate-hd") {
        return Some(generate_hd(&args));
    }
    None
}

/// Verifies that `path` is a Pathway to Glory `data.pak` the engine can play.
fn check_data(path: &str) -> i32 {
    let pak = match PakArchive::open(path) {
        Ok(p) => p,
        Err(e) => {
            say(&format!("ERROR {e}"));
            return 2;
        }
    };
    if pak.read_text("data/database.txt").is_none() {
        say("ERROR this archive does not contain data/database.txt (not a Pathway to Glory data.pak)");
        return 2;
    }
    let db = GameDatabase::load(&pak);
    let mut levels: Vec<String> = db.sp_missions.iter().map(|m| m.level_file.clone()).collect();
    levels.extend(db.mp_maps.iter().map(|m| m.level_file.clone()));
    let missing: Vec<&String> = levels
        .iter()
        .filter(|f| pak.read_path(&format!("levels/{f}")).and_then(|raw| TeeLevel::parse(f, &raw)).is_none())
        .collect();
    if db.sp_missions.len() != 14 || !missing.is_empty() {
        say(&format!(
            "ERROR incomplete game data: {} campaign missions, unreadable levels {:?}",
            db.sp_missions.len(),
            missing
        ));
        return 2;
    }
    say(&format!("OK {} files, {} campaign missions, {} skirmish maps", pak.entries.len(), db.sp_missions.len(), db.mp_maps.len()));
    0
}

fn progress_line(p: &hd_pipeline::HdProgress) -> String {
    format!("PROGRESS {} {} {} {}", p.frames_done, p.frames_total, p.work_done, p.work_total)
}

/// Generates the HD overrides in batches, reporting progress after each one. Resumable.
fn generate_hd(args: &[String]) -> i32 {
    let Some(esr) = arg_value(args, "--realesrgan") else {
        say("ERROR --realesrgan <folder> is required");
        return 2;
    };
    let pak = match PakArchive::locate_and_open() {
        Ok(p) => p,
        Err(e) => {
            say(&format!("ERROR {e}"));
            return 2;
        }
    };
    let db = GameDatabase::load(&pak);
    let out = arg_value(args, "--out").map(PathBuf::from).unwrap_or_else(|| exe_dir().join("assets_hd").join("overrides"));
    let work = arg_value(args, "--work").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("ptg_reforged_hd_work"));
    let mut opts = HdOptions::new(PathBuf::from(esr), out, work);
    opts.limit = arg_value(args, "--batch").and_then(|s| s.parse().ok()).unwrap_or(100).max(1);

    let mut p = match hd_pipeline::run(&pak, &db, &opts, true) {
        Ok(p) => p,
        Err(e) => {
            say(&format!("ERROR {e}"));
            return 1;
        }
    };
    say(&progress_line(&p));
    // A small first batch gives the launcher a time estimate within a minute or two, even on slow GPUs.
    let batch = opts.limit;
    opts.limit = batch.min(20);
    while p.frames_done < p.frames_total {
        p = match hd_pipeline::run(&pak, &db, &opts, false) {
            Ok(p) => p,
            Err(e) => {
                say(&format!("ERROR {e}"));
                return 1;
            }
        };
        say(&progress_line(&p));
        opts.limit = batch;
        if p.written == 0 {
            say("ERROR Real-ESRGAN produced no output for the remaining files");
            return 1;
        }
    }
    say(&format!("OK {} HD frames in {}", p.frames_total, opts.out_root.display()));
    0
}
