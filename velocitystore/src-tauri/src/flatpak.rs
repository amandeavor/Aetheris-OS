// SPDX-License-Identifier: GPL-3.0-or-later
// File: velocitystore/src-tauri/src/flatpak.rs
// Safe Flatpak override INI manager with strict app_id validation.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FlatpakPermissions {
    pub app_id: String,
    pub filesystems: HashMap<String, bool>,
    pub sockets: HashMap<String, bool>,
    pub devices: HashMap<String, bool>,
}

fn is_valid_app_id(app_id: &str) -> bool {
    if app_id == "global" {
        return true;
    }
    !app_id.is_empty()
        && !app_id.starts_with('.')
        && !app_id.contains('/')
        && !app_id.contains('\\')
        && !app_id.contains("..")
        && app_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn get_override_path(app_id: &str, is_system: bool) -> Result<PathBuf, String> {
    if !is_valid_app_id(app_id) {
        return Err(format!("Invalid Flatpak app_id: {}", app_id));
    }
    if is_system {
        Ok(PathBuf::from("/var/lib/flatpak/overrides").join(app_id))
    } else {
        let home = std::env::var("HOME")
            .map_err(|_| "HOME environment variable is not set".to_string())?;
        Ok(PathBuf::from(home)
            .join(".local/share/flatpak/overrides")
            .join(app_id))
    }
}

#[tauri::command]
pub fn get_flatpak_permissions(
    app_id: String,
    is_system: bool,
) -> Result<FlatpakPermissions, String> {
    let path = get_override_path(&app_id, is_system)?;
    let mut perms = FlatpakPermissions {
        app_id,
        filesystems: HashMap::new(),
        sockets: HashMap::new(),
        devices: HashMap::new(),
    };

    if !path.exists() {
        return Ok(perms);
    }

    let content = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read flatpak override file: {}", e))?;

    let mut current_section = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].to_string();
            continue;
        }
        if current_section == "Context" {
            if let Some((k, v)) = trimmed.split_once('=') {
                let target = match k.trim() {
                    "filesystems" => &mut perms.filesystems,
                    "sockets" => &mut perms.sockets,
                    "devices" => &mut perms.devices,
                    _ => continue,
                };
                for item in v.trim().split(';').filter(|s| !s.is_empty()) {
                    if let Some(stripped) = item.strip_prefix('!') {
                        target.insert(stripped.to_string(), false);
                    } else {
                        target.insert(item.to_string(), true);
                    }
                }
            }
        }
    }

    Ok(perms)
}

fn format_override_list(map: &HashMap<String, bool>) -> String {
    let mut entries: Vec<(&String, &bool)> = map.iter().collect();
    entries.sort_by_key(|(k, _)| k.as_str());
    let mut out = String::new();
    for (name, allowed) in entries {
        if *allowed {
            out.push_str(&format!("{};", name));
        } else {
            out.push_str(&format!("!{};", name));
        }
    }
    out
}

#[tauri::command]
pub fn save_flatpak_permissions(perms: FlatpakPermissions, is_system: bool) -> Result<bool, String> {
    let path = get_override_path(&perms.app_id, is_system)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create override directories: {}", e))?;
    }

    // Preserve unknown sections and unknown [Context] keys from existing file.
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut preserved_lines: Vec<String> = Vec::new();
    let mut current_section = String::new();

    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].to_string();
            if current_section != "Context" {
                preserved_lines.push(line.to_string());
            }
            continue;
        }
        if current_section == "Context" {
            if let Some((k, _)) = trimmed.split_once('=') {
                if matches!(k.trim(), "filesystems" | "sockets" | "devices") {
                    continue;
                }
            }
            if !trimmed.is_empty() {
                preserved_lines.push(line.to_string());
            }
        } else if !trimmed.is_empty() {
            preserved_lines.push(line.to_string());
        }
    }

    let mut output = String::from("[Context]\n");
    if !perms.filesystems.is_empty() {
        output.push_str(&format!(
            "filesystems={}\n",
            format_override_list(&perms.filesystems)
        ));
    }
    if !perms.sockets.is_empty() {
        output.push_str(&format!("sockets={}\n", format_override_list(&perms.sockets)));
    }
    if !perms.devices.is_empty() {
        output.push_str(&format!("devices={}\n", format_override_list(&perms.devices)));
    }
    for line in preserved_lines {
        if line.starts_with('[') && !output.ends_with("\n\n") {
            output.push('\n');
        }
        output.push_str(&line);
        output.push('\n');
    }

    fs::write(&path, output)
        .map_err(|e| format!("Failed to write flatpak override file: {}", e))?;

    Ok(true)
}
