//! Saving and loading the library: the debounce, the web slot, merging other
//! devices' edits, and the iCloud fallback.

use std::time::Duration;

use crate::{
    default_editor_font_size, grammar, AppTheme, ExportFormat, FocusScope, Group, GroupStyle,
    Instant, KeywordStyle, PresentAspect, SavedLibrary, Section, Sheet, SidebarSelection,
    SmartFilter, SystemTime, Tombstone, WritingApp,
};

impl WritingApp {
    /// Periodic background sync: every ~30s of app time, re-read the iCloud
    /// store and merge external changes (another device) into memory. Merges
    /// are union-based and never delete, so this is safe to run unattended;
    /// real conflicts surface as reviewable copies plus a status note.
    pub(crate) fn maybe_background_sync(&mut self, ctx: &egui::Context) {
        // Browser build: no iCloud store exists on web; sync never runs.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.last_sync_check < 30.0 {
            return;
        }
        self.last_sync_check = now;
        let anchor = self.icloud_dir.clone();
        let Some(ipath) = Self::icloud_library_path(anchor.as_deref()) else {
            return;
        };
        if ipath.exists()
            && Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                &ipath,
                &mut self.sync_hashes,
                "icloud",
            )
        {
            self.status = "Synced changes from another device".to_string();
            self.ensure_visible_selection();
            self.reset_word_baseline();
            self.save_library();
        }
    }

    /// Browser build: persist the whole library to its `localStorage` slot.
    /// Sync splits, mirrors, and hashes don't exist on web; a full quota
    /// surfaces once in the status bar instead of losing data silently.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn save_library_web(&mut self) {
        let sheet_order: Vec<String> = self.sheets.iter().map(|s| s.id.clone()).collect();
        let selection_id = match self.selection {
            SidebarSelection::Group(g) => self.groups.get(g).map(|gr| gr.id.clone()),
            SidebarSelection::Sheet(s) => self.sheets.get(s).map(|sh| sh.id.clone()),
            SidebarSelection::Filter(_) => None,
        };
        let selected_sheet_id = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        let selected_sheets_ids: Vec<String> = self
            .selected_sheets
            .iter()
            .filter_map(|i| self.sheets.get(*i).map(|s| s.id.clone()))
            .collect();
        let local_saved = SavedLibrary {
            version: 1,
            groups: self.groups.clone(),
            sheets: self.sheets.clone(),
            selection: self.selection,
            selected_sheet: self.selected_sheet,
            selected_sheets: self.selected_sheets.clone(),
            group_material: self.group_material,
            export_css: self.export_css.clone(),
            export_css_name: self.export_css_name.clone(),
            export_author: self.export_author.clone(),
            export_language: self.export_language.clone(),
            export_cover: self.export_cover.clone(),
            smart_quotes: self.smart_quotes,
            style_guide_added: self.style_guide_added,
            style_guide_version: self.style_guide_version,
            present_demo_added: self.present_demo_added,
            attached_fonts: self.attached_fonts.clone(),
            attached_images: self.attached_images.clone(),
            export_format: self.export_format,
            editor_font_size: self.editor_font_size,
            sidebars_visible: self.library_visible && self.sheets_visible,
            library_visible: Some(self.library_visible),
            sheets_visible: Some(self.sheets_visible),
            word_goal: self.word_goal,
            daily_goal: self.daily_goal,
            deadline: self.deadline,
            deadline_target: self.deadline_target,
            daily_words: self.daily_words.clone(),
            app_theme: self.app_theme,
            editor_font_family: self.editor_font_family.clone(),
            present_colors: self.present_colors.clone(),
            present_font_family: None,
            present_header_font: self.present_header_font.clone(),
            present_body_font: self.present_body_font.clone(),
            present_aspect: self.present_aspect,
            tombstones: self.tombstones.clone(),
            sheet_order,
            selection_id,
            selected_sheet_id,
            selected_sheets_ids,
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
        };
        match serde_json::to_string(&local_saved) {
            Ok(text) => {
                if crate::web::store_text(crate::web::LIBRARY_KEY, &text) {
                    self.note_save_success();
                } else {
                    self.note_save_failure(
                    "Browser storage is full or unavailable; changes are kept for this session only",
                );
                    if crate::web::note_quota_once() {
                        self.status =
                            "Browser storage is full: changes are kept for this session only"
                                .to_string();
                    }
                }
            }
            Err(e) => self.note_save_failure(format!("Could not encode the library: {e}")),
        }
    }

    /// Record a failed local write: the status bar turns red and a bounded
    /// retry is scheduled. Data stays in memory, so nothing is lost yet.
    pub(crate) fn note_save_failure(&mut self, reason: impl Into<String>) {
        self.save_error = Some(reason.into());
        self.save_retry_at = Some(Instant::now() + Duration::from_secs(5));
    }

    /// Clear the failure state after a successful local write.
    pub(crate) fn note_save_success(&mut self) {
        self.save_error = None;
        self.save_retry_at = None;
    }

    /// Defer a save until typing/navigation settles. Discrete actions that
    /// must be durable immediately still call [`Self::save_library`].
    pub(crate) fn schedule_save(&mut self) {
        self.save_pending = true;
        self.save_due = Some(Instant::now() + Self::SAVE_DEBOUNCE);
    }

    /// Flush the deferred save when due. Returns the wait until it is due.
    pub(crate) fn poll_pending_save(&mut self) -> Option<Duration> {
        if !self.save_pending {
            return None;
        }
        let now = Instant::now();
        match self.save_due {
            Some(due) if now < due => Some(due - now),
            _ => {
                self.save_library();
                None
            }
        }
    }

    /// Retry a failed local save. Returns the wait until the next attempt.
    pub(crate) fn poll_save_retry(&mut self) -> Option<Duration> {
        if self.save_error.is_none() {
            self.save_retry_at = None;
            return None;
        }
        let now = Instant::now();
        match self.save_retry_at {
            Some(at) if now < at => Some(at - now),
            _ => {
                self.save_retry_at = None;
                self.save_library();
                None
            }
        }
    }

    /// Drive deferred saves and retries from the frame loop. Requests a
    /// repaint at the deadline so a save still happens after typing stops.
    pub(crate) fn poll_saves(&mut self, ctx: &egui::Context) {
        if let Some(wait) = self.poll_pending_save() {
            ctx.request_repaint_after(wait);
        }
        if let Some(wait) = self.poll_save_retry() {
            ctx.request_repaint_after(wait);
        }
    }

    /// Write groups, sheets and selection to disk. Errors are ignored on
    /// purpose: the app must keep working even without a writable folder.
    ///
    /// The library is split across stores: Documents/GoogleDrive sections
    /// live in the local `library.json`; the iCloud section lives in the
    /// iCloud store (`icloud_store_dir`); the GoogleDrive section additionally
    /// syncs to a user-visible Google Drive folder (see [`Self::gdrive_tick`]).
    /// Before writing, each local store file is re-read: if it changed since
    /// we last saw it (another device), it is merged in first so saves never
    /// clobber remote edits.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn save_library(&mut self) {
        // Any explicit save supersedes a pending autosave.
        self.save_pending = false;
        self.save_due = None;
        // Browser build: single localStorage slot, no store split or merge.
        #[cfg(target_arch = "wasm32")]
        {
            self.save_library_web();
            return;
        }
        let Some(local_path) = Self::library_path() else {
            self.note_save_failure("No writable app-data folder is available");
            return;
        };
        let Some(local_dir) = local_path.parent().map(|p| p.to_path_buf()) else {
            self.note_save_failure("The library path has no parent folder");
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&local_dir) {
            self.note_save_failure(format!("Could not create {}: {e}", local_dir.display()));
            return;
        }
        let anchor = self.icloud_dir.clone();
        let icloud_path = Self::icloud_library_path(anchor.as_deref());

        // Merge any external changes into memory first, so what follows is
        // a merged save rather than a blind overwrite. The local store is
        // included so a second app instance (or an external edit) cannot be
        // clobbered by this one.
        let mut synced_note = false;
        if Self::merge_store_file(
            &mut self.groups,
            &mut self.sheets,
            &mut self.tombstones,
            &mut self.grammar.dict_adds,
            &mut self.grammar.dict_removes,
            &mut self.created_dates,
            &mut self.group_styles,
            &mut self.keyword_styles,
            &mut self.daily_words,
            &local_path,
            &mut self.sync_hashes,
            "local",
        ) {
            synced_note = true;
        }
        if let Some(ref ipath) = icloud_path {
            if Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                ipath,
                &mut self.sync_hashes,
                "icloud",
            ) {
                synced_note = true;
            }
        }
        if synced_note {
            self.status = "Synced changes from another device".to_string();
            self.ensure_visible_selection();
            self.reset_word_baseline();
        }

        // Partition memory into per-store parts with file-local indices.
        // The local file keeps the full library (all sections, merged
        // indices); the iCloud file holds only the iCloud section.
        let (icloud_groups, icloud_gmap) = Self::partition_groups(&self.groups, Section::ICloud);
        let icloud_sheets = Self::partition_sheets(&self.sheets, &icloud_gmap, Section::ICloud);
        let icloud_tombs: Vec<Tombstone> = self
            .tombstones
            .iter()
            .filter(|t| t.section == Section::ICloud)
            .cloned()
            .collect();

        let sheet_order: Vec<String> = self.sheets.iter().map(|s| s.id.clone()).collect();
        let selection_id = match self.selection {
            SidebarSelection::Group(g) => self.groups.get(g).map(|gr| gr.id.clone()),
            SidebarSelection::Sheet(s) => self.sheets.get(s).map(|sh| sh.id.clone()),
            SidebarSelection::Filter(_) => None,
        };
        let selected_sheet_id = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        let selected_sheets_ids: Vec<String> = self
            .selected_sheets
            .iter()
            .filter_map(|i| self.sheets.get(*i).map(|s| s.id.clone()))
            .collect();

        let local_saved = SavedLibrary {
            version: 1,
            groups: self.groups.clone(),
            sheets: self.sheets.clone(),
            selection: self.selection,
            selected_sheet: self.selected_sheet,
            selected_sheets: self.selected_sheets.clone(),
            group_material: self.group_material,
            export_css: self.export_css.clone(),
            export_css_name: self.export_css_name.clone(),
            export_author: self.export_author.clone(),
            export_language: self.export_language.clone(),
            export_cover: self.export_cover.clone(),
            smart_quotes: self.smart_quotes,
            style_guide_added: self.style_guide_added,
            style_guide_version: self.style_guide_version,
            present_demo_added: self.present_demo_added,
            attached_fonts: self.attached_fonts.clone(),
            attached_images: self.attached_images.clone(),
            export_format: self.export_format,
            editor_font_size: self.editor_font_size,
            sidebars_visible: self.library_visible && self.sheets_visible,
            library_visible: Some(self.library_visible),
            sheets_visible: Some(self.sheets_visible),
            word_goal: self.word_goal,
            daily_goal: self.daily_goal,
            deadline: self.deadline,
            deadline_target: self.deadline_target,
            daily_words: self.daily_words.clone(),
            app_theme: self.app_theme,
            editor_font_family: self.editor_font_family.clone(),
            present_colors: self.present_colors.clone(),
            present_font_family: None,
            present_header_font: self.present_header_font.clone(),
            present_body_font: self.present_body_font.clone(),
            present_aspect: self.present_aspect,
            tombstones: self.tombstones.clone(),
            sheet_order,
            selection_id,
            selected_sheet_id,
            selected_sheets_ids,
            icloud_dir: anchor,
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
        };
        let local_bytes = match serde_json::to_vec_pretty(&local_saved) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.note_save_failure(format!("Could not encode the library: {e}"));
                return;
            }
        };
        if Self::atomic_write(&local_path, &local_bytes) {
            self.sync_hashes
                .insert("local".to_string(), Self::hash_bytes(&local_bytes));
            self.note_save_success();
        } else {
            self.note_save_failure(format!(
                "Could not write {} (disk full, read-only, or permission denied)",
                local_path.display()
            ));
            return;
        }

        // The iCloud store holds only the iCloud section (globals ride in
        // the local file). Skip creating it until there is something to
        // sync — an empty group alone doesn't summon the folder.
        if let Some(ipath) = icloud_path {
            let has_content = !icloud_sheets.is_empty() || !icloud_tombs.is_empty();
            if has_content || ipath.exists() {
                let icloud_saved = SavedLibrary {
                    groups: icloud_groups,
                    sheets: icloud_sheets,
                    tombstones: icloud_tombs,
                    sheet_order: Vec::new(),
                    selection: SidebarSelection::Filter(SmartFilter::All),
                    selected_sheet: 0,
                    selected_sheets: Vec::new(),
                    group_material: true,
                    export_css: String::new(),
                    export_css_name: "Built-in".to_string(),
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
                    grammar_enabled: true,
                    spell_dialect: crate::SpellDialect::American,
                    proof_language: "en".to_string(),
                    typewriter: false,
                    focus_mode: false,
                    focus_scope: FocusScope::default(),
                    style_visible: false,
                    created_dates: self.created_dates.clone(),
                    group_styles: self.group_styles.clone(),
                    keyword_styles: self.keyword_styles.clone(),
                    dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
                    dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
                    dirty: false,
                    version: 1,
                };
                if let Ok(text) = serde_json::to_string_pretty(&icloud_saved) {
                    if Self::atomic_write(&ipath, text.as_bytes()) {
                        self.sync_hashes
                            .insert("icloud".to_string(), Self::hash_bytes(text.as_bytes()));
                    } else {
                        // The local file already holds everything, so this is
                        // a sync warning rather than a "not saved" state.
                        self.status = format!(
                            "Saved locally; could not write the iCloud copy at {}",
                            ipath.display()
                        );
                    }
                }
                // Mirror the synced section as folders + Markdown, plus the
                // attachments those sheets reference.
                if let Some(store_dir) = ipath.parent() {
                    self.sync_section_mirror(store_dir, Section::ICloud);
                }
            }
        }
        // Google Drive uploads go out after a quiet period (the worker owns
        // the network); mark here so no save path has to think about it.
        self.gdrive_mark_dirty();
    }

    /// Re-read a store file; if its bytes differ from our last write, merge
    /// it into memory first so saves never clobber another device's edits.
    /// Unparseable files are skipped (transient iCloud partial, retried next
    /// save). Returns true when the merge changed memory.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn merge_store_file(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
        dict_adds: &mut std::collections::BTreeSet<String>,
        dict_removes: &mut std::collections::BTreeSet<String>,
        created_dates: &mut std::collections::HashMap<String, SystemTime>,
        group_styles: &mut std::collections::HashMap<String, GroupStyle>,
        keyword_styles: &mut std::collections::HashMap<String, KeywordStyle>,
        daily_words: &mut std::collections::HashMap<String, u64>,
        path: &std::path::Path,
        sync_hashes: &mut std::collections::HashMap<String, u64>,
        key: &str,
    ) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        Self::merge_store_bytes(
            groups,
            sheets,
            tombs,
            dict_adds,
            dict_removes,
            created_dates,
            group_styles,
            keyword_styles,
            daily_words,
            &bytes,
            sync_hashes,
            key,
        )
    }

    /// Merge downloaded store bytes (file or Drive payload) into memory.
    /// Hash-gated on `key` so unchanged bytes are a no-op. Returns true when
    /// the merge changed memory.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn merge_store_bytes(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
        dict_adds: &mut std::collections::BTreeSet<String>,
        dict_removes: &mut std::collections::BTreeSet<String>,
        created_dates: &mut std::collections::HashMap<String, SystemTime>,
        group_styles: &mut std::collections::HashMap<String, GroupStyle>,
        keyword_styles: &mut std::collections::HashMap<String, KeywordStyle>,
        daily_words: &mut std::collections::HashMap<String, u64>,
        bytes: &[u8],
        sync_hashes: &mut std::collections::HashMap<String, u64>,
        key: &str,
    ) -> bool {
        let hash = Self::hash_bytes(bytes);
        if sync_hashes.get(key) == Some(&hash) {
            return false;
        }
        let before = (groups.len(), sheets.len(), tombs.len());
        let Ok(store) = serde_json::from_slice::<SavedLibrary>(bytes) else {
            return false;
        };
        if store.version != 1 {
            return false;
        }
        // Baseline what we saw: identical bytes skip the merge next time
        // without needing a save to record the hash first.
        sync_hashes.insert(key.to_string(), hash);
        // Custom dictionary words union across stores, same as tombstones.
        grammar::merge_word_sets(
            dict_adds,
            dict_removes,
            &store.dictionary_adds,
            &store.dictionary_removes,
        );
        // Presentation and metric side maps union by UUID/text key, like
        // the custom dictionary. Local values win on a conflict.
        for (k, v) in &store.created_dates {
            created_dates.entry(k.clone()).or_insert(*v);
        }
        // Presentation maps carry a timestamp now: newest wins, so icon,
        // colour, sort and keyword edits converge across devices.
        for (k, v) in &store.group_styles {
            match group_styles.get(k) {
                Some(local) if local.modified >= v.modified => {}
                _ => {
                    group_styles.insert(k.clone(), v.clone());
                }
            }
        }
        for (k, v) in &store.keyword_styles {
            match keyword_styles.get(k) {
                Some(local) if local.modified >= v.modified => {}
                _ => {
                    keyword_styles.insert(k.clone(), v.clone());
                }
            }
        }
        for (k, v) in &store.daily_words {
            let entry = daily_words.entry(k.clone()).or_insert(0);
            *entry = (*entry).max(*v);
        }
        // Files are section-pure by construction; the merge itself is
        // UUID-based and needs no section filtering.
        let pseudo = SavedLibrary {
            version: 1,
            groups: store.groups,
            sheets: store.sheets,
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
            tombstones: store.tombstones,
            sheet_order: Vec::new(),
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: true,
            spell_dialect: crate::SpellDialect::American,
            proof_language: "en".to_string(),
            typewriter: false,
            focus_mode: false,
            focus_scope: store.focus_scope,
            style_visible: false,
            created_dates: store.created_dates,
            group_styles: store.group_styles,
            keyword_styles: store.keyword_styles,
            dictionary_adds: store.dictionary_adds,
            dictionary_removes: store.dictionary_removes,
            dirty: false,
        };
        let rep = Self::merge_store_content(groups, sheets, tombs, &pseudo);

        rep.changed()
            || groups.len() != before.0
            || sheets.len() != before.1
            || tombs.len() != before.2
    }

    /// Stable global order: sheets listed in `order` keep that sequence;
    /// unknown UUIDs (new remote sheets) keep file order at the end.
    pub(crate) fn sort_sheets_by_uuid(sheets: &mut Vec<Sheet>, order: &[String]) {
        if order.is_empty() {
            return;
        }
        let pos: std::collections::HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let mut idx: Vec<usize> = (0..sheets.len()).collect();
        // Stable: unknowns (usize::MAX) keep their relative file order.
        idx.sort_by_key(|&i| {
            pos.get(sheets[i].id.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        let mut owned: Vec<Option<Sheet>> = std::mem::take(sheets).into_iter().map(Some).collect();
        sheets.extend(
            idx.into_iter()
                .map(|i| owned[i].take().expect("slot filled once")),
        );
    }

    /// Remap index-based selection to merged positions via stable UUIDs.
    /// Falls back to the stored indices when UUIDs are absent (old saves).
    pub(crate) fn remap_selection_by_uuid(saved: &mut SavedLibrary) {
        let find_group = |id: &str| saved.groups.iter().position(|g| g.id == id);
        let find_sheet = |id: &str| saved.sheets.iter().position(|s| s.id == id);
        if let Some(ref gid) = saved.selection_id.clone() {
            match saved.selection {
                SidebarSelection::Group(_) => {
                    if let Some(i) = find_group(gid) {
                        saved.selection = SidebarSelection::Group(i);
                    }
                }
                SidebarSelection::Sheet(_) => {
                    if let Some(i) = find_sheet(gid) {
                        saved.selection = SidebarSelection::Sheet(i);
                    }
                }
                SidebarSelection::Filter(_) => {}
            }
        }
        if let Some(ref sid) = saved.selected_sheet_id.clone() {
            if let Some(i) = find_sheet(sid) {
                saved.selected_sheet = i;
            }
        }
        if !saved.selected_sheets_ids.is_empty() {
            let remapped: Vec<usize> = saved
                .selected_sheets_ids
                .iter()
                .filter_map(|id| find_sheet(id))
                .collect();
            if !remapped.is_empty() {
                saved.selected_sheets = remapped;
            }
        }
    }

    /// Rebuild from the iCloud store alone when the local file is missing
    /// or unreadable. Returns `None` (caller falls back to samples) when the
    /// store holds nothing either. Marked dirty so the next save converges
    /// both stores without minting sample duplicates.
    /// Browser build: load the library from its `localStorage` slot.
    /// Missing, corrupt, or version-skewed saves fall back to samples,
    /// exactly like a missing or corrupt native file.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn load_library_web() -> Option<SavedLibrary> {
        let text = crate::web::load_text(crate::web::LIBRARY_KEY)?;
        if text.is_empty() {
            return None;
        }
        // A corrupt slot must never be silently replaced by samples: the
        // first-run save would overwrite the only copy. Keep the raw text
        // under a recovery key so the user can still download it.
        let parsed: Option<SavedLibrary> = match serde_json::from_str(&text) {
            Ok(saved) => Some(saved),
            Err(_) => {
                crate::web::store_text(crate::web::LIBRARY_BACKUP_KEY, &text);
                None
            }
        };
        let saved = parsed?;
        if saved.version != 1 {
            crate::web::store_text(crate::web::LIBRARY_BACKUP_KEY, &text);
            return None;
        }
        if saved.groups.is_empty() && saved.sheets.is_empty() {
            return None;
        }
        Some(saved)
    }

    pub(crate) fn load_icloud_fallback() -> Option<SavedLibrary> {
        // Browser build: no synced stores exist on web.
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let ipath = Self::icloud_library_path(None)?;
        let ibytes = std::fs::read(&ipath).ok()?;
        if ibytes.is_empty() {
            return None;
        }
        let istore: SavedLibrary = serde_json::from_slice(&ibytes).ok()?;
        if istore.version != 1 {
            return None;
        }
        if istore.groups.is_empty() && istore.sheets.is_empty() {
            return None;
        }
        let mut groups = istore.groups.clone();
        let mut sheets = istore.sheets.clone();
        let mut tombs = istore.tombstones.clone();
        if Self::dedupe_duplicate_groups(&mut groups, &mut sheets, &mut tombs) {
            // repaired; saved below via dirty
        }
        let sheet_order: Vec<String> = sheets.iter().map(|s| s.id.clone()).collect();
        Some(SavedLibrary {
            version: 1,
            groups,
            sheets,
            selection: SidebarSelection::Filter(SmartFilter::All),
            selected_sheet: 0,
            selected_sheets: Vec::new(),
            group_material: true,
            export_css: String::new(),
            export_css_name: "Built-in".to_string(),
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
            tombstones: tombs,
            sheet_order,
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: true,
            spell_dialect: crate::SpellDialect::American,
            proof_language: "en".to_string(),
            typewriter: false,
            focus_mode: false,
            focus_scope: istore.focus_scope,
            style_visible: false,
            created_dates: istore.created_dates.clone(),
            group_styles: istore.group_styles.clone(),
            keyword_styles: istore.keyword_styles.clone(),
            dictionary_adds: istore.dictionary_adds.clone(),
            dictionary_removes: istore.dictionary_removes.clone(),
            dirty: true,
        })
    }

    /// Load a previously saved library, or `None` to fall back to samples.
    ///
    /// The local file holds the whole library (all sections). The iCloud
    /// store file holds the iCloud section as sync transport; it and any
    /// iCloud conflict siblings are union-merged here (with per-sheet
    /// conflict copies on real divergence). Selection is remapped by stable
    /// UUID and the global sheet order restored.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn load_library() -> Option<SavedLibrary> {
        // Browser build: single localStorage slot, no store split or merge.
        #[cfg(target_arch = "wasm32")]
        {
            return Self::load_library_web();
        }
        Self::migrate_legacy_library();
        let path = Self::library_path()?;
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(_) => return Self::load_icloud_fallback(),
        };
        let mut saved: SavedLibrary =
            match serde_json::from_str(std::str::from_utf8(&bytes).unwrap_or("")) {
                Ok(s) => s,
                Err(_) => {
                    // Never strand the user on a corrupt file: quarantine it
                    // for inspection, then rebuild from the iCloud store when
                    // it holds data instead of falling back to blank samples.
                    // Samples mint fresh random UUIDs (including a new "Inbox"),
                    // which would union-merge with the surviving store copies
                    // as permanent duplicates.
                    if !bytes.is_empty() {
                        let backup = path.with_extension(format!(
                            "corrupt-{}",
                            SystemTime::now()
                                .duration_since(SystemTime::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0)
                        ));
                        let _ = std::fs::rename(&path, backup);
                    }
                    return Self::load_icloud_fallback();
                }
            };
        if saved.version != 1 {
            return Self::load_icloud_fallback().or(None);
        }

        // Union the iCloud store file, if any. Files written by older builds
        // never had per-store splits; their ICloud content simply merges in.
        let anchor = saved.icloud_dir.clone();
        if let Some(ipath) = Self::icloud_library_path(anchor.as_deref()) {
            if let Ok(ibytes) = std::fs::read(&ipath) {
                if let Ok(istore) = serde_json::from_slice::<SavedLibrary>(&ibytes) {
                    if istore.version == 1 {
                        let mut groups = std::mem::take(&mut saved.groups);
                        let mut sheets = std::mem::take(&mut saved.sheets);
                        let mut tombs = std::mem::take(&mut saved.tombstones);
                        let rep = Self::merge_store_content(
                            &mut groups,
                            &mut sheets,
                            &mut tombs,
                            &istore,
                        );
                        if rep.changed() {
                            saved.dirty = true;
                        }
                        saved.groups = groups;
                        saved.sheets = sheets;
                        saved.tombstones = tombs;
                        // Creation dates and group presentation ride along
                        // by UUID (the merge only covers structure).
                        for (k, v) in &istore.created_dates {
                            saved.created_dates.entry(k.clone()).or_insert(*v);
                        }
                        for (k, v) in &istore.group_styles {
                            match saved.group_styles.get(k) {
                                Some(local) if local.modified >= v.modified => {}
                                _ => {
                                    saved.group_styles.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        for (k, v) in &istore.keyword_styles {
                            match saved.keyword_styles.get(k) {
                                Some(local) if local.modified >= v.modified => {}
                                _ => {
                                    saved.keyword_styles.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        for (k, v) in &istore.daily_words {
                            let entry = saved.daily_words.entry(k.clone()).or_insert(0);
                            *entry = (*entry).max(*v);
                        }
                        // Custom dictionary words union across stores.
                        let mut adds: std::collections::BTreeSet<String> =
                            saved.dictionary_adds.iter().cloned().collect();
                        let mut removes: std::collections::BTreeSet<String> =
                            saved.dictionary_removes.iter().cloned().collect();
                        grammar::merge_word_sets(
                            &mut adds,
                            &mut removes,
                            &istore.dictionary_adds,
                            &istore.dictionary_removes,
                        );
                        saved.dictionary_adds = adds.into_iter().collect();
                        saved.dictionary_removes = removes.into_iter().collect();
                    }
                }
            }
            // Absorb iCloud conflict siblings (whole-file copies iCloud
            // created on simultaneous edits), then archive them so each is
            // processed exactly once. Nothing is deleted.
            for sibling in Self::icloud_conflict_siblings(&ipath) {
                if let Ok(cbytes) = std::fs::read(&sibling) {
                    if let Ok(cstore) = serde_json::from_slice::<SavedLibrary>(&cbytes) {
                        if cstore.version == 1 {
                            let mut groups = std::mem::take(&mut saved.groups);
                            let mut sheets = std::mem::take(&mut saved.sheets);
                            let mut tombs = std::mem::take(&mut saved.tombstones);
                            let rep = Self::merge_store_content(
                                &mut groups,
                                &mut sheets,
                                &mut tombs,
                                &cstore,
                            );
                            if rep.changed() {
                                saved.dirty = true;
                            }
                            saved.groups = groups;
                            saved.sheets = sheets;
                            saved.tombstones = tombs;
                            for (k, v) in &cstore.created_dates {
                                saved.created_dates.entry(k.clone()).or_insert(*v);
                            }
                            for (k, v) in &cstore.group_styles {
                                match saved.group_styles.get(k) {
                                    Some(local) if local.modified >= v.modified => {}
                                    _ => {
                                        saved.group_styles.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                            for (k, v) in &cstore.keyword_styles {
                                match saved.keyword_styles.get(k) {
                                    Some(local) if local.modified >= v.modified => {}
                                    _ => {
                                        saved.keyword_styles.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                            for (k, v) in &cstore.daily_words {
                                let entry = saved.daily_words.entry(k.clone()).or_insert(0);
                                *entry = (*entry).max(*v);
                            }
                            let mut adds: std::collections::BTreeSet<String> =
                                saved.dictionary_adds.iter().cloned().collect();
                            let mut removes: std::collections::BTreeSet<String> =
                                saved.dictionary_removes.iter().cloned().collect();
                            grammar::merge_word_sets(
                                &mut adds,
                                &mut removes,
                                &cstore.dictionary_adds,
                                &cstore.dictionary_removes,
                            );
                            saved.dictionary_adds = adds.into_iter().collect();
                            saved.dictionary_removes = removes.into_iter().collect();
                        }
                    }
                }
                if let Some(parent) =
                    Self::library_path().and_then(|p| p.parent().map(|p| p.to_path_buf()))
                {
                    let archive = parent.join("conflict-archive");
                    let _ = std::fs::create_dir_all(&archive);
                    if let Some(name) = sibling.file_name() {
                        let _ = std::fs::rename(
                            &sibling,
                            archive.join(format!(
                                "{}-{}",
                                SystemTime::now()
                                    .duration_since(SystemTime::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0),
                                name.to_string_lossy()
                            )),
                        );
                    }
                }
            }
        }

        // Collapse value-identical folders minted with distinct UUIDs by
        // legacy imports or corrupt fallbacks; tombstones the losers so the
        // next save converges every store.
        if Self::dedupe_duplicate_groups(
            &mut saved.groups,
            &mut saved.sheets,
            &mut saved.tombstones,
        ) {
            saved.dirty = true;
        }
        // Repair section drift (old saves predate per-sheet sections), then
        // restore the global order with unknown sheets appended in file order.
        for sheet in saved.sheets.iter_mut() {
            if let Some(g) = sheet.group {
                if let Some(gr) = saved.groups.get(g) {
                    sheet.section = gr.section;
                }
            }
        }
        // An empty merged library means samples, same as before.
        if saved.groups.is_empty() && saved.sheets.is_empty() {
            return None;
        }
        Self::sort_sheets_by_uuid(&mut saved.sheets, &saved.sheet_order);
        Self::remap_selection_by_uuid(&mut saved);
        Some(saved)
    }
}
