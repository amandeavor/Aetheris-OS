#!/bin/bash
# File: scripts/setup-repo-keys.sh
# Set up RSA keypairs for Void Linux XBPS package index repository signing.

set -euo pipefail

KEY_DIR="keys"
PRIV_KEY="$KEY_DIR/aetheris-repo-privkey.pem"
PUB_KEY="$KEY_DIR/aetheris-repo-pubkey.pem"
REPO_DIR="build_workspace/aetheris-repo"

echo "=== Aetheris OS Repository Signing Setup ==="

mkdir -p "$KEY_DIR"
chmod 700 "$KEY_DIR"

if [ -f ".gitignore" ]; then
    if ! grep -q "aetheris-repo-privkey.pem" .gitignore; then
        echo "keys/*privkey.pem" >> .gitignore
    fi
else
    echo "keys/*privkey.pem" > .gitignore
fi

if [ ! -f "$PRIV_KEY" ]; then
    echo "Generating 4096-bit RSA private key..."
    if [ -n "${AETHERIS_KEY_PASSPHRASE:-}" ]; then
        openssl genrsa -aes256 -passout env:AETHERIS_KEY_PASSPHRASE -out "$PRIV_KEY" 4096
        chmod 600 "$PRIV_KEY"
        openssl rsa -in "$PRIV_KEY" -passin env:AETHERIS_KEY_PASSPHRASE -pubout -out "$PUB_KEY"
    elif [ "${AETHERIS_NO_KEY_PASS:-0}" = "1" ]; then
        openssl genrsa -out "$PRIV_KEY" 4096
        chmod 600 "$PRIV_KEY"
        openssl rsa -in "$PRIV_KEY" -pubout -out "$PUB_KEY"
    elif [ ! -t 0 ]; then
        echo "Error: Non-interactive shell requires AETHERIS_KEY_PASSPHRASE or AETHERIS_NO_KEY_PASS=1." >&2
        exit 1
    else
        openssl genrsa -aes256 -out "$PRIV_KEY" 4096
        chmod 600 "$PRIV_KEY"
        openssl rsa -in "$PRIV_KEY" -pubout -out "$PUB_KEY"
    fi
    echo "Keys generated successfully."
else
    echo "Using existing repository keypair."
fi

if [ -d "$REPO_DIR" ] && command -v xbps-rindex >/dev/null 2>&1; then
    echo "Signing XBPS repository index inside: $REPO_DIR..."
    xbps-rindex --sign \
        --signedby "Aetheris OS <packages@aetheris.org>" \
        --privkey "$PRIV_KEY" \
        "$REPO_DIR"
fi

echo "Done. Public key: $PUB_KEY"
