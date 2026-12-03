//! Project archives: zipping the library and its attachments into one file,
//! and reading one back.

use crate::{
    format_created_date, AttachedImage, PendingDialog, SavedLibrary, SidebarSelection, Snapshot,
    SystemTime, WritingApp,
};

impl WritingApp {
    /// Build a self-contained `.zip` of the whole project: the library
    /// (groups, sheets, settings, tombstones), attachment files, per-sheet
    /// history, and a small metadata record. Natural backup/share path for
    /// a file-based library, and readable with any zip tool.
    pub(crate) fn project_archive_bytes(&self) -> Vec<u8> {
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
        let saved = SavedLibrary {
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
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        if let Ok(text) = serde_json::to_vec_pretty(&saved) {
            files.push(("library.json".to_string(), text));
        }
        // History keyed by sheet UUID: indices are session-local and would
        // point at the wrong sheets after a reorder or merge.
        let mut history: std::collections::BTreeMap<String, &Vec<Snapshot>> =
            std::collections::BTreeMap::new();
        for (idx, snaps) in self.history.iter() {
            if snaps.is_empty() {
                continue;
            }
            if let Some(sheet) = self.sheets.get(*idx) {
                history.insert(sheet.id.clone(), snaps);
            }
        }
        if let Ok(text) = serde_json::to_vec_pretty(&history) {
            files.push(("history.json".to_string(), text));
        }
        let meta = serde_json::json!({
            "format": "ariadne-project-archive",
            "format_version": 1,
            "app_version": env!("CARGO_PKG_VERSION"),
            "created": Self::now_secs(),
            "groups": self.groups.len(),
            "sheets": self.sheets.len(),
            "attachments": self.attached_images.len(),
        });
        if let Ok(text) = serde_json::to_vec_pretty(&meta) {
            files.push(("metadata.json".to_string(), text));
        }
        // Attachment bytes travel with the library so the archive can be
        // restored on another machine without dangling `attachment:` refs.
        for img in &self.attached_images {
            let src = format!("attachment:{}", img.id);
            if let Some((bytes, ext)) = self.resolve_image_bytes(&src) {
                files.push((format!("attachments/{}.{}", img.id, ext), bytes));
            }
        }
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        crate::archive::build_zip(&refs)
    }

    /// Save the project archive via the native dialog (or a browser download
    /// / Downloads folder without dialogs), reporting into the status bar.
    pub(crate) fn save_project_archive(&mut self) {
        let bytes = self.project_archive_bytes();
        let stamp = format_created_date(SystemTime::now());
        let filename = format!("Ariadne project {stamp}.zip");
        #[cfg(feature = "dialogs")]
        {
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(&filename)
                    .filter("Ariadne project archive", &["zip"]),
                PendingDialog::SaveArchive {
                    bytes: bytes.clone(),
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            #[cfg(target_arch = "wasm32")]
            {
                if crate::web::download(&filename, &bytes, crate::web::mime_for_ext("zip")) {
                    self.status = "Downloaded project archive".to_string();
                } else {
                    self.status = "Archive failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(std::env::temp_dir);
                let path = dir.join(&filename);
                match std::fs::write(&path, &bytes) {
                    Ok(()) => self.status = format!("Shared project archive to {}", path.display()),
                    Err(e) => self.status = format!("Archive failed: {e}"),
                }
            }
        }
    }

    /// Remove attachments no sheet references anymore. Manual cleanup:
    /// deleting image files automatically could lose one the user is about
    /// to re-reference.
    pub(crate) fn remove_unused_attachments(&mut self) -> usize {
        let referenced: std::collections::HashSet<String> =
            Self::referenced_attachments(&self.sheets)
                .into_iter()
                .collect();
        let unused: Vec<AttachedImage> = self
            .attached_images
            .iter()
            .filter(|a| !referenced.contains(&a.id))
            .cloned()
            .collect();
        if unused.is_empty() {
            self.status = "No unused images to remove".to_string();
            return 0;
        }
        #[cfg(target_arch = "wasm32")]
        {
            for att in &unused {
                crate::web::images_remove(&att.id);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(dir) = Self::assets_dir() {
                for att in &unused {
                    let _ = std::fs::remove_file(dir.join(format!("{}.{}", att.id, att.ext)));
                }
            }
        }
        self.attached_images.retain(|a| referenced.contains(&a.id));
        self.clear_image_caches();
        self.status = format!(
            "Removed {} unused {}",
            unused.len(),
            if unused.len() == 1 { "image" } else { "images" }
        );
        self.save_library();
        unused.len()
    }

    /// Validate an archive entry name under `attachments/` and return its
    /// attachment id + extension. Anything with a path separator, `..`, or
    /// non-image characters is ignored, so an archive can never write
    /// outside the assets folder.
    pub(crate) fn archive_attachment_name(name: &str) -> Option<(String, String)> {
        let rest = name.strip_prefix("attachments/")?;
        if rest.contains('/') || rest.contains('\\') || rest.contains("..") {
            return None;
        }
        let (id, ext) = rest.rsplit_once('.')?;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return None;
        }
        let ext = ext.to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif") {
            return None;
        }
        Some((id.to_string(), ext))
    }

    /// Store one attachment restored from a project archive. Native builds
    /// write the assets file; the browser build fills its image slot.
    pub(crate) fn store_imported_attachment(&self, id: &str, ext: &str, bytes: &[u8]) {
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::images_insert(
                id.to_string(),
                id.to_string(),
                ext.to_string(),
                bytes.to_vec(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(dir) = Self::assets_dir() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = Self::atomic_write(&dir.join(format!("{id}.{ext}")), bytes);
            }
        }
    }

    /// Merge a project archive (`.zip`) into the current library. Restores
    /// sheets, groups, settings, history and attachments. Tombstones stored
    /// in the archive are ignored so importing a backup never deletes newer
    /// work.
    pub(crate) fn import_project_archive_bytes(&mut self, bytes: &[u8]) -> Result<String, String> {
        let entries = crate::archive::read_entries(bytes)?;
        let library = entries
            .iter()
            .find(|(name, _)| name == "library.json")
            .map(|(_, data)| data.clone())
            .ok_or_else(|| "Not an Ariadne project archive: library.json is missing".to_string())?;
        // Ignore archive tombstones: they describe deletions from the
        // archive's own history, not a reason to delete current sheets.
        let mut value: serde_json::Value =
            serde_json::from_slice(&library).map_err(|e| format!("Bad archive library: {e}"))?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "tombstones".to_string(),
                serde_json::Value::Array(Vec::new()),
            );
        }
        let library =
            serde_json::to_vec(&value).map_err(|e| format!("Could not read archive: {e}"))?;

        // Register attachment metadata before sheets start resolving images.
        let mut attachment_count = 0usize;
        for (name, _) in &entries {
            if let Some((id, ext)) = Self::archive_attachment_name(name) {
                if !self.attached_images.iter().any(|a| a.id == id) {
                    self.attached_images.push(AttachedImage {
                        id: id.clone(),
                        name: id.clone(),
                        ext,
                    });
                }
                attachment_count += 1;
            }
        }

        let before = self.sheets.len();
        let changed = Self::merge_store_bytes(
            &mut self.groups,
            &mut self.sheets,
            &mut self.tombstones,
            &mut self.grammar.dict_adds,
            &mut self.grammar.dict_removes,
            &mut self.created_dates,
            &mut self.group_styles,
            &mut self.keyword_styles,
            &mut self.daily_words,
            &library,
            &mut self.sync_hashes,
            "archive-import",
        );
        // An import must be repeatable (e.g. restoring after deleting a
        // sheet), so never let the hash gate skip the next identical file.
        self.sync_hashes.remove("archive-import");

        for (name, data) in &entries {
            if let Some((id, ext)) = Self::archive_attachment_name(name) {
                self.store_imported_attachment(&id, &ext, data);
            }
        }

        // Snapshots are keyed by sheet UUID in the archive.
        if let Some(history) = entries
            .iter()
            .find(|(name, _)| name == "history.json")
            .map(|(_, data)| data)
        {
            if let Ok(map) =
                serde_json::from_slice::<std::collections::HashMap<String, Vec<Snapshot>>>(history)
            {
                let mut history_changed = false;
                for (uuid, mut snaps) in map {
                    let Some(idx) = self.sheets.iter().position(|s| s.id == uuid) else {
                        continue;
                    };
                    snaps.truncate(Self::MAX_SNAPSHOTS);
                    let list = self.history.entry(idx).or_default();
                    let before_len = list.len();
                    list.extend(snaps);
                    list.sort_by_key(|s| s.at);
                    list.dedup_by(|a, b| a.content == b.content && a.at == b.at);
                    while list.len() > Self::MAX_SNAPSHOTS {
                        list.remove(0);
                    }
                    if list.len() != before_len {
                        history_changed = true;
                    }
                }
                if history_changed {
                    self.save_history();
                }
            }
        }

        let added = self.sheets.len().saturating_sub(before);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
        let message = if changed || added > 0 {
            format!(
                "Imported project archive: {added} new {}, {attachment_count} {}",
                if added == 1 { "sheet" } else { "sheets" },
                if attachment_count == 1 {
                    "attachment"
                } else {
                    "attachments"
                }
            )
        } else {
            "Archive had no new content".to_string()
        };
        self.status = message.clone();
        Ok(message)
    }

    /// Pick a project archive and merge it into the current library.
    pub(crate) fn import_project_archive(&mut self) {
        #[cfg(feature = "dialogs")]
        {
            self.dialogs.ask(
                craft_dialogs::FileDialog::open()
                    .title("Import project archive")
                    .filter("Ariadne project archive", &["zip"]),
                PendingDialog::ImportArchive,
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            #[cfg(target_arch = "wasm32")]
            {
                self.status =
                    "Drag a project archive (.zip) into the window to import it".to_string();
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.status = "Importing an archive needs the dialogs feature".to_string();
            }
        }
    }
}
