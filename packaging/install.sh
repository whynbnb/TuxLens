#!/usr/bin/env bash
# Build TuxLens and install it for the current user (no root required).
set -euo pipefail

cd "$(dirname "$0")/.."

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"

echo "==> Building release binary (cargo build --release)"
cargo build --release

echo "==> Installing to $BIN_DIR"
install -Dm755 target/release/tuxlens "$BIN_DIR/tuxlens"
install -Dm644 assets/tuxlens.png "$DATA_DIR/icons/hicolor/256x256/apps/tuxlens.png"
install -Dm644 packaging/tuxlens.desktop "$DATA_DIR/applications/tuxlens.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi

echo
echo "TuxLens installed."
echo "  binary : $BIN_DIR/tuxlens"
echo "  desktop: $DATA_DIR/applications/tuxlens.desktop"
echo "  icon   : $DATA_DIR/icons/hicolor/256x256/apps/tuxlens.png"
echo
echo "Make sure $BIN_DIR is on your PATH, then launch with: tuxlens"
