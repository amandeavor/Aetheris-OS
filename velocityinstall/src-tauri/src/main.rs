// SPDX-License-Identifier: GPL-3.0-or-later
// File: velocityinstall/src-tauri/src/main.rs
// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod partition;

use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

fn append_install_log(msg: &str) {
    let _ = fs::create_dir_all("/var/log");
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open("/var/log/aetheris-install.log")
    {
        let _ = writeln!(file, "{}", msg);
    }
}

#[derive(Deserialize)]
struct AutoInstallConfig {
    install: InstallConfig,
    #[allow(dead_code)]
    user: UserConfig,
}

#[derive(Deserialize)]
struct InstallConfig {
    target_disk: String,
    partition_strategy: String,
    encryption: bool,
    encryption_passphrase: Option<String>,
    wipe: bool,
    #[serde(default)]
    confirm_unattended_wipe: bool,
    locale: String,
    timezone: String,
}

#[derive(Deserialize)]
struct UserConfig {
    #[allow(dead_code)]
    username: String,
    #[allow(dead_code)]
    password_hash: String,
}

fn check_and_run_autoinstall() {
    let autoinstall_path = Path::new("/boot/autoinstall.toml");
    if !autoinstall_path.exists() {
        return;
    }

    let content = match fs::read_to_string(autoinstall_path) {
        Ok(c) => c,
        Err(e) => {
            append_install_log(&format!("Failed to read autoinstall.toml: {}", e));
            return;
        }
    };

    let config = match toml::from_str::<AutoInstallConfig>(&content) {
        Ok(c) => c,
        Err(e) => {
            append_install_log(&format!("Failed to parse autoinstall.toml: {}", e));
            return;
        }
    };

    // Fail closed: never wipe a disk unattended unless both flags are explicitly true.
    if !config.install.confirm_unattended_wipe || !config.install.wipe {
        append_install_log(
            "autoinstall.toml ignored: both wipe and confirm_unattended_wipe must be explicitly true.",
        );
        eprintln!(
            "VelocityInstall: Ignoring /boot/autoinstall.toml because wipe/confirm_unattended_wipe are not both true."
        );
        return;
    }

    if !config.install.target_disk.starts_with("/dev/") || config.install.target_disk.contains("..") {
        append_install_log(&format!(
            "autoinstall.toml rejected: invalid target_disk '{}'",
            config.install.target_disk
        ));
        return;
    }

    append_install_log(&format!(
        "Starting unattended installation: disk={} locale={} timezone={} wipe={}",
        config.install.target_disk,
        config.install.locale,
        config.install.timezone,
        config.install.wipe
    ));

    let layout_res = partition::create_partition_layout(
        config.install.target_disk.clone(),
        if config.install.encryption {
            config.install.encryption_passphrase.clone()
        } else {
            None
        },
    );

    match layout_res {
        Ok(res) => {
            append_install_log("Partitioning complete.");
            if config.install.partition_strategy == "btrfs" {
                if let Err(e) = partition::create_btrfs_subvolumes(res.root_device, "/mnt".to_string()) {
                    append_install_log(&format!("Btrfs subvolume setup failed: {}", e));
                    std::process::exit(1);
                }
            }
            append_install_log("Unattended partitioning completed.");
        }
        Err(e) => {
            append_install_log(&format!("Silent autoinstall failed: {}", e));
            std::process::exit(1);
        }
    }
}

#[tauri::command]
fn reboot_system() -> Result<(), String> {
    let status = Command::new("reboot")
        .status()
        .map_err(|e| format!("Failed to trigger reboot: {}", e))?;
    if !status.success() {
        return Err(format!("reboot exited with status {}", status));
    }
    Ok(())
}

fn main() {
    check_and_run_autoinstall();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            partition::get_disks,
            partition::create_partition_layout,
            partition::create_btrfs_subvolumes,
            partition::check_bitlocker,
            partition::resize_ntfs_partition,
            reboot_system
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
