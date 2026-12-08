//! `Launcher.exe`: opens the setup launcher (`tools/launcher/launcher.ps1`) as a normal Windows
//! application, without a console window.
#![windows_subsystem = "windows"]

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SCRIPT: &str = "tools/launcher/launcher.ps1";

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn error_box(text: &str) {
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (wide(text), wide("Pathway to Glory: Reforged"));
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call.
    unsafe { MessageBoxW(core::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x10) };
}

/// Looks for the script next to the exe (release download) and in the folders above it
/// (a source checkout runs `ptg_reforged/target/release/launcher.exe`).
fn find_script(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir.ancestors().take(5).map(|d| d.join(SCRIPT)).find(|p| p.is_file())
}

fn main() {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_dir = exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let Some(script) = find_script(&exe_dir) else {
        error_box(&format!("Could not find {SCRIPT} next to Launcher.exe.\n\nPlease extract the whole download again."));
        return;
    };
    let windir = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let powershell = windir.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let spawned = Command::new(&powershell)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-STA", "-WindowStyle", "Hidden", "-File"])
        .arg(&script)
        .env("PTG_LAUNCHER_EXE", &exe)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(e) = spawned {
        error_box(&format!("Could not start Windows PowerShell ({}):\n{e}", powershell.display()));
    }
}
