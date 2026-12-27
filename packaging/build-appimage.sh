#!/usr/bin/env bash
# Build a single-file AppImage for the current architecture.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/common.sh"

ensure_release_binary
require_cmd curl
require_cmd mksquashfs

APPIMAGETOOL="${APPIMAGETOOL:-}"
if [[ -z "$APPIMAGETOOL" ]]; then
    if command -v appimagetool >/dev/null 2>&1; then
        APPIMAGETOOL="$(command -v appimagetool)"
    else
        TOOLS_DIR="$ROOT_DIR/target/tools"
        APPIMAGETOOL="$TOOLS_DIR/appimagetool-$APPIMAGE_ARCH.AppImage"
        if [[ ! -x "$APPIMAGETOOL" ]]; then
            mkdir -p "$TOOLS_DIR"
            log "Downloading appimagetool ($APPIMAGE_ARCH)"
            curl -fL --retry 3 --silent --show-error \
                -o "$APPIMAGETOOL" \
                "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$APPIMAGE_ARCH.AppImage"
            chmod +x "$APPIMAGETOOL"
        fi
    fi
fi
[[ -x "$APPIMAGETOOL" ]] || die "appimagetool is not executable: $APPIMAGETOOL"

APPDIR="$WORK_DIR/appimage/TuxLens.AppDir"
OUTPUT="$DIST_DIR/${APP_ID}-${VERSION}-${APPIMAGE_ARCH}.AppImage"
rm -rf "$WORK_DIR/appimage"
mkdir -p "$APPDIR" "$DIST_DIR"

stage_common_tree "$APPDIR"
# AppImage integration files live at the AppDir root.
install -Dm644 "$DESKTOP_FILE" "$APPDIR/$APP_ID.desktop"
install -Dm644 "$ICON_FILE" "$APPDIR/$APP_ID.png"
ln -sf "$APP_ID.png" "$APPDIR/.DirIcon"
ln -sf "usr/bin/$BIN_NAME" "$APPDIR/AppRun"

log "Building AppImage (${APPIMAGE_ARCH})"
rm -f "$OUTPUT"
export ARCH="$APPIMAGE_ARCH"
if [[ "$APPIMAGETOOL" == *.AppImage ]]; then
    # Extract-and-run avoids requiring FUSE (containers, minimal systems).
    "$APPIMAGETOOL" --appimage-extract-and-run "$APPDIR" "$OUTPUT"
else
    "$APPIMAGETOOL" "$APPDIR" "$OUTPUT"
fi
chmod +x "$OUTPUT"
log "AppImage: $OUTPUT"
