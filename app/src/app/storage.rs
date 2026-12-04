//! Where data lives and how it gets there: library and window files, atomic
//! writes, legacy migrations, and the iCloud/Drive mirrors.

use std::path::PathBuf;

use crate::{Group, Section, Sheet, WindowState, WritingApp};

impl WritingApp {
    /// Path of the persisted library file in the OS app-data folder.
    /// Tests can redirect this with the `ARIADNE_LIBRARY_PATH` env var.
    pub(crate) fn library_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ARIADNE_LIBRARY_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        directories::ProjectDirs::from("com", "craft-anything", "ariadne")
            .map(|dirs| dirs.data_dir().join("library.json"))
    }

    /// Path of the persisted main-window geometry (`window.json` next to
    /// the library). Tests can redirect this with `ARIADNE_WINDOW_PATH`.
    pub(crate) fn window_state_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ARIADNE_WINDOW_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        Self::library_dir().map(|d| d.join("window.json"))
    }

    /// Load the persisted window geometry, if any. Corrupt or unusable
    /// files are ignored so the app falls back to the default size.
    /// Browser build: the canvas fills its page element; no geometry persists.
    pub(crate) fn load_window_state() -> Option<WindowState> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let path = Self::window_state_path()?;
        let bytes = std::fs::read(&path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let state: WindowState = serde_json::from_slice(&bytes).ok()?;
        state.sanitized()
    }

    /// Persist the window geometry (best effort: failures are ignored so
    /// a move/resize never breaks the editor). Browser build: no-op.
    pub(crate) fn save_window_state(state: &WindowState) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(path) = Self::window_state_path() else {
            return;
        };
        if let Ok(text) = serde_json::to_string_pretty(state) {
            Self::atomic_write(&path, text.as_bytes());
        }
    }

    /// Persist the window state for an in-session preference change. Same
    /// file and format, without the fsync so a slider drag does not block
    /// on the disk; the rename keeps it atomic and the write immediately
    /// visible to a restart.
    pub(crate) fn save_window_state_quick(state: &WindowState) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(path) = Self::window_state_path() else {
            return;
        };
        if let Ok(text) = serde_json::to_string_pretty(state) {
            Self::atomic_write_relaxed(&path, text.as_bytes());
        }
    }

    /// Observe the main viewport each frame and persist moves, resizes,
    /// and maximize flips. Drag writes are throttled and first-second
    /// frames are never written (transient startup sizes must not clobber
    /// a good `window.json`); the close frame always flushes so a quick
    /// resize-then-quit is kept. Minimized frames are skipped so
    /// restoring doesn't reopen minimized.
    pub(crate) fn track_window_state(&mut self, ctx: &egui::Context) {
        // Browser build: no window geometry persists.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        // Screenshot runs must not clobber the user's geometry.
        if self.screenshot_path.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let t0 = *self.window_t0.get_or_insert(now);
        let (inner, pos, maximized, minimized, closing) = ctx.input(|i| {
            let v = i.viewport();
            // Persist the OUTER position on every platform. (winit sets the
            // *inner* position at creation on macOS, but eframe immediately
            // overrides it with `set_outer_position` using this same value
            // — see `apply_viewport_builder_to_window` — so the outer rect
            // is what round-trips. Saving inner here drifts +titlebar each
            // launch.)
            let pos = v.outer_rect.map(|r| r.min);
            (
                // Wayland withholds window positions, so egui-winit cannot
                // build `inner_rect` there. The screen rect is the same
                // inner area and is always present.
                v.inner_rect
                    .map(|r| r.size())
                    .or_else(|| Some(i.viewport_rect().size())),
                pos,
                v.maximized.unwrap_or(false),
                v.minimized.unwrap_or(false),
                v.close_requested(),
            )
        });
        if minimized {
            return;
        }
        let Some(size) = inner else {
            return;
        };
        if !size.x.is_finite() || !size.y.is_finite() {
            return;
        }
        if size.x < 100.0 || size.y < 100.0 {
            return;
        }
        let mut candidate = if maximized {
            // Keep the last normal geometry so un-maximizing restores it.
            let mut base = self.last_window_state.unwrap_or(WindowState {
                width: size.x,
                height: size.y,
                x: pos.map(|p| p.x),
                y: pos.map(|p| p.y),
                maximized: true,
                ui_scale: self.ui_scale,
                scroll_speed: self.scroll_speed,
            });
            base.maximized = true;
            base.ui_scale = self.ui_scale;
            base.scroll_speed = self.scroll_speed;
            if let Some(last) = self.last_window_state {
                if !last.maximized {
                    base.width = last.width;
                    base.height = last.height;
                    base.x = last.x;
                    base.y = last.y;
                }
            }
            base
        } else {
            WindowState {
                width: size.x,
                height: size.y,
                x: pos.map(|p| p.x),
                y: pos.map(|p| p.y),
                maximized: false,
                ui_scale: self.ui_scale,
                scroll_speed: self.scroll_speed,
            }
        };
        if let Some(x) = candidate.x {
            if !x.is_finite() {
                candidate.x = None;
            }
        }
        if let Some(y) = candidate.y {
            if !y.is_finite() {
                candidate.y = None;
            }
        }
        candidate.width = candidate.width.clamp(400.0, 5000.0);
        candidate.height = candidate.height.clamp(300.0, 5000.0);
        if Some(candidate) == self.last_window_state {
            return;
        }
        // Throttle drag writes, but never the close frame: deferring the
        // write keeps `last_window_state` stale on purpose so the change
        // is retried next frame instead of being lost.
        let past_grace = now - t0 >= 1.0;
        let past_throttle = now - self.last_window_save >= 0.5;
        if closing || (past_grace && past_throttle) {
            Self::save_window_state(&candidate);
            self.last_window_state = Some(candidate);
            self.last_window_save = now;
        }
    }

    /// Last-resort flush of the observed window geometry. The close frame
    /// already writes through `track_window_state`; this covers shutdown
    /// paths that never run another frame.
    pub(crate) fn flush_window_state(&self) {
        if self.screenshot_path.is_some() {
            return;
        }
        // Still settling (see `window_t0`): don't let a transient first
        // frame clobber a good file.
        if self.window_t0.is_none() {
            return;
        }
        let Some(state) = self.last_window_state else {
            return;
        };
        if Self::load_window_state() == Some(state) {
            return;
        }
        Self::save_window_state(&state);
    }

    /// First-run move from the legacy `com.craft-anything.ulysses` folder:
    /// copies the library plus the styles and assets folders into the new
    /// `com.craft-anything.ariadne` location. Runs only when the new
    /// library does not exist yet, so it never overwrites anything, and
    /// stays out of the way of the test storage override.
    pub(crate) fn migrate_legacy_library() {
        if std::env::var("ARIADNE_LIBRARY_PATH").is_ok_and(|p| !p.is_empty()) {
            return;
        }
        let Some(new_path) = Self::library_path() else {
            return;
        };
        if new_path.exists() {
            return;
        }
        let old_dir = directories::ProjectDirs::from("com", "craft-anything", "ulysses")
            .map(|dirs| dirs.data_dir().to_path_buf());
        let Some(old_dir) = old_dir else {
            return;
        };
        Self::migrate_legacy_library_from(&old_dir, &new_path);
    }

    /// Copy a legacy library folder into a fresh location: `library.json`
    /// plus the styles and assets folders renamed to their new homes.
    /// Skipped when the destination already exists, so it never overwrites.
    pub(crate) fn migrate_legacy_library_from(
        old_dir: &std::path::Path,
        new_path: &std::path::Path,
    ) {
        if new_path.exists() || !old_dir.join("library.json").exists() {
            return;
        }
        let Some(new_dir) = new_path.parent() else {
            return;
        };
        // Best effort: the app must start even when the old folder is
        // unreadable, so every failure is silently ignored.
        let _ = std::fs::create_dir_all(new_dir);
        let _ = std::fs::create_dir_all(new_dir.join("ariadne-styles"));
        let _ = std::fs::create_dir_all(new_dir.join("ariadne-assets"));
        let _ = std::fs::copy(old_dir.join("library.json"), new_path);
        Self::copy_dir_contents(
            &old_dir.join("ulysses-styles"),
            &new_dir.join("ariadne-styles"),
        );
        Self::copy_dir_contents(
            &old_dir.join("ulysses-assets"),
            &new_dir.join("ariadne-assets"),
        );
    }

    /// Copy flat file contents from one folder to another, skipping
    /// subdirectories. Used once by the legacy data migration.
    pub(crate) fn copy_dir_contents(from: &std::path::Path, to: &std::path::Path) {
        let Ok(entries) = std::fs::read_dir(from) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name() {
                let _ = std::fs::copy(&path, to.join(name));
            }
        }
    }

    /// Non-cryptographic content hash for change detection.
    pub(crate) fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Atomic file write: temp file in the same directory, fsync, rename.
    /// Readers never see a torn file, which is what makes the synced store
    /// safe to read at any moment. Returns false on any failure.
    pub(crate) fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> bool {
        Self::atomic_write_impl(path, bytes, true)
    }

    /// [`Self::atomic_write`] without the fsync. The rename still swaps the
    /// file atomically and the data outlives the process, so an app crash
    /// loses nothing; only a power cut within the last few seconds can.
    /// Used for continuously rewritten preferences, where an fsync per
    /// slider frame would stutter.
    pub(crate) fn atomic_write_relaxed(path: &std::path::Path, bytes: &[u8]) -> bool {
        Self::atomic_write_impl(path, bytes, false)
    }

    pub(crate) fn atomic_write_impl(path: &std::path::Path, bytes: &[u8], sync: bool) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        static WRITE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = WRITE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = parent.join(format!(".tmp-{}-{nonce}", std::process::id()));
        let Ok(mut file) = std::fs::File::create(&tmp) else {
            return false;
        };
        use std::io::Write as _;
        let written = file.write_all(bytes).is_ok() && (!sync || file.sync_all().is_ok());
        if !written {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        drop(file);
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        true
    }

    /// Directory holding the local `library.json`.
    pub(crate) fn library_dir() -> Option<PathBuf> {
        Self::library_path()?.parent().map(|p| p.to_path_buf())
    }

    /// The user's iCloud Drive folder, if iCloud Drive is enabled.
    #[cfg(target_os = "macos")]
    pub(crate) fn icloud_drive_dir() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        let p = PathBuf::from(home).join("Library/Mobile Documents/com~apple~CloudDocs");
        p.is_dir().then_some(p)
    }

    /// Directory of the iCloud store (`library.json` + mirror tree).
    /// Explicit anchor wins (Settings move), then the test override, then
    /// iCloud Drive, else a local fallback next to the library.
    pub(crate) fn icloud_store_dir(anchor: Option<&str>) -> Option<PathBuf> {
        if let Some(a) = anchor {
            if !a.is_empty() {
                return Some(PathBuf::from(a));
            }
        }
        if let Ok(p) = std::env::var("ARIADNE_ICLOUD_DIR") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        if let Some(drive) = Self::icloud_drive_dir() {
            return Some(drive.join("Ariadne"));
        }
        Self::library_dir().map(|d| d.join("icloud"))
    }

    /// Path of the synced iCloud `library.json`, if resolvable.
    pub(crate) fn icloud_library_path(anchor: Option<&str>) -> Option<PathBuf> {
        Self::icloud_store_dir(anchor).map(|d| d.join("library.json"))
    }

    /// Filename-safe stem for mirror files. Letters, digits, spaces and
    /// dashes survive; anything else (including `/`) is stripped.
    /// Falls back to "Untitled" so every sheet gets a file.
    pub(crate) fn mirror_stem(title: &str) -> String {
        let s = Self::sanitize_style_name(title);
        if s.is_empty() {
            "Untitled".to_string()
        } else {
            s
        }
    }

    /// Attachment ids referenced by the given sheets' Markdown
    /// (`![alt](attachment:<id>)`, standalone or inline).
    pub(crate) fn referenced_attachments(sheets: &[Sheet]) -> Vec<String> {
        let mut ids = Vec::new();
        for s in sheets {
            let text = &s.content;
            let mut rest = text.as_str();
            while let Some(pos) = rest.find("attachment:") {
                let after = &rest[pos + "attachment:".len()..];
                let id: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
                rest = after;
            }
        }
        ids
    }

    /// Mirror one section as a tree of folders and Markdown files,
    /// plus the attachments they reference. Managed files carry a header
    /// comment and are rewritten/pruned on every save — the JSON store
    /// stays the source of truth, the folder is for transparency (Finder,
    /// Spotlight, other editors for reading).
    pub(crate) fn sync_section_mirror(&mut self, store_dir: &std::path::Path, section: Section) {
        // Resolve each iCloud group's folder path, guarding against parent
        // cycles by capping the walk at the group count.
        let group_dir = |groups: &[Group],
                         gi: usize,
                         root: &std::path::Path,
                         memo: &mut std::collections::HashMap<usize, PathBuf>|
         -> PathBuf {
            if let Some(p) = memo.get(&gi) {
                return p.clone();
            }
            let mut chain: Vec<usize> = Vec::new();
            let mut cur = Some(gi);
            let mut guard = groups.len() + 1;
            let mut base: Option<PathBuf> = None;
            while let Some(i) = cur {
                if let Some(p) = memo.get(&i) {
                    base = Some(p.clone());
                    break;
                }
                if guard == 0 {
                    break;
                }
                chain.push(i);
                guard -= 1;
                cur = groups.get(i).and_then(|g| g.parent);
            }
            // Start from the memoized ancestor dir, or root for top-level.
            let mut path = base.unwrap_or_else(|| root.to_path_buf());
            // Sibling dedup so same-named groups never share a folder.
            let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
            if let Ok(entries) = std::fs::read_dir(&path) {
                for e in entries.flatten() {
                    if e.path().is_dir() {
                        if let Some(n) = e.file_name().to_str() {
                            used.insert(n.to_string());
                        }
                    }
                }
            }
            for i in chain.into_iter().rev() {
                let base = Self::mirror_stem(&groups[i].name);
                let mut name = base.clone();
                let mut n = 2;
                while used.contains(&name) {
                    name = format!("{base} {n}");
                    n += 1;
                }
                used.insert(name.clone());
                path = path.join(name);
                memo.insert(i, path.clone());
            }
            path
        };
        let mut memo: std::collections::HashMap<usize, PathBuf> = std::collections::HashMap::new();
        // Map merged group index -> dir, for sheets and dedup bookkeeping.
        let mut dir_of: std::collections::HashMap<usize, PathBuf> =
            std::collections::HashMap::new();
        for (gi, g) in self.groups.iter().enumerate() {
            if g.section == section {
                dir_of.insert(gi, group_dir(&self.groups, gi, store_dir, &mut memo));
            }
        }
        let ungrouped = store_dir.join("Ungrouped");
        // Write one file per non-trashed section sheet.
        let mut written: Vec<PathBuf> = Vec::new();
        let mut used_in: std::collections::HashMap<PathBuf, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        let mut failure: Option<String> = None;
        for s in self
            .sheets
            .iter()
            .filter(|s| s.section == section && !s.trashed && s.conflict_of.is_none())
        {
            let dir = s
                .group
                .and_then(|g| dir_of.get(&g).cloned())
                .unwrap_or_else(|| ungrouped.clone());
            let _ = std::fs::create_dir_all(&dir);
            let used = used_in.entry(dir.clone()).or_default();
            let base = Self::mirror_stem(&Self::inferred_title(&s.content));
            // Within-pass dedup only: stable names across saves come free
            // because vec order is stable, and stale files are pruned below.
            let mut name = format!("{base}.md");
            let mut n = 2;
            while used.contains(&name) {
                name = format!("{base} {n}.md");
                n += 1;
            }
            used.insert(name.clone());
            let path = dir.join(name);
            let text = format!(
                "<!-- Managed by Ariadne — edits here are overwritten on the next save. -->\n\n{}",
                s.content
            );
            let hash = Self::hash_bytes(text.as_bytes());
            // Unchanged saves only stat the file; reading every mirror file
            // (and every attachment) on each keystroke was the bulk of the
            // save cost. A changed mtime/size still triggers the content
            // comparison, and an outside edit is overwritten as before.
            let meta = std::fs::metadata(&path).ok();
            let cached = self.mirror_files.get(&path);
            let unchanged = match (cached, &meta) {
                (Some(state), Some(meta)) => {
                    state.hash == hash
                        && state.len == meta.len()
                        && state.mtime == meta.modified().ok()
                }
                _ => false,
            };
            if !unchanged {
                let same = std::fs::read_to_string(&path)
                    .map(|old| old == text)
                    .unwrap_or(false);
                let written_ok = same || Self::atomic_write(&path, text.as_bytes());
                if written_ok {
                    let meta = std::fs::metadata(&path).ok();
                    self.mirror_files.insert(
                        path.clone(),
                        MirrorFileState {
                            mtime: meta.as_ref().and_then(|m| m.modified().ok()),
                            len: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                            hash,
                        },
                    );
                } else {
                    // Never cache a failed write: the stale file's metadata
                    // would match the new hash and mask the failure forever.
                    self.mirror_files.remove(&path);
                    failure.get_or_insert_with(|| {
                        format!(
                            "Could not update {} (disk full, read-only, or permission denied)",
                            path.display()
                        )
                    });
                }
            }
            written.push(path);
        }
        self.mirror_files
            .retain(|path, _| written.iter().any(|p| p == path));
        // Prune stale mirror files (*.md we did not write this pass).
        Self::prune_mirror(store_dir, &written);
        // Sync referenced attachments alongside the mirror.
        let attachment_failure = self.sync_section_attachments(store_dir, section);
        self.record_mirror_result(store_dir, failure.or(attachment_failure));
    }

    /// Remember the last mirror failure for one store, or clear it after a
    /// clean pass. The local library is already saved, so this is a sync
    /// warning rather than a save failure.
    fn record_mirror_result(&mut self, store_dir: &std::path::Path, error: Option<String>) {
        match error {
            Some(error) => self.mirror_error = Some((store_dir.to_path_buf(), error)),
            None => {
                if self
                    .mirror_error
                    .as_ref()
                    .is_some_and(|(dir, _)| dir == store_dir)
                {
                    self.mirror_error = None;
                }
            }
        }
    }

    /// Copy images referenced by the section's sheets into the store's
    /// `attachments/` folder, and prune ones no sheet references anymore.
    /// Keeps synced sheets renderable on devices without the local assets.
    pub(crate) fn sync_section_attachments(
        &mut self,
        store_dir: &std::path::Path,
        section: Section,
    ) -> Option<String> {
        let mut failure: Option<String> = None;
        let dir = store_dir.join("attachments");
        let section_sheets: Vec<&Sheet> = self
            .sheets
            .iter()
            .filter(|s| s.section == section)
            .collect();
        let mut wanted: Vec<(String, String)> = Vec::new();
        for id in
            Self::referenced_attachments(&section_sheets.into_iter().cloned().collect::<Vec<_>>())
        {
            if let Some(meta) = self.attached_images.iter().find(|a| a.id == id) {
                wanted.push((meta.id.clone(), meta.ext.clone()));
            }
        }
        let local_dir = Self::assets_dir();
        let mut keep: Vec<String> = Vec::new();
        for (id, ext) in &wanted {
            let dest = dir.join(format!("{id}.{ext}"));
            keep.push(dest.to_string_lossy().to_string());
            let src = local_dir.as_ref().map(|d| d.join(format!("{id}.{ext}")));
            let src_meta = src.as_ref().and_then(|p| std::fs::metadata(p).ok());
            let dst_meta = std::fs::metadata(&dest).ok();
            let cached = self.mirror_assets.get(&dest);
            let unchanged = match (cached, &src_meta, &dst_meta) {
                (Some(state), Some(src), Some(dst)) => {
                    state.src_len == src.len()
                        && state.src_mtime == src.modified().ok()
                        && state.dst_len == dst.len()
                        && state.dst_mtime == dst.modified().ok()
                }
                _ => false,
            };
            if unchanged {
                continue;
            }
            let src_bytes = src.as_ref().and_then(|p| std::fs::read(p).ok());
            let same = src_bytes
                .as_ref()
                .map(|b| std::fs::read(&dest).map(|old| old == *b).unwrap_or(false));
            let mut copied = true;
            if same != Some(true) {
                if let Some(b) = src_bytes {
                    let _ = std::fs::create_dir_all(&dir);
                    copied = Self::atomic_write(&dest, &b);
                }
            }
            if copied {
                let src_meta = src.as_ref().and_then(|p| std::fs::metadata(p).ok());
                let dst_meta = std::fs::metadata(&dest).ok();
                self.mirror_assets.insert(
                    dest,
                    MirrorAssetState {
                        src_mtime: src_meta.as_ref().and_then(|m| m.modified().ok()),
                        src_len: src_meta.as_ref().map(|m| m.len()).unwrap_or(0),
                        dst_mtime: dst_meta.as_ref().and_then(|m| m.modified().ok()),
                        dst_len: dst_meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    },
                );
            } else {
                // Same rule as the Markdown mirror: no cache entry for a
                // failed write, or the next pass would skip the retry.
                self.mirror_assets.remove(&dest);
                failure.get_or_insert_with(|| {
                    format!(
                        "Could not copy {} (disk full, read-only, or permission denied)",
                        dest.display()
                    )
                });
            }
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && !keep.iter().any(|k| *k == p) {
                    let _ = std::fs::remove_file(&p);
                    self.mirror_assets.remove(&p);
                }
            }
        }
        failure
    }

    /// Delete mirror `*.md` files we did not write this pass, then remove
    /// directories left empty — except the store root and `attachments/`,
    /// which belong to the sync payload rather than the mirror.
    pub(crate) fn prune_mirror(store_dir: &std::path::Path, written: &[PathBuf]) {
        fn visit(dir: &std::path::Path, root: &std::path::Path, written: &[PathBuf]) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    // Never descend into the attachments payload dir.
                    if p.file_name().map(|n| n == "attachments").unwrap_or(false) && dir == root {
                        continue;
                    }
                    visit(&p, root, written);
                } else if p.extension().and_then(|e| e.to_str()) == Some("md")
                    && !written.contains(&p)
                {
                    // Only remove files Ariadne wrote. A user's own notes
                    // dropped into the synced folder must survive pruning.
                    let managed = std::fs::read_to_string(&p)
                        .map(|text| text.starts_with("<!-- Managed by Ariadne"))
                        .unwrap_or(false);
                    if managed {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            if dir != root
                && std::fs::read_dir(dir)
                    .map(|mut e| e.next().is_none())
                    .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(dir);
            }
        }
        visit(store_dir, store_dir, written);
    }

    /// Move the iCloud store (library file, mirror tree, attachments) to a
    /// new home. Flushes first, merges anything already at the destination
    /// (another device may have gotten there first), copies the tree over,
    /// then flips the anchor and saves there. The old files are left in
    /// place; merging makes any later reunion a no-op.
    pub(crate) fn move_icloud_store(&mut self, dest: std::path::PathBuf) {
        // Flush first so the copy captures the latest state.
        self.save_library();
        let Some(src) = Self::icloud_store_dir(self.icloud_dir.as_deref()) else {
            self.status = "Could not locate the iCloud store".to_string();
            return;
        };
        if src == dest {
            self.status = "Already using that folder".to_string();
            return;
        }
        // Adopt anything already waiting at the destination before we
        // overwrite it: two devices moving at once must union, not clobber.
        let dest_lib = dest.join("library.json");
        if dest_lib.is_file() {
            Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                &dest_lib,
                &mut self.sync_hashes,
                "icloud",
            );
        }
        if let Err(e) = Self::copy_dir_recursive(&src, &dest) {
            self.status = format!("Could not copy the iCloud store: {e}");
            return;
        }
        self.icloud_dir = Some(dest.to_string_lossy().to_string());
        self.reset_word_baseline();
        self.save_library();
        if dest.join("library.json").is_file() {
            self.status = format!("iCloud section now syncs via {}", dest.display());
        } else {
            self.status = "Move failed: the new store is not writable".to_string();
        }
    }

    /// Recursive directory copy (files only; symlinks are skipped).
    /// Skips the destination itself so moving *into* a subdirectory of the
    /// source terminates instead of nesting forever.
    pub(crate) fn copy_dir_recursive(
        from: &std::path::Path,
        to: &std::path::Path,
    ) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let src = entry.path();
            if src == to {
                continue;
            }
            let dst = to.join(entry.file_name());
            let ft = entry.file_type()?;
            if ft.is_dir() {
                Self::copy_dir_recursive(&src, &dst)?;
            } else if ft.is_file() {
                std::fs::copy(&src, &dst)?;
            }
        }
        Ok(())
    }

    /// Whole-file iCloud conflict copies (`library (…conflict…).json`)
    /// waiting in the store dir. Each is merged exactly once, then archived.
    pub(crate) fn icloud_conflict_siblings(store_path: &std::path::Path) -> Vec<PathBuf> {
        let Some(dir) = store_path.parent() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() || p == store_path {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if p.extension().and_then(|e| e.to_str()) == Some("json") && name.contains("conflict") {
                out.push(p);
            }
        }
        out.sort();
        out
    }
}

impl WritingApp {
    /// The user's iCloud Drive folder, if iCloud Drive is enabled.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn icloud_drive_dir() -> Option<PathBuf> {
        None
    }
}

/// Last-written state of one iCloud/Drive mirror file, so unchanged saves
/// can skip re-reading it. Keyed by the destination path.
pub(crate) struct MirrorFileState {
    // File metadata uses std's clock even on wasm (our `SystemTime` alias
    // is web_time there, which is a different type).
    pub(crate) mtime: Option<std::time::SystemTime>,
    pub(crate) len: u64,
    pub(crate) hash: u64,
}

/// Last-copied state of one mirrored attachment. Both source and
/// destination metadata are compared, so a changed file is re-copied.
pub(crate) struct MirrorAssetState {
    pub(crate) src_mtime: Option<std::time::SystemTime>,
    pub(crate) src_len: u64,
    pub(crate) dst_mtime: Option<std::time::SystemTime>,
    pub(crate) dst_len: u64,
}
