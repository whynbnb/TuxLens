#!/usr/bin/env bash
# Build a Debian/Ubuntu .deb package for the current architecture.
# Uses dpkg-deb when available and otherwise falls back to ar + tar, so the
# package can also be produced on non-Debian build hosts (e.g. Arch).
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/common.sh"

ensure_release_binary
require_cmd tar
require_cmd xz

DEB_VERSION="${VERSION}-${PKGREL}"
PKGROOT="$WORK_DIR/deb/${APP_ID}_${DEB_VERSION}_${DEB_ARCH}"
OUTPUT="$DIST_DIR/${APP_ID}_${DEB_VERSION}_${DEB_ARCH}.deb"

rm -rf "$WORK_DIR/deb"
mkdir -p "$PKGROOT/DEBIAN" "$DIST_DIR"

stage_common_tree "$PKGROOT"
install -Dm644 "$LICENSE_FILE" "$PKGROOT/usr/share/doc/$APP_ID/copyright"

installed_size="$(du -sk "$PKGROOT/usr" | cut -f1)"

cat >"$PKGROOT/DEBIAN/control" <<EOF
Package: $APP_ID
Version: $DEB_VERSION
Section: utils
Priority: optional
Architecture: $DEB_ARCH
Maintainer: 0x574859 <Hex574859@outlook.com>
Installed-Size: $installed_size
Depends: libc6, libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libegl1, libvulkan1, libwayland-client0
Homepage: https://github.com/whynbnb/tuxlens
Description: Linux resource viewer with composable custom process groups
 TuxLens is a read-only Linux resource viewer built with Rust and GPUI.
 It shows CPU, memory, disk and network usage for every process and lets
 you organise processes into dynamic or static groups with nested
 AND/OR/NOT condition trees, static members, rule-library references and
 group references.
EOF

(
    cd "$PKGROOT"
    find usr -type f -print0 | sort -z | xargs -0 md5sum
) >"$PKGROOT/DEBIAN/md5sums"

cat >"$PKGROOT/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true
fi
if command -v appstreamcli >/dev/null 2>&1; then
    appstreamcli refresh-cache --force >/dev/null 2>&1 || true
fi
exit 0
EOF
cp "$PKGROOT/DEBIAN/postinst" "$PKGROOT/DEBIAN/postrm"
chmod 755 "$PKGROOT/DEBIAN/postinst" "$PKGROOT/DEBIAN/postrm"

log "Building .deb (${DEB_ARCH})"
rm -f "$OUTPUT"
if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --root-owner-group --build "$PKGROOT" "$OUTPUT"
else
    require_cmd ar
    STAGE="$WORK_DIR/deb/ar"
    rm -rf "$STAGE"
    mkdir -p "$STAGE"
    printf '2.0\n' >"$STAGE/debian-binary"
    tar -C "$PKGROOT/DEBIAN" --owner=0 --group=0 --numeric-owner --sort=name \
        --mtime='UTC 2020-01-01' -cJf "$STAGE/control.tar.xz" .
    tar -C "$PKGROOT" --exclude=./DEBIAN --owner=0 --group=0 --numeric-owner --sort=name \
        --mtime='UTC 2020-01-01' -cJf "$STAGE/data.tar.xz" .
    (
        cd "$STAGE"
        ar rD "$OUTPUT" debian-binary control.tar.xz data.tar.xz >/dev/null
    )
    rm -rf "$STAGE"
fi
log "Debian package: $OUTPUT"
