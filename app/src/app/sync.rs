//! Google Drive sync: the worker handshake, event handling, and building the
//! push package.

use crate::{
    default_editor_font_size, gdrive, AppTheme, ExportFormat, GdriveMode, GdriveWorker,
    PresentAspect, SavedLibrary, Section, SidebarSelection, SmartFilter, SystemTime, Tombstone,
    WritingApp,
};

/// Local library JSON plus the staged mirror files, ready for upload.
type GdrivePush = (Vec<u8>, Vec<(String, Vec<u8>)>);

impl WritingApp {
    pub(crate) fn gdrive_configured() -> bool {
        gdrive::client_id().is_some() && gdrive::client_secret().is_some()
    }

    /// Spawn the sync worker on first use and learn the auth state.
    /// Silent until the user connects: no tokens means SignedOut, and the
    /// UI offers Connect. Browser build: never runs (see the early return).
    pub(crate) fn ensure_gdrive_worker(&mut self) {
        // Browser build: Drive sync is a native-only feature; the section
        // stays hidden via `visible_sections` and the worker never starts.
        if cfg!(target_arch = "wasm32") {
            self.gdrive.mode = GdriveMode::Disabled;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.gdrive.worker.is_some() {
                return;
            }
            if !Self::gdrive_configured() {
                self.gdrive.mode = GdriveMode::Disabled;
                return;
            }
            let (job_tx, job_rx) = std::sync::mpsc::channel();
            let (ev_tx, ev_rx) = std::sync::mpsc::channel();
            let handle = gdrive::spawn_worker(Box::new(gdrive::KeyringTokenStore), job_rx, ev_tx);
            self.gdrive.worker = Some(GdriveWorker {
                tx: job_tx,
                rx: ev_rx,
                handle,
            });
            self.gdrive_send(gdrive::DriveJob::CheckAuth);
        }
    }

    /// Send a job when a worker exists and none is in flight.
    pub(crate) fn gdrive_send(&mut self, job: gdrive::DriveJob) -> bool {
        let Some(w) = self.gdrive.worker.as_ref() else {
            return false;
        };
        if self.gdrive.busy {
            return false;
        }
        if w.tx.send(job).is_err() {
            return false;
        }
        self.gdrive.busy = true;
        true
    }

    /// Drain worker events; called every frame so login URLs and merges
    /// land promptly. Follow-up jobs (merge-then-push) run inline.
    pub(crate) fn gdrive_poll(&mut self, ctx: &egui::Context) {
        let events: Vec<gdrive::DriveEvent> = self
            .gdrive
            .worker
            .as_ref()
            .map(|w| w.rx.try_iter().collect())
            .unwrap_or_default();
        for ev in events {
            self.gdrive_on_event(ctx, ev);
        }
    }

    /// Per-frame Drive tick: worker startup, event drain, quiet push after
    /// edits, and the background poll.
    pub(crate) fn gdrive_tick(&mut self, ctx: &egui::Context) {
        self.ensure_gdrive_worker();
        self.gdrive_poll(ctx);
        if self.gdrive.mode != GdriveMode::SignedIn {
            return;
        }
        let now = ctx.input(|i| i.time);
        // Edits coalesce: push once typing has been quiet a few seconds.
        if !self.gdrive.busy
            && self.gdrive.pending_push
            && self.gdrive.quiet_since_save() > Self::GDRIVE_PUSH_QUIET_SECS
        {
            self.gdrive.pending_push = false;
            self.gdrive_send(gdrive::DriveJob::Pull { then_push: true });
            return;
        }
        if !self.gdrive.busy && now - self.gdrive.last_poll > Self::GDRIVE_POLL_SECS {
            self.gdrive.last_poll = now;
            self.gdrive_send(gdrive::DriveJob::Pull { then_push: false });
        }
    }

    /// Handle one worker event. Runs on the UI thread with full app access.
    pub(crate) fn gdrive_on_event(&mut self, _ctx: &egui::Context, ev: gdrive::DriveEvent) {
        match ev {
            gdrive::DriveEvent::LoginUrl(url) => {
                gdrive::open_url(&url);
                self.status = "Continue signing in with Google in your browser…".to_string();
                // Login still in flight; busy stays true.
            }
            gdrive::DriveEvent::Authed { email } => {
                self.gdrive.mode = GdriveMode::SignedIn;
                self.gdrive.email = email.clone();
                self.gdrive.busy = false;
                self.status = if email.is_empty() {
                    "Signed in to Google Drive".to_string()
                } else {
                    format!("Signed in to Google Drive as {email}")
                };
                // Converge immediately: adopt remote edits, then push local.
                self.gdrive_send(gdrive::DriveJob::Pull { then_push: true });
            }
            gdrive::DriveEvent::SignedOut => {
                if self.gdrive.mode != GdriveMode::Disabled {
                    self.gdrive.mode = GdriveMode::SignedOut;
                }
                self.gdrive.email.clear();
                self.gdrive.busy = false;
            }
            gdrive::DriveEvent::AuthFailed(msg) => {
                self.gdrive.busy = false;
                if self.gdrive.mode == GdriveMode::SigningIn {
                    self.gdrive.mode = GdriveMode::SignedOut;
                }
                self.status = format!("Google Drive: {msg}");
            }
            gdrive::DriveEvent::Pulled {
                store_json,
                then_push,
            } => {
                if let Some(bytes) = store_json {
                    self.gdrive.remote_exists = true;
                    if Self::merge_store_bytes(
                        &mut self.groups,
                        &mut self.sheets,
                        &mut self.tombstones,
                        &mut self.grammar.dict_adds,
                        &mut self.grammar.dict_removes,
                        &mut self.created_dates,
                        &mut self.group_styles,
                        &mut self.keyword_styles,
                        &mut self.daily_words,
                        &bytes,
                        &mut self.sync_hashes,
                        "gdrive",
                    ) {
                        self.status = "Synced changes from Google Drive".to_string();
                        self.ensure_visible_selection();
                        self.reset_word_baseline();
                        self.save_library();
                    }
                }
                if then_push {
                    if let Some((json, files)) = self.gdrive_build_push() {
                        // Push supersedes the save-time dirty flag: it was
                        // built from just-merged memory. The Pull job is done,
                        // so clear busy before queueing the push (gdrive_send
                        // refuses while busy).
                        self.gdrive.pending_push = false;
                        self.gdrive.busy = false;
                        self.gdrive_send(gdrive::DriveJob::PushNow {
                            store_json: json,
                            files,
                        });
                    } else {
                        self.gdrive.busy = false;
                    }
                } else {
                    self.gdrive.busy = false;
                }
            }
            gdrive::DriveEvent::Pushed { store_hash } => {
                self.sync_hashes.insert("gdrive".to_string(), store_hash);
                self.gdrive.remote_exists = true;
                self.gdrive.last_synced = Some(SystemTime::now());
                self.gdrive.busy = false;
                self.status = "Synced to Google Drive".to_string();
            }
            gdrive::DriveEvent::SyncError(msg) => {
                self.gdrive.busy = false;
                self.status = format!("Google Drive sync failed: {msg}");
            }
        }
    }

