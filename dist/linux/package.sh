#!/usr/bin/env bash
# Build and package Ariadne for Linux x86_64 (or aarch64 when built there):
#
#   $DIST/ariadne-<version>-linux-<arch>.tar.gz          unpack and run ./ariadne
#   $DIST/ariadne_<version>-1_<debarch>.deb              Debian, Ubuntu, Mint, Pop!_OS, ...
#   $DIST/ariadne-<version>-linux-<arch>.rpm             Fedora, openSUSE, RHEL and friends
#   $DIST/ariadne-<version>-linux-<arch>.AppImage        any distribution with glibc >= $GLIBC
#   $DIST/ariadne-<version>-linux-<arch>.AppImage.zsync  delta updates (needs zsyncmake)
#
# The Flatpak bundle is made from the .deb afterwards by flatpak-bundle.sh.
#
# Usage: dist/linux/package.sh [--skip-build] [--formats "tar deb rpm appimage"]
#
# Needs cargo with cargo-zigbuild and zig (`cargo install --locked cargo-zigbuild`, zig from
# https://ziglang.org/download/): the program is linked against glibc $GLIBC whatever the build
# machine has, so the packages run on Ubuntu 22.04, Debian 12, Linux Mint 21 and newer. A plain
# `cargo build` links against the build machine's glibc instead (2.43 on Ubuntu 26.04), and the
# result does not start on older systems.
# Also needs nfpm for the .deb and .rpm (https://nfpm.goreleaser.com); for the AppImage dpkg-deb
# (unpacks Ubuntu 22.04's libxkbcommon-x11, which it carries), while appimagetool and patchelf
# are downloaded into $CARGO_TARGET_DIR (checksum-pinned) when they aren't on the PATH.
# Optional: desktop-file-validate and appstreamcli check the metadata, zsyncmake writes the .zsync.
set -euo pipefail
# shellcheck source=common.sh
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
HERE="$ROOT/dist/linux"

SKIP_BUILD=0
FORMATS="tar deb rpm appimage"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="$2"; shift 2 ;;
    -h | --help) sed -n '2,22p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
