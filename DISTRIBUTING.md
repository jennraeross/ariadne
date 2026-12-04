# Distributing Ariadne

Releases are cut from GitHub Actions. Pushing a version tag builds
unsigned native packages for macOS, Windows, and Linux and attaches them
to a GitHub Release.

## Cutting a release

1. Bump the version in `app/Cargo.toml` (then `cargo build` in `app/` to
   refresh `Cargo.lock`).
2. Commit and push to `main`.
3. Tag and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.
   The tag must equal the `Cargo.toml` version or the workflow fails fast.
4. One-time repo setup: add the `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`
   secrets (Settings → Secrets and variables → Actions). They are baked into
   release builds as `ARIADNE_GOOGLE_CLIENT_ID` / `ARIADNE_GOOGLE_CLIENT_SECRET`
   and enable Settings → Sync → Connect Google Drive. Google's token endpoint
   requires the Desktop-app client secret even with PKCE, so both are needed.
   Builds without them still work; Google Drive just shows as unconfigured.
4. Watch the `Release` workflow; when green, the GitHub Release page has:
   - macOS: `ariadne-<version>-macos-universal.dmg` containing
     `Ariadne.app` (arm64 + x86_64 universal, unsigned — right-click →
     Open on first launch)
   - Windows: `Ariadne-Setup-<version>-x64.exe` (Inno Setup installer,
     unsigned — SmartScreen will warn: "More info" → "Run anyway")
   - Linux (x86_64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Linux
     Mint 21, Fedora and newer):
     - `ariadne_<version>-1_amd64.deb` (Debian, Ubuntu, Mint)
     - `ariadne-<version>-linux-x86_64.rpm` (Fedora, openSUSE, RHEL)
     - `ariadne-<version>-linux-x86_64.AppImage` (+ `.AppImage.zsync` for
       delta updates; any distribution, no FUSE needed)
     - `ariadne-<version>-linux-x86_64.flatpak` (single-file bundle; the
       freedesktop runtime comes from Flathub:
       `flatpak install --user ariadne-<version>-linux-x86_64.flatpak`)
     - `ariadne-<version>-linux-x86_64.tar.gz` (portable: unpack, run
       `./ariadne`)
5. Every build job smoke-tests its binary first (launch + `--screenshot`,
   assert a non-blank PNG), so broken artifacts never reach the release.
   The Linux job also installs and removes the `.deb` on Ubuntu 22.04 and
   the `.rpm` on Fedora (in containers), and the Flatpak job installs the
   bundle and runs `ariadne --version` in the sandbox.

## How it works

- `.github/workflows/release.yml` — tag-triggered matrix. Each OS builds
  natively (no cross-compiling) and packages the platform way:
  - macOS: two `cargo build --release` runs (`aarch64` + `x86_64`) fused
    with `lipo`, bundled as `Ariadne.app` (`dist/macos/Info.plist`,
    `app/assets/icon.icns`), wrapped in a DMG via `hdiutil`.
  - Windows: `cargo build --release` (embeds `app/assets/icon.ico` via
    `app/build.rs` + `winres`), installer compiled by Inno Setup from
    `dist/windows/app.iss`.
  - Linux: `dist/linux/package.sh` builds with `cargo zigbuild` against
    **glibc 2.35** (whatever the runner has: a plain `cargo build` on a
    current runner needs its newer glibc, and the package then refuses to
    install on Ubuntu 24.04, 22.04 or Mint), checks no symbol needs more,
    and packages the tarball, the `.deb` and `.rpm` (nfpm,
    `dist/linux/nfpm.yaml`) and the AppImage (appimagetool, pinned; it
    carries Ubuntu 22.04's `libxkbcommon-x11`, which GTK desktops often
    lack). `dist/linux/flatpak-bundle.sh` then repackages the `.deb` as a
    Flatpak (`dist/linux/flatpak/io.jennraeross.ariadne.yml`,
    freedesktop runtime 25.08). Desktop file, AppStream metadata and icon
    are named after the app id `io.jennraeross.ariadne`, which is
    also the window's Wayland app id / X11 class (`APP_ID` in
    `app/src/lib.rs`).
- `.github/workflows/ci.yml` — every push/PR: `cargo test` and the
  `cargo-deny` license/advisory audit (`deny.toml`).
- No code signing yet: adding it later is config + secrets only
  (Apple Developer ID + notarization, Authenticode cert) — no code changes.

## Local release builds

```sh
cd app
cargo build --release          # native binary (runs on this machine's glibc and newer)
cargo deny check               # license + advisory audit
```

Linux packages that run on older distributions too (needs `zig`,
`cargo install --locked cargo-zigbuild`, and
[nfpm](https://nfpm.goreleaser.com) for the `.deb`/`.rpm`; appimagetool and
patchelf are downloaded, checksum-pinned, when missing). Output goes to
`dist/release/`:

```sh
dist/linux/package.sh                          # tar.gz, deb, rpm, AppImage
dist/linux/package.sh --formats "tar deb"      # only some of them
dist/linux/flatpak-bundle.sh                   # Flatpak from the .deb (flatpak-builder)
```
