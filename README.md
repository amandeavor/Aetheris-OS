<div align="center">

<img src="docs/assets/aetheris-social-preview.jpg" alt="Aetheris OS: Void Linux, Rust, and Wayland" width="100%" />

# Aetheris OS

**A focused, experimental desktop system built on Void Linux.**

[![Base OS: Void Linux](https://img.shields.io/badge/base-Void%20Linux-478061?logo=linux&logoColor=white)](https://voidlinux.org/)
[![Init: runit](https://img.shields.io/badge/init-runit-black)](http://smarden.org/runit/)
[![Language: Rust](https://img.shields.io/badge/language-Rust-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![Language: C](https://img.shields.io/badge/language-C-A8B9CC?logo=c&logoColor=black)](https://en.wikipedia.org/wiki/C_(programming_language))
[![Display: Wayland](https://img.shields.io/badge/display-Wayland%20%2F%20Labwc-FFA500?logo=wayland&logoColor=white)](https://wayland.freedesktop.org/)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)
[![Quality checks](https://github.com/amandeavor/Aetheris-OS/actions/workflows/quality.yml/badge.svg)](https://github.com/amandeavor/Aetheris-OS/actions/workflows/quality.yml)
[![GitHub stars](https://img.shields.io/github/stars/amandeavor/Aetheris-OS?style=flat&label=stars)](https://github.com/amandeavor/Aetheris-OS/stargazers)
[![Contributions welcome](https://img.shields.io/badge/contributions-welcome-2f81f7)](CONTRIBUTING.md)

<p align="center">
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="https://github.com/amandeavor/Aetheris-OS/labels/good%20first%20issue">Good first issues</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="docs/01-architecture-overview.md">Architecture</a> ·
  <a href="https://github.com/amandeavor/Aetheris-OS/discussions">Discussions</a>
</p>

</div>

---

Aetheris OS explores what a responsive, hardware-aware Linux desktop can look like when the installer, driver setup, software center, first-boot experience, and system defaults are designed together.

> [!IMPORTANT]
> Aetheris is in the prototype stage. The repository contains working components, system configuration, package templates, and design documentation, but there is no public ISO release yet. It is not ready to replace a daily-use operating system.

---

## What is here today

- CI-tested Rust hardware-detection utility (`chwd_port`) with fixed PCI/USB profile matching, CLI flags (`--autoconfigure`, `--list`, `--dry-run`, `--profiles`), and safe `xbps-install` invocation;
- a hardened C and SQLite application preloader (`velocitymind`) compiling cleanly under `-Wall -Wextra -Werror` with `/run/velocitymind/velocitymind.sock`, automatic `applications` lookup, and `poll()`-based clean shutdown;
- Tauri v2 + Vite/Svelte project scaffolds and hardened Rust backends for `velocityinstall` (fail-closed `autoinstall.toml`, `partprobe`/LUKS2 fixes) and `velocitystore` (safe XBPS CLI wrappers, traversal-hardened Flatpak overrides);
- GTK4/Libadwaita first-boot wizard (`velocitysetup`) with fixed `zbus` 3.x NetworkManager integration and theme/accessibility separation;
- hardened Void Linux/runit system overlay (`etc/`, `usr/`, `config/`, `var/`), LF-enforced CI (`shellcheck`, `sh -n`/`bash -n`, JSON/XML, CRLF checks), and non-destructive `build-iso.sh --dry-run`.

The repository is currently for contributors and reviewers. End-user installation begins with the first signed developer preview.

---

## Why Aetheris

Most desktop distributions assemble mature upstream components. Aetheris keeps that foundation, using Void Linux and runit, while experimenting in the integration layers where desktop usability is often won or lost:

- automatic PCI and USB driver-profile selection;
- a graphical installer and first-boot setup flow;
- one interface for XBPS and Flatpak software;
- conservative memory pressure handling and application preloading;
- Wayland desktop defaults for Labwc and sfwbar;
- explicit security profiles and Windows-application isolation.

---

## Components

| Component | Purpose | Stack | Maturity |
| :--- | :--- | :--- | :--- |
| **`chwd_port`** | Match detected hardware against driver profiles and apply packages or services | Rust | CI-tested prototype |
| **`velocitymind`** | Learn application transitions and warm likely binaries into the page cache | C, SQLite | CI-tested prototype |
| **`velocityinstall`** | Graphical installation and partitioning flow | Rust, Tauri v2, Svelte | Prototype (scaffolded; install steps 4–7 WIP) |
| **`velocitystore`** | XBPS and Flatpak software management | Rust, Tauri v2, Svelte | Prototype (scaffolded; live catalog/updates WIP) |
| **`velocitysetup`** | First-boot account, network, privacy, and accessibility setup | Rust, GTK4, Libadwaita | Prototype (Locale/Account/Privacy backends WIP) |
| **`srcpkgs`** | Void package templates for Aetheris components and kernel experiments | XBPS | Experimental |
| **`config`, `etc`, `usr`** | Desktop, service, security, and system overlay | Shell, system config | CI-validated overlay |

See the [component status](docs/component-status.md) for known limitations and validation commands.

---

## Architecture at a glance

```mermaid
flowchart LR
    hardware[PCI and USB hardware] --> chwd[chwd_port]
    chwd --> packages[XBPS packages and runit services]
    installer[VelocityInstall] --> system[Void Linux system]
    setup[VelocitySetup] --> system
    store[VelocityStore] --> xbps[XBPS and Flatpak]
    focus[Desktop focus events] --> mind[VelocityMind]
    mind --> cache[Linux page cache]
    config[System overlay] --> system
```

Each component is intentionally separable so contributors can validate one part without building or installing the full operating system.

---

## Contributor quick start

The safest first check is the hardware-profile utility. It does not modify the host.

1. Clone the repository.

```bash
git clone https://github.com/amandeavor/Aetheris-OS.git
cd Aetheris-OS
```

2. Check and test the Rust hardware utility (safe, read-only).

```bash
cargo fmt --manifest-path chwd_port/Cargo.toml -- --check
cargo check --locked --manifest-path chwd_port/Cargo.toml
cargo test --locked --manifest-path chwd_port/Cargo.toml
```

On a Linux development host with SQLite headers installed, you can also compile the preloader daemon independently or dry-run the ISO builder:

```bash
make -C velocitymind CFLAGS="-Os -Wall -Wextra -Werror -pthread"
bash build-iso.sh --dry-run
```

3. Pick a scoped task and introduce yourself on the issue.

- [Implement spring-physics animation timing configuration](https://github.com/amandeavor/Aetheris-OS/issues/25)
- [Document the hardware profile format](https://github.com/amandeavor/Aetheris-OS/issues/21)
- [VelocityMind safe local development guide](velocitymind/DEVELOPING.md)
- [Browse all good first issues](https://github.com/amandeavor/Aetheris-OS/labels/good%20first%20issue)

The full `build-iso.sh` path is intended for an isolated Void Linux build environment. By default it uses Void's `linux` kernel (`--custom-kernel` opts into `linux-aetheris`), uses `sudo`, and creates a disposable `build_workspace/`. Read the script before running it.

---

## Contribute

You do not need operating-system experience to start. Documentation, test fixtures, hardware profiles, accessibility review, Rust error handling, and build reproducibility are all useful contributions.

1. Read [CONTRIBUTING.md](CONTRIBUTING.md).
2. Pick an issue labeled [`good first issue`](https://github.com/amandeavor/Aetheris-OS/labels/good%20first%20issue) or [`help wanted`](https://github.com/amandeavor/Aetheris-OS/labels/help%20wanted).
3. Comment on the issue before starting so work is not duplicated.
4. Open a focused pull request with the validation you performed.

Contributors who want to take long-term ownership of a component can follow the path in [GOVERNANCE.md](GOVERNANCE.md). Maintainer nominations are based on sustained, reviewed work, not follower counts or commit volume.

---

## Direction

The immediate goal is a reproducible developer preview, not a long feature list. Current priorities are:

- make each component independently buildable and testable;
- replace placeholder or unsafe system operations with validated implementations;
- document a reproducible Void Linux build environment;
- test hardware matching with fixtures before it touches a live system;
- publish the first signed developer-preview artifact.

The detailed sequence and contribution-sized projects live in [ROADMAP.md](ROADMAP.md).

---

## Documentation

- [Architecture overview](docs/01-architecture-overview.md)
- [Component status](docs/component-status.md)
- [Security model](docs/11-security.md)
- [Benchmarking approach](docs/14-benchmarking.md)
- [Technical debt register](TECHNICAL_DEBT.md)

---

## Community and security

Use [GitHub Discussions](https://github.com/amandeavor/Aetheris-OS/discussions) for design questions and ideas. Use issues for confirmed work. Please read the [Code of Conduct](CODE_OF_CONDUCT.md), and report vulnerabilities through the private process in [SECURITY.md](SECURITY.md).

If this direction is useful to you, star the repository to follow its progress and help other Linux contributors discover it.

---

## License

Aetheris OS is licensed under the [GNU General Public License v3.0 (GPL-3.0)](LICENSE).
