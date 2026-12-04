// Windows-only: embed the app icon and version metadata in the .exe.
// Inert on other hosts (winres is a Windows-only build-dependency).
//
// Also records the short git revision so Settings shows which build is
// running: a stale binary was mistaken for a source bug more than once.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
}

fn git_hash() -> Option<String> {
    let hash = git(&["rev-parse", "--short=7", "HEAD"])?;
    if hash.is_empty() || hash.len() > 40 {
        None
    } else {
        Some(hash)
    }
}

fn main() {
    // `HEAD` only changes on a branch switch: committing on a branch rewrites
    // `refs/heads/*`, which the elapsed-time check would never see, leaving
    // the embedded revision stale. The reflog is appended on every commit, so
    // watching both (inside the resolved git dir, which handles worktrees)
    // keeps the hash current. Without git, fall back to the package-relative
    // path.
    match git(&["rev-parse", "--absolute-git-dir"]) {
        Some(dir) => {
            for name in ["HEAD", "logs/HEAD"] {
                let path = Path::new(&dir).join(name);
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
        None => println!("cargo:rerun-if-changed=../.git/HEAD"),
    }
    if let Some(hash) = git_hash() {
        println!("cargo:rustc-env=ARIADNE_GIT_HASH={hash}");
    }
    #[cfg(windows)]
    windows_metadata();
}

#[cfg(windows)]
fn windows_metadata() {
    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/icon.ico");
    res.set("FileDescription", "Ariadne writing workspace");
    res.set("ProductName", "Ariadne");
    if let Err(e) = res.compile() {
        eprintln!("winres failed (non-fatal): {e}");
    }
}
