#!/bin/bash
# File: build-iso.sh
# Master build script to assemble the Aetheris OS overlay and generate a bootable Void Linux live ISO.
# Usage: bash build-iso.sh [--dry-run] [--custom-kernel]

set -euo pipefail

DRY_RUN=0
USE_CUSTOM_KERNEL=0
for arg in "$@"; do
    case "$arg" in
        --dry-run) DRY_RUN=1 ;;
        --custom-kernel) USE_CUSTOM_KERNEL=1 ;;
        --help|-h)
            echo "Usage: bash build-iso.sh [--dry-run] [--custom-kernel]"
            exit 0
            ;;
        *)
            echo "Error: Unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

echo "=========================================================="
echo "          Aetheris OS Live ISO Build Pipeline             "
echo "=========================================================="

if [ "$DRY_RUN" -eq 0 ] && [ "$(uname)" != "Linux" ]; then
    echo "Error: This script must be executed on a Linux host (or pass --dry-run)." >&2
    exit 1
fi

REQUIRED_CMDS=(git mtools xorriso mksquashfs openssl pkg-config gcc make cargo curl sudo)
missing=()
for cmd in "${REQUIRED_CMDS[@]}"; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        missing+=("$cmd")
    fi
done

if [ "${#missing[@]}" -ne 0 ] && [ "$DRY_RUN" -eq 0 ]; then
    echo "Error: Missing host commands: ${missing[*]}" >&2
    echo "Install them on Void Linux before building the ISO." >&2
    exit 1
fi

WORKSPACE_DIR="build_workspace"
OVERLAY_DIR="$WORKSPACE_DIR/overlay"

if [ "$DRY_RUN" -eq 1 ]; then
    echo "[dry-run] Would initialize workspace: $WORKSPACE_DIR"
    echo "[dry-run] Would build: velocitymind, chwd_port (velocitysetup/install/store once scaffolds/deps present)"
    echo "[dry-run] Would assemble overlay from etc/, usr/, config/, themes/, var/"
    echo "[dry-run] Would clone void-mklive and invoke mklive.sh with Void kernel (custom=$USE_CUSTOM_KERNEL)"
    exit 0
fi

echo "Initializing workspace in: $WORKSPACE_DIR..."
rm -rf "$WORKSPACE_DIR"
mkdir -p "$OVERLAY_DIR/usr/bin" "$OVERLAY_DIR/usr/share/chwd/profiles/pci"

# 1. Build core components into overlay
echo "Compiling VelocityMind preloader daemon..."
make -C velocitymind clean all CFLAGS="-Os -Wall -Wextra -Werror -pthread"
cp velocitymind/velocitymind "$OVERLAY_DIR/usr/bin/"

echo "Compiling chwd_port hardware detection utility..."
cargo build --release --manifest-path chwd_port/Cargo.toml
cp chwd_port/target/release/chwd_port "$OVERLAY_DIR/usr/bin/chwd_port"
cp chwd_port/profiles/*.toml "$OVERLAY_DIR/usr/share/chwd/profiles/pci/"

# Build VelocitySetup when GTK4/Libadwaita headers are available on the host
if pkg-config --exists gtk4 libadwaita-1; then
    echo "Compiling VelocitySetup OOBE welcome wizard..."
    cargo build --release --manifest-path velocitysetup/Cargo.toml
    cp velocitysetup/target/release/velocitysetup "$OVERLAY_DIR/usr/bin/velocitysetup"
else
    echo "Warning: gtk4/libadwaita-1 dev headers not found; skipping velocitysetup build." >&2
fi

# 2. Assemble system overlay (single source of truth; no conflicting duplicate xbps-src overlay)
echo "Assembling system configurations overlay..."
mkdir -p \
    "$OVERLAY_DIR/etc/skel/.config/gtk-4.0" \
    "$OVERLAY_DIR/etc/skel/.config/labwc" \
    "$OVERLAY_DIR/etc/skel/.config/sfwbar" \
    "$OVERLAY_DIR/etc/skel/.config/mako" \
    "$OVERLAY_DIR/etc/skel/.config/qt6ct" \
    "$OVERLAY_DIR/usr/share/aetheris/config/labwc" \
    "$OVERLAY_DIR/usr/share/themes" \
    "$OVERLAY_DIR/var/lib/flatpak/overrides"

cp -r etc/* "$OVERLAY_DIR/etc/"
cp -r usr/* "$OVERLAY_DIR/usr/"
cp -r config/labwc/* "$OVERLAY_DIR/usr/share/aetheris/config/labwc/"
cp -r config/labwc/* "$OVERLAY_DIR/etc/skel/.config/labwc/"
cp -r config/sfwbar/* "$OVERLAY_DIR/etc/skel/.config/sfwbar/"
cp -r config/gtk-4.0/* "$OVERLAY_DIR/etc/skel/.config/gtk-4.0/"
[ -d config/mako ] && cp -r config/mako/* "$OVERLAY_DIR/etc/skel/.config/mako/"
[ -d config/qt6ct ] && cp -r config/qt6ct/* "$OVERLAY_DIR/etc/skel/.config/qt6ct/"
[ -f config/theme.css ] && cp config/theme.css "$OVERLAY_DIR/usr/share/aetheris/theme.css"
[ -f var/lib/flatpak/overrides/global ] && cp var/lib/flatpak/overrides/global "$OVERLAY_DIR/var/lib/flatpak/overrides/global"
cp -r themes/* "$OVERLAY_DIR/usr/share/themes/"

# Trust local repository public key inside the live ISO if present
if [ -f "keys/aetheris-repo-pubkey.pem" ]; then
    mkdir -p "$OVERLAY_DIR/var/db/xbps/keys"
    cp keys/aetheris-repo-pubkey.pem "$OVERLAY_DIR/var/db/xbps/keys/packages@aetheris.org.pem"
fi

# Ensure scripts under usr/bin and runit service scripts are executable
find "$OVERLAY_DIR/usr/bin" -maxdepth 1 -type f -exec chmod 0755 {} +
find "$OVERLAY_DIR/etc/sv" -type f \( -name run -o -name finish \) -exec chmod 0755 {} +

# 3. Bootstrap void-mklive and build ISO
KERNEL_PKG="linux"
if [ "$USE_CUSTOM_KERNEL" -eq 1 ]; then
    KERNEL_PKG="linux-aetheris"
fi

echo "Cloning void-mklive..."
git clone --depth=1 https://github.com/void-linux/void-mklive.git "$WORKSPACE_DIR/void-mklive"

PACKAGES=(
    labwc sfwbar mako pipewire wireplumber bubblewrap jq sqlite-libs
    dbus NetworkManager network-manager-applet foot xterm libnotify
    parted cryptsetup grub efibootmgr sbsigntool socat wlrctl wtype
    gtk4 libadwaita mesa-dri xwayland wine nohang
)

echo "Building bootable live ISO (kernel: $KERNEL_PKG)..."
(
    cd "$WORKSPACE_DIR/void-mklive"
    sudo ./mklive.sh \
        -a x86_64 \
        -k "$KERNEL_PKG" \
        -o "../../aetheris-os.iso" \
        -p "${PACKAGES[*]}" \
        -I "../../$OVERLAY_DIR"
)

echo "=========================================================="
echo "SUCCESS: Aetheris OS ISO generated at: aetheris-os.iso"
echo "=========================================================="
