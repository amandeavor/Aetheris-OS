// SPDX-License-Identifier: GPL-3.0-or-later
// File: velocitystore/src-tauri/src/main.rs
// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appstream;
mod flatpak;
mod xbps;

use std::path::Path;
use std::process::Command;

#[tauri::command]
pub fn check_bottles_installed() -> bool {
    Command::new("which")
        .arg("bottles-cli")
        .status()
        .map_or(false, |s| s.success())
}

#[tauri::command]
pub fn create_default_bottle() -> Result<bool, String> {
    let list_output = Command::new("bottles-cli")
        .arg("list")
        .output()
        .map_err(|e| format!("Failed to run bottles-cli: {}", e))?;

    let list_str = String::from_utf8_lossy(&list_output.stdout);
    if list_str.contains("AetherisDefault") {
        return Ok(true);
    }

    let status = Command::new("bottles-cli")
        .args(["new", "--name", "AetherisDefault", "--env", "gaming"])
        .status()
        .map_err(|e| format!("Failed to create bottle: {}", e))?;

    if !status.success() {
        return Err("bottles-cli new command failed".into());
    }

    Ok(true)
}

#[tauri::command]
pub fn run_with_bottles(exe_path: String) -> Result<bool, String> {
    let path = Path::new(&exe_path);
    if !path.is_absolute() {
        return Err("Executable path must be an absolute path".into());
    }
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("Failed to resolve executable path: {}", e))?;
    if !canonical.is_file() {
        return Err("Executable path must resolve to a regular file".into());
    }
    let ext = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("exe") | Some("msi")) {
        return Err("Only .exe and .msi files are allowed".into());
    }

    create_default_bottle()?;

    let status = Command::new("bottles-cli")
        .args(["run", "-b", "AetherisDefault", "-e"])
        .arg(&canonical)
        .status()
        .map_err(|e| format!("Failed to execute bottles-cli: {}", e))?;

    if !status.success() {
        return Err("Failed to launch application with bottles-cli".into());
    }

    Ok(true)
}

fn main() {
    std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    std::env::set_var("WEBKIT_CACHE_MODEL", "document-viewer");

    std::thread::spawn(|| {
        if let Err(e) = appstream::update_appstream_index() {
            eprintln!("Failed to initialize AppStream index: {}", e);
        }
    });

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            flatpak::get_flatpak_permissions,
            flatpak::save_flatpak_permissions,
            xbps::install_package,
            xbps::remove_package,
            xbps::list_installed_packages,
            check_bottles_installed,
            create_default_bottle,
            run_with_bottles
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
