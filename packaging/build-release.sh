#!/usr/bin/env bash
# Build release artifacts into dist/ (AppImage, .deb and pacman package).
#
# Usage:
#   ./packaging/build-release.sh
#   ./packaging/build-release.sh --formats appimage,deb   # skip pacman (non-Arch host/CI job)
#   ./packaging/build-release.sh --skip-build             # reuse target/release/tuxlens
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/common.sh"

FORMATS="appimage,deb,pacman"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --formats)
            [[ $# -ge 2 ]] || die "--formats requires a comma-separated value"
            FORMATS="$2"
            shift 2
            ;;
        --formats=*)
            FORMATS="${1#*=}"
            shift
            ;;
        --skip-build)
            export TUXLENS_SKIP_BUILD=1
            shift
            ;;
        -h | --help)
            sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            die "unknown argument: $1"
            ;;
    esac
done

if [[ "${TUXLENS_SKIP_BUILD:-0}" != "1" ]]; then
    log "Building release binary (cargo build --release --locked)"
    (cd "$ROOT_DIR" && cargo build --release --locked)
fi
export TUXLENS_SKIP_BUILD=1
mkdir -p "$DIST_DIR"

IFS=',' read -r -a FORMAT_LIST <<<"$FORMATS"
built_any=0
for format in "${FORMAT_LIST[@]}"; do
    format="${format//[[:space:]]/}"
    [[ -n "$format" ]] || continue
    case "$format" in
        appimage) "$PACKAGING_DIR/build-appimage.sh" ;;
        deb) "$PACKAGING_DIR/build-deb.sh" ;;
        pacman) "$PACKAGING_DIR/build-pacman.sh" ;;
        *) die "unknown format: $format (expected appimage, deb or pacman)" ;;
    esac
    built_any=1
done
[[ "$built_any" == 1 ]] || die "no formats selected"

(
    cd "$DIST_DIR"
    rm -f SHA256SUMS
    mapfile -t artifacts < <(find . -maxdepth 1 -type f ! -name SHA256SUMS -printf '%f\n' | sort)
    [[ ${#artifacts[@]} -gt 0 ]] || exit 0
    sha256sum "${artifacts[@]}" >SHA256SUMS
)

log "Release artifacts in $DIST_DIR"
ls -lh "$DIST_DIR"
