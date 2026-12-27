// SPDX-License-Identifier: GPL-3.0-or-later
// File: velocitystore/src-tauri/src/xbps.rs
// Safe CLI wrapper around Void Linux XBPS tools (replaces fabricated libxbps FFI).

use serde::Serialize;
use std::process::Command;
use std::thread;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug)]
pub struct ProgressPayload {
    pub package: String,
    pub action: String,
    pub percentage: i32,
}

#[derive(Serialize, Clone, Debug)]
pub struct InstalledPkgInfo {
    pub name: String,
    pub version: String,
}

fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

#[tauri::command]
pub fn list_installed_packages() -> Result<Vec<InstalledPkgInfo>, String> {
    let output = Command::new("xbps-query")
        .arg("-l")
        .output()
        .map_err(|e| format!("Failed to invoke xbps-query: {}", e))?;

    if !output.status.success() {
        return Err(format!("xbps-query exited with status {}", output.status));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut pkgs = Vec::new();
    for line in stdout.lines() {
        // Format: "ii pkgname-version   description"
        let mut parts = line.split_whitespace();
        let _state = parts.next();
        if let Some(pkgver) = parts.next() {
            if let Some((name, version)) = pkgver.rsplit_once('-') {
                pkgs.push(InstalledPkgInfo {
                    name: name.to_string(),
                    version: version.to_string(),
                });
            }
        }
    }
    Ok(pkgs)
}

#[tauri::command]
pub fn install_package(app_handle: AppHandle, pkg_name: String) -> Result<bool, String> {
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!("Invalid package name: {}", pkg_name));
    }

    thread::spawn(move || {
        let _ = app_handle.emit(
            "xbps-progress",
            ProgressPayload {
                package: pkg_name.clone(),
                action: "installing".to_string(),
                percentage: 25,
            },
        );

        let result = Command::new("pkexec")
            .args(["xbps-install", "-Sy", "--", &pkg_name])
            .status();

        match result {
            Ok(status) if status.success() => {
                let _ = app_handle.emit(
                    "xbps-progress",
                    ProgressPayload {
                        package: pkg_name.clone(),
                        action: "complete".to_string(),
                        percentage: 100,
                    },
                );
                let _ = app_handle.emit("xbps-complete", pkg_name);
            }
            Ok(status) => {
                let _ = app_handle.emit(
                    "xbps-error",
                    format!("xbps-install failed for {} (exit {})", pkg_name, status),
                );
            }
            Err(e) => {
                let _ = app_handle.emit(
                    "xbps-error",
                    format!("Failed to invoke xbps-install for {}: {}", pkg_name, e),
                );
            }
        }
    });

    Ok(true)
}

#[tauri::command]
pub fn remove_package(app_handle: AppHandle, pkg_name: String) -> Result<bool, String> {
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!("Invalid package name: {}", pkg_name));
    }

    thread::spawn(move || {
        let _ = app_handle.emit(
            "xbps-progress",
            ProgressPayload {
                package: pkg_name.clone(),
                action: "removing".to_string(),
                percentage: 25,
            },
        );

        let result = Command::new("pkexec")
            .args(["xbps-remove", "-y", "--", &pkg_name])
            .status();

        match result {
            Ok(status) if status.success() => {
                let _ = app_handle.emit(
                    "xbps-progress",
                    ProgressPayload {
                        package: pkg_name.clone(),
                        action: "complete".to_string(),
                        percentage: 100,
                    },
                );
                let _ = app_handle.emit("xbps-complete", pkg_name);
            }
            Ok(status) => {
                let _ = app_handle.emit(
                    "xbps-error",
                    format!("xbps-remove failed for {} (exit {})", pkg_name, status),
                );
            }
            Err(e) => {
                let _ = app_handle.emit(
                    "xbps-error",
                    format!("Failed to invoke xbps-remove for {}: {}", pkg_name, e),
                );
            }
        }
    });

    Ok(true)
}
