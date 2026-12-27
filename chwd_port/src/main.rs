// SPDX-License-Identifier: GPL-3.0-or-later
// File: chwd_port/src/main.rs
use chwd_port::install_engine;
use chwd_port::pci_profile::{
    self, find_matching_profile, find_matching_usb_profile, DriverProfile,
};
use chwd_port::pci_scan;
use std::env;
use std::fs;
use std::process::Command;

const DEFAULT_SYSTEM_PROFILE_DIR: &str = "/usr/share/chwd/profiles/pci";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ChassisType {
    Notebook,
    Desktop,
}

#[derive(Debug, Default)]
struct CliOptions {
    autoconfigure: bool,
    list_only: bool,
    dry_run: bool,
    profiles_dir: Option<String>,
}

fn parse_args() -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--autoconfigure" | "-a" => opts.autoconfigure = true,
            "--list" | "-l" => opts.list_only = true,
            "--dry-run" | "-n" => opts.dry_run = true,
            "--profiles" => {
                let dir = args
                    .next()
                    .ok_or_else(|| "--profiles requires a directory argument".to_string())?;
                opts.profiles_dir = Some(dir);
            }
            "--help" | "-h" => {
                println!(
                    "Usage: chwd_port [--autoconfigure | --list] [--dry-run] [--profiles DIR]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("Unknown argument: {}", other)),
        }
    }
    Ok(opts)
}

fn is_hex_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 8 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn detect_chassis_type() -> ChassisType {
    if let Ok(chassis_str) = fs::read_to_string("/sys/class/dmi/id/chassis_type") {
        if let Ok(val) = chassis_str.trim().parse::<i32>() {
            if matches!(val, 8 | 9 | 10 | 11 | 14 | 30 | 31 | 32) {
                return ChassisType::Notebook;
            }
        }
    }
    ChassisType::Desktop
}

fn get_device_name(address: &str) -> String {
    let path = format!("/sys/bus/pci/devices/{}/uevent", address);
    if let Ok(uevent) = fs::read_to_string(&path) {
        for line in uevent.lines() {
            if let Some(id) = line.strip_prefix("PCI_ID=") {
                return id.to_string();
            }
        }
    }
    String::new()
}

fn run_hook(label: &str, cmd: &str, dry_run: bool) -> Result<(), String> {
    if dry_run {
        println!("  [dry-run] Would run {} hook", label);
        return Ok(());
    }
    let status = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .status()
        .map_err(|e| format!("Failed to spawn {} hook: {}", label, e))?;
    if !status.success() {
        return Err(format!("{} hook failed with status {}", label, status));
    }
    Ok(())
}

fn apply_profile_with_options(
    profile_name: &str,
    profile: &DriverProfile,
    is_notebook: bool,
    is_pci_gpu: bool,
    dev_vendor: &str,
    dev_device: &str,
    dry_run: bool,
) -> Result<(), String> {
    if let Some(ref pre_cmd) = profile.pre_install {
        println!("  Executing pre-install hook for {}...", profile_name);
        run_hook("pre-install", pre_cmd, dry_run)?;
    }

    let mut packages: Vec<String> = profile
        .packages
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();

    let mut services: Vec<String> = profile
        .services
        .as_ref()
        .map(|s| s.split_whitespace().map(|s| s.to_string()).collect())
        .unwrap_or_default();

    if is_notebook && is_pci_gpu {
        if !packages.contains(&"switcheroo-control".to_string()) {
            packages.push("switcheroo-control".to_string());
        }
        if !services.contains(&"switcheroo-control".to_string()) {
            services.push("switcheroo-control".to_string());
        }

        if is_hex_id(dev_vendor) && is_hex_id(dev_device) {
            let v = dev_vendor.to_lowercase();
            let d = dev_device.to_lowercase();
            let rule_path = format!("/etc/udev/rules.d/80-prime-offload-{}-{}.rules", v, d);
            let rules_content = format!(
                "# Configure PRIME offload for discrete GPU ({}:{})\nACTION==\"add\", SUBSYSTEM==\"pci\", ATTR{{vendor}}==\"0x{}\", ATTR{{device}}==\"0x{}\", ATTR{{power/control}}=\"auto\"\n",
                v, d, v, d
            );
            if dry_run {
                println!("  [dry-run] Would write udev rule {}", rule_path);
            } else {
                fs::create_dir_all("/etc/udev/rules.d")
                    .map_err(|e| format!("Failed to create /etc/udev/rules.d: {}", e))?;
                fs::write(&rule_path, rules_content)
                    .map_err(|e| format!("Failed to write {}: {}", rule_path, e))?;
            }
        } else {
            eprintln!("  Warning: Skipping udev rule due to invalid hex IDs.");
        }
    }

    println!("  Packages: {:?}", packages);
    if !services.is_empty() {
        println!("  Services: {:?}", services);
    }

    install_engine::apply_profile(&packages, &services, dry_run)?;
    println!("  Successfully applied driver profile {}.", profile_name);

    if let Some(ref post_cmd) = profile.post_install {
        println!("  Executing post-install hook for {}...", profile_name);
        run_hook("post-install", post_cmd, dry_run)?;
    }

    Ok(())
}