    /// Build the upload payload from merged memory: the Google-only store
    /// file plus the staged mirror tree. `None` when there is nothing to
    /// sync and no remote folder to clean up (never summons the folder).
    pub(crate) fn gdrive_build_push(&mut self) -> Option<GdrivePush> {
        let (ggroups, gmap) = Self::partition_groups(&self.groups, Section::GoogleDrive);
        let gsheets = Self::partition_sheets(&self.sheets, &gmap, Section::GoogleDrive);
        let gtombs: Vec<Tombstone> = self
            .tombstones
            .iter()
            .filter(|t| t.section == Section::GoogleDrive)
            .cloned()
            .collect();
        if gsheets.is_empty() && gtombs.is_empty() && !self.gdrive.remote_exists {
            return None;
        }
        let saved = SavedLibrary {
            groups: ggroups,
            sheets: gsheets,
            tombstones: gtombs,
            sheet_order: Vec::new(),
            selection: SidebarSelection::Filter(SmartFilter::All),
            selected_sheet: 0,
            selected_sheets: Vec::new(),
            group_material: true,
            export_css: String::new(),
            export_css_name: String::new(),
            export_author: String::new(),
            export_language: "en".to_string(),
            export_cover: None,
            smart_quotes: false,
            style_guide_added: true,
            style_guide_version: Self::STYLE_GUIDE_VERSION,
            present_demo_added: true,
            attached_fonts: Vec::new(),
            attached_images: Vec::new(),
            export_format: ExportFormat::default(),
            editor_font_size: default_editor_font_size(),
            sidebars_visible: true,
            library_visible: None,
            sheets_visible: None,
            word_goal: 0,
            daily_goal: 0,
            deadline: None,
            deadline_target: 0,
            daily_words: std::collections::HashMap::new(),
            app_theme: AppTheme::default(),
            editor_font_family: None,
            present_colors: Vec::new(),
            present_font_family: None,
            present_header_font: None,
            present_body_font: None,
            present_aspect: PresentAspect::default(),
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: self.grammar.enabled,
            spell_dialect: self.grammar.dialect,
            proof_language: self.grammar.language.clone(),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            focus_scope: self.focus_scope,
            style_visible: self.grammar.style_visible,
            created_dates: self.created_dates.clone(),
            group_styles: self.group_styles.clone(),
            keyword_styles: self.keyword_styles.clone(),
            dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
            dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
            dirty: false,
            version: 1,
        };
        let text = serde_json::to_string_pretty(&saved).ok()?;
        let stage = gdrive::staging_dir()?;
        if std::fs::create_dir_all(&stage).is_err() {
            return None;
        }
        self.sync_section_mirror(&stage, Section::GoogleDrive);
        let mut files = Vec::new();
        Self::collect_staging_files(&stage, &stage, &mut files);
        Some((text.into_bytes(), files))
    }

    /// Recursively read the staging dir as `(relative/path, bytes)` pairs.
    pub(crate) fn collect_staging_files(
        stage: &std::path::Path,
        dir: &std::path::Path,
        out: &mut Vec<(String, Vec<u8>)>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut names: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        names.sort();
        for path in names {
            if path.is_dir() {
                Self::collect_staging_files(stage, &path, out);
            } else if path.is_file() {
                if let Ok(rel) = path.strip_prefix(stage) {
                    if let Ok(bytes) = std::fs::read(&path) {
                        out.push((rel.to_string_lossy().replace('\\', "/"), bytes));
                    }
                }
            }
        }
    }

    /// Mark local state dirty for Drive after any save. Uploads go out
    /// after a short quiet period (see [`Self::gdrive_tick`]).
    pub(crate) fn gdrive_mark_dirty(&mut self) {
        if self.gdrive.mode != GdriveMode::SignedIn {
            return;
        }
        self.gdrive.pending_push = true;
        self.gdrive.last_edit = Some(SystemTime::now());
    }
}
