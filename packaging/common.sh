#!/usr/bin/env bash
# Shared paths and helpers for TuxLens packaging scripts.

set -euo pipefail

PACKAGING_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$PACKAGING_DIR/.." && pwd)"

APP_ID="me.whynbnb.tuxlens"
BIN_NAME="tuxlens"
RAW_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n1)"
# Cargo requires three SemVer components, but TuxLens packages use the
# two-component form (e.g. Cargo 0.1.0 -> package version 0.1).
if [[ "$RAW_VERSION" =~ ^([0-9]+\.[0-9]+)\.0$ ]]; then
    RAW_VERSION="${BASH_REMATCH[1]}"
fi
VERSION="${VERSION:-$RAW_VERSION}"
PKGREL="${PKGREL:-1}"

if [[ -z "$VERSION" ]]; then
    echo "error: could not read package version from Cargo.toml" >&2
    exit 1
fi

HOST_ARCH="$(uname -m)"
case "$HOST_ARCH" in
    x86_64 | amd64)
        DEB_ARCH="amd64"
        APPIMAGE_ARCH="x86_64"
        ARCH_ARCH="x86_64"
        ;;
    aarch64 | arm64)
        DEB_ARCH="arm64"
        APPIMAGE_ARCH="aarch64"
        ARCH_ARCH="aarch64"
        ;;
    *)
        echo "error: unsupported architecture: $HOST_ARCH" >&2
        exit 1
        ;;
esac

DIST_DIR="${DIST_DIR:-$ROOT_DIR/dist}"
WORK_DIR="${WORK_DIR:-$ROOT_DIR/target/release-packaging}"
RELEASE_BIN="${TUXLENS_BINARY:-$ROOT_DIR/target/release/$BIN_NAME}"

DESKTOP_FILE="$PACKAGING_DIR/$APP_ID.desktop"
METAINFO_FILE="$PACKAGING_DIR/$APP_ID.metainfo.xml"
ICON_FILE="$ROOT_DIR/assets/tuxlens.png"
LICENSE_FILE="$ROOT_DIR/LICENSE"

log() { printf '==> %s\n' "$*"; }

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"
}

ensure_release_binary() {
    if [[ "${TUXLENS_SKIP_BUILD:-0}" != "1" ]]; then
        log "Building release binary (cargo build --release --locked)"
        (cd "$ROOT_DIR" && cargo build --release --locked)
    fi
    [[ -x "$RELEASE_BIN" ]] || die "release binary not found: $RELEASE_BIN"
}

# stage_common_tree <root>
# Installs the shared /usr payload (binary, desktop entry, icon, AppStream
# metadata and license) below <root>.
stage_common_tree() {
    local root="$1"
    install -Dm755 "$RELEASE_BIN" "$root/usr/bin/$BIN_NAME"
    install -Dm644 "$DESKTOP_FILE" "$root/usr/share/applications/$APP_ID.desktop"
    install -Dm644 "$ICON_FILE" "$root/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"
    install -Dm644 "$METAINFO_FILE" "$root/usr/share/metainfo/$APP_ID.metainfo.xml"
    install -Dm644 "$LICENSE_FILE" "$root/usr/share/licenses/$APP_ID/LICENSE"
}
