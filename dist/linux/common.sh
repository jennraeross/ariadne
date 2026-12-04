# shellcheck shell=bash
# Shared setup for the Linux packaging scripts. Source it: `. "$(dirname "$0")/common.sh"`.
#
# Exports:
#   ROOT              repository root
#   APP               the crate (app/)
#   VERSION           [package] version from app/Cargo.toml (override: ARIADNE_VERSION)
#   BUILD_DATE        UTC build date, YYYY-MM-DD (AppStream release date)
#   DIST              output directory for the packages (default: $ROOT/dist/release)
#   CARGO_TARGET_DIR  cargo's target directory (default: $APP/target)
#   APP_ID            reverse-DNS id of the desktop file, AppStream metadata, icons and Flatpak
#                     (the same as APP_ID in app/src/lib.rs)

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP="$ROOT/app"
export ROOT APP

package_version() {
  awk '
    /^\[/ { in_pkg = ($0 == "[package]"); next }
    in_pkg && $1 == "version" { gsub(/[" ]/, "", $3); print $3; exit }
  ' "$APP/Cargo.toml"
}

VERSION="${ARIADNE_VERSION:-$(package_version)}"
if [[ -z "$VERSION" ]]; then
  echo "error: could not read [package] version from $APP/Cargo.toml" >&2
  exit 1
fi
export VERSION
export BUILD_DATE="${BUILD_DATE:-$(date -u +%Y-%m-%d)}"

DIST="${DIST:-$ROOT/dist/release}"
mkdir -p "$DIST"
DIST="$(cd "$DIST" && pwd)"
export DIST
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$APP/target}"
export APP_ID=io.jennraeross.ariadne

# The architecture names used in file names (x86_64, aarch64) and by Debian (amd64, arm64).
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64 | arm64) ARCH=aarch64; DEB_ARCH=arm64 ;;
  *) echo "unsupported architecture $ARCH" >&2; exit 2 ;;
esac
export ARCH DEB_ARCH
# The .deb keeps Debian's naming (what earlier releases used); the rest share one stem.
export BASENAME="ariadne-$VERSION-linux-$ARCH"
export DEB_NAME="ariadne_${VERSION}-1_$DEB_ARCH.deb"

# A GitHub Actions warning (plain stderr elsewhere).
warn() {
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then echo "::warning::$*"; else echo "warning: $*" >&2; fi
}

verify_sha256() {
  local expected="$1" file="$2"
  printf '%s  %s\n' "$expected" "$file" | sha256sum -c -
}

# Download $1 to $CARGO_TARGET_DIR/$3 once, checking its SHA-256 ($2) each time.
fetch_pinned() {
  local url="$1" sha="$2" file="$CARGO_TARGET_DIR/$3"
  mkdir -p "$CARGO_TARGET_DIR"
  if [[ ! -f "$file" ]]; then
    curl --proto '=https' -fsSL -o "$file.download" "$url"
    verify_sha256 "$sha" "$file.download"
    mv "$file.download" "$file"
  fi
  verify_sha256 "$sha" "$file"
}