fn is_gpu_profile(profile: &DriverProfile) -> bool {
    profile
        .class_ids
        .as_ref()
        .map_or(false, |c| c.iter().any(|id| id == "0300" || id == "0302"))
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(2);
        }
    };

    println!("Aetheris OS Hardware Detection Module (chwd_port)");

    let chassis = detect_chassis_type();
    let is_notebook = chassis == ChassisType::Notebook;
    println!("Detected Chassis Type: {:?}", chassis);

    let pci_devices = match pci_scan::scan_pci_bus() {
        Ok(devs) => devs,
        Err(e) => {
            eprintln!("Failed to scan PCI bus: {}", e);
            std::process::exit(1);
        }
    };
    let usb_devices = pci_scan::scan_usb_bus().unwrap_or_default();

    println!(
        "Detected {} PCI devices and {} USB devices.",
        pci_devices.len(),
        usb_devices.len()
    );

    let profile_dir = opts
        .profiles_dir
        .as_deref()
        .unwrap_or(DEFAULT_SYSTEM_PROFILE_DIR);
    let profiles: Vec<(String, DriverProfile)> = match pci_profile::load_profiles(profile_dir) {
        Ok(p) if !is_notebook => p
            .into_iter()
            .filter(|(name, _)| !name.ends_with(".prime"))
            .collect(),
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to load profiles from {}: {}", profile_dir, e);
            std::process::exit(1);
        }
    };

    println!(
        "Loaded {} driver profiles from {}.",
        profiles.len(),
        profile_dir
    );

    let mut failures = 0usize;
    let should_apply = opts.autoconfigure && !opts.list_only;

    for dev in &pci_devices {
        let device_name = get_device_name(&dev.address);
        let name_to_match = if device_name.is_empty() {
            &dev.device_id
        } else {
            &device_name
        };

        if let Some((profile_name, profile)) = find_matching_profile(dev, &profiles, name_to_match)
        {
            let mut selected_name = profile_name;
            let mut selected_profile = profile;
            let gpu = is_gpu_profile(&selected_profile);

            if is_notebook && gpu {
                let prime_name = format!("{}.prime", selected_name);
                if let Some((_, prime_prof)) = profiles.iter().find(|(name, _)| name == &prime_name)
                {
                    selected_name = prime_name;
                    selected_profile = prime_prof.clone();
                }
            }

            println!(
                "PCI {} ({}:{}, class {}) -> {} ({})",
                dev.address,
                dev.vendor_id,
                dev.device_id,
                dev.class_id,
                selected_name,
                selected_profile.desc
            );

            if should_apply {
                if let Err(e) = apply_profile_with_options(
                    &selected_name,
                    &selected_profile,
                    is_notebook,
                    gpu,
                    &dev.vendor_id,
                    &dev.device_id,
                    opts.dry_run,
                ) {
                    eprintln!("  Error: {}", e);
                    failures += 1;
                }
            }
        }
    }

    for dev in &usb_devices {
        if let Some((profile_name, profile)) = find_matching_usb_profile(dev, &profiles) {
            println!(
                "USB {} ({}:{}) -> {} ({})",
                dev.address, dev.vendor_id, dev.product_id, profile_name, profile.desc
            );

            if should_apply {
                if let Err(e) = apply_profile_with_options(
                    &profile_name,
                    &profile,
                    false,
                    false,
                    &dev.vendor_id,
                    &dev.product_id,
                    opts.dry_run,
                ) {
                    eprintln!("  Error: {}", e);
                    failures += 1;
                }
            }
        }
    }

    if failures > 0 {
        eprintln!("Completed with {} failure(s).", failures);
        std::process::exit(1);
    }
}
