#!/usr/bin/env bash
# Build an Arch Linux pacman package (me.whynbnb.tuxlens-<ver>-<rel>-<arch>.pkg.tar.zst)
# with makepkg. Binary artifacts are staged locally; no network is needed.
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/common.sh"

require_cmd makepkg
require_cmd zstd
[[ "$(id -u)" -ne 0 ]] || die "makepkg must not be run as root; run this script as a normal user"

ensure_release_binary

STAGE="$WORK_DIR/pacman"
rm -rf "$STAGE"
mkdir -p "$STAGE" "$DIST_DIR"

install -Dm755 "$RELEASE_BIN" "$STAGE/$BIN_NAME"
install -Dm644 "$DESKTOP_FILE" "$STAGE/$APP_ID.desktop"
install -Dm644 "$ICON_FILE" "$STAGE/$APP_ID.png"
install -Dm644 "$METAINFO_FILE" "$STAGE/$APP_ID.metainfo.xml"
install -Dm644 "$LICENSE_FILE" "$STAGE/LICENSE"

sed \
    -e "s/^pkgver=.*/pkgver=$VERSION/" \
    -e "s/^pkgrel=.*/pkgrel=$PKGREL/" \
    -e "s/^arch=.*/arch=('$ARCH_ARCH')/" \
    "$PACKAGING_DIR/arch/PKGBUILD" >"$STAGE/PKGBUILD"

log "Building pacman package (${ARCH_ARCH})"
(
    cd "$STAGE"
    PKGDEST="$DIST_DIR" makepkg --force --noconfirm --cleanbuild
)

PACKAGE_FILE="$(find "$DIST_DIR" -maxdepth 1 -type f -name "${APP_ID}-${VERSION}-${PKGREL}-${ARCH_ARCH}.pkg.tar.*" -print -quit)"
[[ -n "$PACKAGE_FILE" ]] || die "pacman package was not created in $DIST_DIR"
log "Pacman package: $PACKAGE_FILE"