has() { case " $FORMATS " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

# The oldest glibc the program runs with (Ubuntu 22.04; Debian 12 has 2.36). Keep nfpm.yaml's
# libc6 / glibc dependency the same.
GLIBC=2.35
TARGET="$ARCH-unknown-linux-gnu"
echo "==> Ariadne $VERSION for Linux $ARCH ($FORMATS)"

if [[ "$SKIP_BUILD" = 0 ]]; then
  command -v cargo-zigbuild >/dev/null || { echo "error: cargo-zigbuild not found (cargo install --locked cargo-zigbuild)" >&2; exit 1; }
  command -v zig >/dev/null || { echo "error: zig not found (https://ziglang.org/download/)" >&2; exit 1; }
  (cd "$APP" && cargo zigbuild --release --locked --target "$TARGET.$GLIBC")
fi
BIN="$CARGO_TARGET_DIR/$TARGET/release/ariadne"
[[ -x "$BIN" ]] || { echo "error: $BIN not found (run without --skip-build)" >&2; exit 1; }
WORK="$CARGO_TARGET_DIR/linux-package"
STAGE="$WORK/root"
rm -rf "$WORK"

# The newest glibc version a file asks for must not be past $GLIBC.
check_glibc() {
  local newest
  newest="$(objdump -T "$1" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
  if [[ "$(printf '%s\n' "GLIBC_$GLIBC" "$newest" | sort -V | tail -1)" != "GLIBC_$GLIBC" ]]; then
    echo "error: $1 needs $newest, newer than glibc $GLIBC" >&2
    exit 1
  fi
  echo "$(basename "$1") needs ${newest:-no glibc}"
}
check_glibc "$BIN"

copy_docs() {
  local dest="$1"
  mkdir -p "$dest"
  cp "$ROOT/README.md" "$ROOT/LICENSE-MIT" "$dest/"
  cp "$APP/assets/fonts/Phosphor-LICENSE.txt" "$dest/"
}

# ---- an FHS tree shared by the .deb, the .rpm, the AppImage and the Flatpak --------------------
install -Dm755 "$BIN" "$STAGE/usr/bin/ariadne"
strip "$STAGE/usr/bin/ariadne" 2>/dev/null || true
install -Dm644 "$HERE/$APP_ID.desktop" "$STAGE/usr/share/applications/$APP_ID.desktop"
mkdir -p "$STAGE/usr/share/metainfo"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$BUILD_DATE/g" \
  "$HERE/$APP_ID.metainfo.xml.in" >"$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
# Icons are named after the app id (Flatpak exports only icons with that name).
install -Dm644 "$APP/assets/icon-256.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"
copy_docs "$STAGE/usr/share/doc/ariadne"

if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$STAGE/usr/share/applications/$APP_ID.desktop"
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net --explain "$STAGE/usr/share/metainfo/$APP_ID.metainfo.xml"
fi
"$STAGE/usr/bin/ariadne" --version

# ---- .tar.gz: one folder to unpack and run from ------------------------------------------------
if has tar; then
  dir="$WORK/tar/$BASENAME"
  mkdir -p "$dir"
  cp "$STAGE/usr/bin/ariadne" "$HERE/$APP_ID.desktop" "$dir/"
  cp "$STAGE/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$dir/"
  copy_docs "$dir"
  tar -C "$WORK/tar" -czf "$DIST/$BASENAME.tar.gz" "$BASENAME"
  echo "wrote $DIST/$BASENAME.tar.gz"
fi

# ---- .deb and .rpm ------------------------------------------------------------------------------
if has deb || has rpm; then
  command -v nfpm >/dev/null || { echo "error: nfpm not found (https://nfpm.goreleaser.com/install/)" >&2; exit 1; }
  # nfpm expands environment variables in fields like `version`, but not in `contents[].src`.
  sed "s|\${STAGE}|$STAGE|g" "$HERE/nfpm.yaml" >"$WORK/nfpm.yaml"
fi
if has deb; then
  (cd "$ROOT" && NFPM_ARCH="$DEB_ARCH" NFPM_RELEASE=1 nfpm package -f "$WORK/nfpm.yaml" -p deb -t "$DIST/$DEB_NAME")
fi
if has rpm; then
  (cd "$ROOT" && NFPM_ARCH="$ARCH" NFPM_RELEASE="${ARIADNE_RPM_RELEASE:-1}" \
    nfpm package -f "$WORK/nfpm.yaml" -p rpm -t "$DIST/$BASENAME.rpm")
fi

# ---- AppImage -----------------------------------------------------------------------------------
if has appimage; then
  APPIMAGETOOL_VERSION=1.9.1
  # appimagetool otherwise downloads the unpinned `continuous` runtime and embeds it.
  APPIMAGE_RUNTIME_VERSION=20251108
  PATCHELF_VERSION=0.18.0
  case "$ARCH" in
    x86_64)
      APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
      APPIMAGE_RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
      UBUNTU_MIRROR=https://archive.ubuntu.com/ubuntu
      PATCHELF_SHA256=ce84f2447fb7a8679e58bc54a20dc2b01b37b5802e12c57eece772a6f14bf3f0
      XKB_SHA256=a0470edb237d52b71ad41f755c043164abed01423585ed5ea19525b3baaf84f7
      XKB_X11_SHA256=e29c40fab6e0f055218aee4c7e60cd61ea82283229d7ac7ac02e226e92a5b0d5
      XCB_XKB_SHA256=4cf69af3ff6a60b63f9f6ea6e7d27471114c6bcbcf3f981f7b88f361029e5eb8 ;;
    aarch64)
      APPIMAGETOOL_SHA256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
      APPIMAGE_RUNTIME_SHA256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
      UBUNTU_MIRROR=https://ports.ubuntu.com/ubuntu-ports
      PATCHELF_SHA256=ae13e2effe077e829be759182396b931d8f85cfb9cfe9d49385516ea367ef7b2
      XKB_SHA256=451be798e301077cde9d34afe00886e6c77699b1734985c2191a7a4ba783911d
      XKB_X11_SHA256=a11f15cd8ecaf166f545acc2dccb0026378e467f841f1dd19248ead79f237162
      XCB_XKB_SHA256=2ab72c0e6ca4ace102f330a83055a7655d2ef9b00ff8abc2c217c0aed2980628 ;;
  esac
  APPDIR="$WORK/Ariadne.AppDir"
  cp -R "$STAGE" "$APPDIR"
  ln -s usr/bin/ariadne "$APPDIR/AppRun"
  cp "$HERE/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
  cp "$STAGE/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/$APP_ID.png"
  ln -s "$APP_ID.png" "$APPDIR/.DirIcon"

  # winit's X11 backend dlopens libxkbcommon-x11.so.0 (with libxcb-xkb.so.1), which only Qt pulls
  # in: GTK desktops (Cinnamon, Xfce, MATE) often lack it, and the window then fails to open. The
  # AppImage carries Ubuntu 22.04's copies (glibc 2.35, checksums from its Packages index), with
  # libxkbcommon.so.0 of the same version: libxkbcommon-x11 fills libxkbcommon's private structs,
  # and mixing versions crashes. The program finds them through a RUNPATH set on the AppImage's
  # copy only, and libxkbcommon-x11 finds the others beside itself through its own; libxcb.so.1
  # stays the system's (every X11 desktop has it).
  command -v dpkg-deb >/dev/null || { echo "error: dpkg-deb not found (it unpacks Ubuntu's libxkbcommon-x11 for the AppImage)" >&2; exit 1; }
  PATCHELF="${PATCHELF:-$(command -v patchelf || true)}"
  if [[ -z "$PATCHELF" ]]; then
    fetch_pinned "https://github.com/NixOS/patchelf/releases/download/$PATCHELF_VERSION/patchelf-$PATCHELF_VERSION-$ARCH.tar.gz" \
      "$PATCHELF_SHA256" "patchelf-$PATCHELF_VERSION-$ARCH.tar.gz"
    mkdir -p "$WORK/patchelf"
    tar -C "$WORK/patchelf" -xzf "$CARGO_TARGET_DIR/patchelf-$PATCHELF_VERSION-$ARCH.tar.gz" ./bin/patchelf
    PATCHELF="$WORK/patchelf/bin/patchelf"
  fi
  # package, version, pool directory, checksum, library file
  while read -r pkg ver pool sha lib; do
    deb="${pkg}_${ver}_$DEB_ARCH.deb"
    fetch_pinned "$UBUNTU_MIRROR/pool/main/$pool/$deb" "$sha" "ubuntu-$deb"
    mkdir -p "$WORK/ubuntu/$pkg"
    dpkg-deb -x "$CARGO_TARGET_DIR/ubuntu-$deb" "$WORK/ubuntu/$pkg"
    install -Dm644 "$(readlink -f "$WORK/ubuntu/$pkg/usr/lib/$ARCH-linux-gnu/$lib")" "$APPDIR/usr/lib/ariadne/$lib"
    install -Dm644 "$WORK/ubuntu/$pkg/usr/share/doc/$pkg/copyright" "$APPDIR/usr/share/doc/ariadne/copyright-$pkg"
    check_glibc "$APPDIR/usr/lib/ariadne/$lib"
  done <<EOF
