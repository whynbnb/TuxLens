#!/usr/bin/env bash
# Build TuxLens and install it for the current user (no root required).
set -euo pipefail

cd "$(dirname "$0")/.."

APP_ID="me.whynbnb.tuxlens"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"

echo "==> Building release binary (cargo build --release)"
cargo build --release --locked

echo "==> Installing to $BIN_DIR"
install -Dm755 target/release/tuxlens "$BIN_DIR/tuxlens"
install -Dm644 assets/tuxlens.png "$DATA_DIR/icons/hicolor/256x256/apps/$APP_ID.png"
install -Dm644 "packaging/$APP_ID.desktop" "$DATA_DIR/applications/$APP_ID.desktop"
install -Dm644 "packaging/$APP_ID.metainfo.xml" "$DATA_DIR/metainfo/$APP_ID.metainfo.xml"

# Remove files left behind by older installs that used the bare `tuxlens` app ID.
rm -f \
    "$DATA_DIR/applications/tuxlens.desktop" \
    "$DATA_DIR/icons/hicolor/256x256/apps/tuxlens.png"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v appstreamcli >/dev/null 2>&1; then
    appstreamcli refresh-cache --force >/dev/null 2>&1 || true
fi

echo
echo "TuxLens installed (app ID: $APP_ID)."
echo "  binary  : $BIN_DIR/tuxlens"
echo "  desktop : $DATA_DIR/applications/$APP_ID.desktop"
echo "  icon    : $DATA_DIR/icons/hicolor/256x256/apps/$APP_ID.png"
echo "  metainfo: $DATA_DIR/metainfo/$APP_ID.metainfo.xml"
echo
echo "Make sure $BIN_DIR is on your PATH, then launch with: tuxlens"
