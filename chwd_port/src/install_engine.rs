// SPDX-License-Identifier: GPL-3.0-or-later
// File: chwd_port/src/install_engine.rs
use std::path::Path;
use std::process::Command;

pub fn is_valid_package_name(pkg: &str) -> bool {
    !pkg.is_empty()
        && !pkg.starts_with('-')
        && pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

pub fn is_valid_service_name(service: &str) -> bool {
    !service.is_empty()
        && service != "."
        && service != ".."
        && !service.contains('/')
        && !service.contains('\\')
        && service
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn apply_profile(
    packages: &[String],
    services: &[String],
    dry_run: bool,
) -> Result<(), String> {
    for pkg in packages {
        if !is_valid_package_name(pkg) {
            return Err(format!("Invalid package name: {}", pkg));
        }
    }
    for service in services {
        if !is_valid_service_name(service) {
            return Err(format!("Invalid runit service name: {}", service));
        }
    }

    if dry_run {
        if !packages.is_empty() {
            println!(
                "  [dry-run] Would run: xbps-install -Sy -- {}",
                packages.join(" ")
            );
        }
        for service in services {
            println!(
                "  [dry-run] Would enable runit service: /etc/sv/{} -> /var/service/{}",
                service, service
            );
        }
        return Ok(());
    }

    if !packages.is_empty() {
        let mut cmd = Command::new("xbps-install");
        cmd.args(["-Sy", "--"]);
        cmd.args(packages);
        let status = cmd
            .status()
            .map_err(|e| format!("Failed to invoke xbps-install: {}", e))?;
        if !status.success() {
            return Err(format!("xbps-install exited with status {}", status));
        }
    }

    for service in services {
        let sv_path = format!("/etc/sv/{}", service);
        let run_path = format!("/var/service/{}", service);

        if Path::new(&sv_path).is_dir() {
            #[cfg(unix)]
            {
                if let Err(e) = std::os::unix::fs::symlink(&sv_path, &run_path) {
                    if e.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(format!("Failed to enable runit service {}: {}", service, e));
                    }
                }
            }
            #[cfg(not(unix))]
            {
                let _ = (&sv_path, &run_path);
                return Err("Enabling runit services is only supported on Unix systems".into());
            }
        } else {
            eprintln!(
                "  Warning: runit service directory {} not found; skipping enablement.",
                sv_path
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_package_names() {
        assert!(is_valid_package_name("mesa-vulkan-radeon"));
        assert!(is_valid_package_name("linux-firmware-intel"));
        assert!(!is_valid_package_name(""));
        assert!(!is_valid_package_name("foo; rm -rf /"));
        assert!(!is_valid_package_name("../evil"));
    }

    #[test]
    fn validates_service_names() {
        assert!(is_valid_service_name("switcheroo-control"));
        assert!(is_valid_service_name("nvidia-persistenced"));
        assert!(!is_valid_service_name(""));
        assert!(!is_valid_service_name(".."));
        assert!(!is_valid_service_name("../dbus"));
        assert!(!is_valid_service_name("foo/bar"));
    }
}