libxkbcommon0 1.4.0-1 libx/libxkbcommon $XKB_SHA256 libxkbcommon.so.0
libxkbcommon-x11-0 1.4.0-1 libx/libxkbcommon $XKB_X11_SHA256 libxkbcommon-x11.so.0
libxcb-xkb1 1.14-3ubuntu3 libx/libxcb $XCB_XKB_SHA256 libxcb-xkb.so.1
EOF
  # shellcheck disable=SC2016 # $ORIGIN is for the dynamic loader, not the shell
  "$PATCHELF" --set-rpath '$ORIGIN' "$APPDIR/usr/lib/ariadne/libxkbcommon-x11.so.0"
  # shellcheck disable=SC2016
  "$PATCHELF" --set-rpath '$ORIGIN/../lib/ariadne' "$APPDIR/usr/bin/ariadne"

  TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
  if [[ -z "$TOOL" ]]; then
    fetch_pinned "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-$ARCH.AppImage" \
      "$APPIMAGETOOL_SHA256" "appimagetool-$APPIMAGETOOL_VERSION-$ARCH.AppImage"
    TOOL="$CARGO_TARGET_DIR/appimagetool-$APPIMAGETOOL_VERSION-$ARCH.AppImage"
    chmod 755 "$TOOL"
  fi
  fetch_pinned "https://github.com/AppImage/type2-runtime/releases/download/$APPIMAGE_RUNTIME_VERSION/runtime-$ARCH" \
    "$APPIMAGE_RUNTIME_SHA256" "appimage-runtime-$APPIMAGE_RUNTIME_VERSION-$ARCH"
  RUNTIME="$CARGO_TARGET_DIR/appimage-runtime-$APPIMAGE_RUNTIME_VERSION-$ARCH"
  TOOL="$(cd "$(dirname "$TOOL")" && pwd)/$(basename "$TOOL")"
  RUNTIME="$(cd "$(dirname "$RUNTIME")" && pwd)/$(basename "$RUNTIME")"
  OUT="$DIST/$BASENAME.AppImage"
  rm -f "$OUT" "$OUT.zsync"
  # Update information: AppImageUpdate and similar tools fetch only the changed blocks of the
  # newest release (not a pre-release) through the .zsync published next to the AppImage.
  REPO="${GITHUB_REPOSITORY:-jennraeross/ariadne}"
  UPDATE_INFO="gh-releases-zsync|${REPO%%/*}|${REPO#*/}|latest|ariadne-*-linux-$ARCH.AppImage.zsync"
  # Extract-and-run works without FUSE (containers, CI). The AppImage embeds the static runtime,
  # so users don't need libfuse2 either. appimagetool writes the .zsync into its working
  # directory, hence the cd.
  (cd "$DIST" && ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream \
    --runtime-file "$RUNTIME" -u "$UPDATE_INFO" "$APPDIR" "$OUT")
  echo "wrote $OUT"
  if [[ ! -s "$OUT.zsync" ]]; then
    warn "zsyncmake not found, so $OUT.zsync was not written; AppImage delta updates need it"
  fi
  APPIMAGE_EXTRACT_AND_RUN=1 "$OUT" --version
fi

echo "==> done"
ls -lh "$DIST"
