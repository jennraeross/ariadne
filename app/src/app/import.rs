//! Getting text and files into the library: dropped paths, manuscript
//! import, and the dialog answers that complete them.

use crate::{
    custom_theme, import, new_group_id, new_sheet_id, DroppedKind, Group, PendingDialog, Section,
    Sheet, SidebarSelection, SystemTime, WritingApp,
};

impl WritingApp {
    /// Pick image files and attach them, inserting `![name](attachment:id)`
    /// references at the editor cursor (or appended when it has no focus).
    /// Attach files dropped anywhere onto the window: image bytes are stored
    /// and referenced in the sheet. Native drags carry a path that is read
    /// here; browser drags carry bytes that are read asynchronously and
    /// queued, so the frame never blocks on a file read.
    pub(crate) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let mut jobs: Vec<(String, Vec<u8>)> = Vec::new();
        let mut skipped = 0usize;

        #[cfg(target_arch = "wasm32")]
        jobs.extend(crate::web_drops_drain());

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in &dropped {
            #[cfg(target_arch = "wasm32")]
            crate::web_drops_spawn(file.clone(), ctx.clone());
            #[cfg(not(target_arch = "wasm32"))]
            match file.bytes() {
                Ok(bytes) => {
                    let name = file
                        .path()
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| "image".to_string());
                    jobs.push((name, bytes));
                }
                Err(_) => skipped += 1,
            }
        }
        if jobs.is_empty() {
            return;
        }

        let mut images = 0usize;
        let mut text_sheets = 0usize;
        let mut archives = 0usize;
        let mut detailed_status: Option<String> = None;
        for (name, bytes) in &jobs {
            match self.import_dropped(ctx, name, bytes) {
                DroppedKind::Image => images += 1,
                DroppedKind::Sheet => {
                    text_sheets += 1;
                    detailed_status = Some(self.status.clone());
                }
                DroppedKind::Archive => {
                    archives += 1;
                    detailed_status = Some(self.status.clone());
                }
                DroppedKind::Skipped => skipped += 1,
            }
        }

        let mut parts: Vec<String> = Vec::new();
        if images > 0 {
            parts.push(format!(
                "attached {images} {}",
                if images == 1 { "image" } else { "images" }
            ));
        }
        if text_sheets > 0 {
            parts.push(format!(
                "imported {text_sheets} {}",
                if text_sheets == 1 { "sheet" } else { "sheets" }
            ));
        }
        if archives > 0 {
            parts.push(format!(
                "imported {archives} archive{}",
                if archives == 1 { "" } else { "s" }
            ));
        }
        if parts.is_empty() {
            if skipped > 0 {
                self.status =
                "Skipped: drop an image, a manuscript (Word, OpenDocument, RTF, HTML, EPUB, Markdown or plain text), or a project archive".to_string();
            }
            return;
        }
        if let (1, true) = (archives, images == 0 && text_sheets == 0 && skipped == 0) {
            if let Some(message) = detailed_status {
                self.status = message;
                self.save_library();
                return;
            }
        }
        // One manuscript on its own keeps the importer's detailed status
        // (which names anything left out); "imported 1 sheet" would hide it.
        if images == 0 && archives == 0 && text_sheets == 1 && skipped == 0 {
            if let Some(message) = detailed_status {
                self.status = message;
                self.save_library();
                return;
            }
        }
        self.status = format!("Dropped: {}", parts.join(", "));
        self.save_library();
    }

    /// Import one dropped file, whatever it turns out to be; the caller keeps
    /// the counts and the summary. Sets `status` to the detailed message.
    pub(crate) fn import_dropped(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        bytes: &[u8],
    ) -> DroppedKind {
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "zip" {
            return match self.import_project_archive_bytes(bytes) {
                Ok(message) => {
                    self.status = message;
                    DroppedKind::Archive
                }
                Err(e) => {
                    self.status = format!("Archive import failed: {e}");
                    DroppedKind::Skipped
                }
            };
        }
        if let Some(format) = import::sniff(name, bytes) {
            return if self.import_manuscript(name, bytes, format) {
                DroppedKind::Sheet
            } else {
                DroppedKind::Skipped
            };
        }
        // Everything else is tried as an image attachment, which needs a sheet
        // to insert the reference into.
        if self.sheets.is_empty() {
            self.status = "Add a sheet before attaching images".to_string();
            return DroppedKind::Skipped;
        }
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "image".to_string());
        if self.attach_one_image(ctx, bytes, &stem) {
            DroppedKind::Image
        } else {
            DroppedKind::Skipped
        }
    }

    /// The section an import lands in: the selected group's, else the
    /// selected sheet's, else Documents.
    pub(crate) fn import_section(&self) -> Section {
        let group = match self.selection {
            SidebarSelection::Group(g) => Some(g),
            SidebarSelection::Sheet(s) => self.sheets.get(s).and_then(|s| s.group),
            _ => None,
        }
        .filter(|g| *g < self.groups.len());
        group
            .and_then(|g| self.groups.get(g))
            .map(|g| g.section)
            .unwrap_or_else(|| {
                self.sheets
                    .get(self.selected_sheet)
                    .map(|s| s.section)
                    .unwrap_or(Section::Documents)
            })
    }

    /// Append one imported sheet and return its index. Selection is left to
    /// the caller: a single import selects the sheet, a book selects the
    /// group.
    pub(crate) fn push_imported_sheet(
        &mut self,
        section: Section,
        group: Option<usize>,
        content: String,
        now: SystemTime,
    ) -> usize {
        let id = new_sheet_id();
        self.created_dates.insert(id.clone(), now);
        self.sheets.push(Sheet {
            id,
            conflict_of: None,
            section,
            content,
            group,
            trashed: false,
            modified: now,
            material: false,
            favorite: false,
            keywords: Vec::new(),
        });
        let idx = self.sheets.len() - 1;
        if let Some(g) = group.and_then(|g| self.groups.get_mut(g)) {
            g.expanded = true;
        }
        idx
    }

    /// Turn a dropped Markdown/plain-text file into a new sheet in the
    /// current group/section, selecting it so the text is immediately visible.
    pub(crate) fn import_text_sheet(&mut self, filename: &str, text: String) {
        let stem = std::path::Path::new(filename)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Imported".to_string());
        let group = match self.selection {
            SidebarSelection::Group(g) => Some(g),
            SidebarSelection::Sheet(s) => self.sheets.get(s).and_then(|s| s.group),
            _ => None,
        }
        .filter(|g| *g < self.groups.len());
        let section = self.import_section();
        let content = if text.trim().is_empty() {
            format!("# {stem}\n\n")
        } else {
            text
        };
        let idx = self.push_imported_sheet(section, group, content, SystemTime::now());
        self.selected_sheet = idx;
        self.selected_sheets = vec![idx];
        self.selection = SidebarSelection::Sheet(idx);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.status = format!("Imported {stem}");
    }

    /// Read one dropped or picked manuscript into the library. A single
    /// document becomes one sheet in the current group; an EPUB becomes a
    /// group named after the book with one sheet per chapter. Returns false
    /// when the file could not be read, with the reason on the status line.
    /// Pictures and equations are reported as left out until the importer
    /// carries them (see `docs/craft-libs-integration.md`).
    pub(crate) fn import_manuscript(
        &mut self,
        filename: &str,
        bytes: &[u8],
        format: import::Format,
    ) -> bool {
        let imported = match import::read(format, bytes) {
            Ok(imported) => imported,
            Err(e) => {
                self.status = format!("Could not import {filename}: {e}");
                return false;
            }
        };
        let stem = std::path::Path::new(filename)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Imported".to_string());
        let mut status = {
            let mut status = format!("Imported {stem} ({})", format.label());
            if imported.pictures_dropped > 0 {
                status.push_str(&format!(
                    "; {} image{} not imported yet",
                    imported.pictures_dropped,
                    if imported.pictures_dropped == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
            status
        };
        if imported.sheets.len() > 1 {
            let chapters = imported.sheets.len();
            let section = self.import_section();
            let now = SystemTime::now();
            self.groups.push(Group {
                id: new_group_id(),
                modified: now,
                name: stem.clone(),
                section,
                expanded: true,
                parent: None,
            });
            let group = self.groups.len() - 1;
            let first = self.sheets.len();
            for sheet in imported.sheets {
                self.push_imported_sheet(section, Some(group), sheet.markdown, now);
            }
            self.selection = SidebarSelection::Group(group);
            self.selected_sheet = first;
            self.selected_sheets = vec![first];
            self.ensure_visible_selection();
            self.reset_word_baseline();
            status = format!("Imported {chapters} chapters from {stem}");
            if imported.pictures_dropped > 0 {
                status.push_str(&format!(
                    "; {} image{} not imported yet",
                    imported.pictures_dropped,
                    if imported.pictures_dropped == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
        } else {
            let markdown = imported
                .sheets
                .into_iter()
                .next()
                .map(|sheet| sheet.markdown)
                .unwrap_or_default();
            self.import_text_sheet(filename, markdown);
        }
        self.status = status;
        true
    }

    /// Remove the hard-break markers an earlier manuscript import wrote (a
    /// trailing `\`, or a line that is only the marker) from the sheets in
    /// view: the selected sheets, or every sheet of the selected group.
    /// The line breaks stay; only the markers go.
    pub(crate) fn strip_hard_breaks_from_selection(&mut self) {
        let targets: Vec<usize> = match self.selection {
            SidebarSelection::Group(group) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, sheet)| sheet.group == Some(group) && !sheet.trashed)
                .map(|(idx, _)| idx)
                .collect(),
            _ => self.editor_targets(),
        };
        let now = SystemTime::now();
        let mut markers = 0usize;
        let mut changed = 0usize;
        for idx in targets {
            let Some(sheet) = self.sheets.get_mut(idx) else {
                continue;
            };
            let found = sheet
                .content
                .lines()
                .filter(|line| line.trim_end().ends_with('\\'))
                .count();
            if found == 0 {
                continue;
            }
            sheet.content = import::strip_hard_break_markers(&sheet.content);
            sheet.modified = now;
            markers += found;
            changed += 1;
        }
        if changed == 0 {
            self.status = "No hard-break markers in the sheets in view".to_string();
            return;
        }
        self.status = format!(
            "Removed {markers} line-break marker{} from {changed} sheet{}",
            if markers == 1 { "" } else { "s" },
            if changed == 1 { "" } else { "s" },
        );
        self.save_library();
    }

    /// Answers from the native pickers, applied on the frame they arrive.
    #[cfg(feature = "dialogs")]
    pub(crate) fn pump_dialogs(&mut self) {
        for (then, answer) in self.dialogs.take_answers() {
            match answer {
                craft_dialogs::Answer::Paths(paths) => {
                    if let Some(path) = paths.into_iter().next() {
                        self.finish_dialog(then, path);
                    }
                }
                craft_dialogs::Answer::Saved { path, .. } => self.finish_dialog(then, path),
                craft_dialogs::Answer::Cancelled => self.status = "Cancelled".to_string(),
                craft_dialogs::Answer::Unavailable(why) => {
                    self.status = format!("Could not show the file picker: {why}");
                }
                _ => {}
            }
        }
    }

    /// The work a picker's answer starts, on the frame it arrives.
    #[cfg(feature = "dialogs")]
    pub(crate) fn finish_dialog(&mut self, then: PendingDialog, path: std::path::PathBuf) {
        match then {
            PendingDialog::ImportManuscript => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported".to_string());
                match std::fs::read(&path) {
                    Ok(bytes) => match import::sniff(&name, &bytes) {
                        Some(format) => {
                            self.import_manuscript(&name, &bytes, format);
                        }
                        None => self.status = format!("Unsupported file: {name}"),
                    },
                    Err(e) => self.status = format!("Could not read {}: {e}", path.display()),
                }
            }
            PendingDialog::AttachFont => {
                let location = path.to_string_lossy().to_string();
                match Self::probe_font_file(&location) {
                    Some((family, _)) => {
                        if !self.attached_fonts.contains(&location) {
                            self.attached_fonts.push(location);
                        }
                        self.status = format!("Attached font {family}");
                        self.save_library();
                    }
                    None => {
                        self.status = format!(
                            "Could not read a font from {}",
                            path.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| location.clone())
                        )
                    }
                }
            }
            PendingDialog::ImportArchive => match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Err(e) = self.import_project_archive_bytes(&bytes) {
                        self.status = format!("Archive import failed: {e}");
                    }
                }
                Err(e) => self.status = format!("Could not read the archive: {e}"),
            },
            PendingDialog::ImportTheme => match std::fs::read_to_string(&path) {
                Err(e) => self.status = format!("Could not read the theme file ({e})"),
                Ok(text) => match custom_theme::import_json(&text) {
                    Err(msg) => self.status = format!("Could not import the theme: {msg}"),
                    Ok(mut t) => {
                        t.name = self.unused_custom_name(&t.name, None);
                        let name = t.name.clone();
                        let id = t.id.clone();
                        self.custom_themes.push(t);
                        self.active_custom = Some(id);
                        let saved = self.save_custom_themes();
                        self.status = if saved {
                            format!("Imported {name}")
                        } else {
                            format!(
                                "Imported {name} for this session only: could not write themes.json"
                            )
                        };
                    }
                },
            },
            PendingDialog::ImportStyle => self.import_style_file(&path),
            PendingDialog::SavePresentation {
                bytes,
                label,
                warnings,
            } => match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    self.status = format!("Exported presentation ({label}) to {}", path.display());
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Export failed: {e}"),
            },
            PendingDialog::SaveArchive { bytes } => match std::fs::write(&path, &bytes) {
                Ok(()) => self.status = format!("Shared project archive to {}", path.display()),
                Err(e) => self.status = format!("Archive failed: {e}"),
            },
            PendingDialog::SaveExport {
                bytes,
                count,
                noun,
                warnings,
                ..
            } => match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    self.status = format!("Exported {count} {noun} to {}", path.display());
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Export failed: {e}"),
            },
            PendingDialog::SaveTheme { json, name } => match std::fs::write(&path, json) {
                Ok(()) => self.status = format!("Exported {name}"),
                Err(e) => self.status = format!("Could not write the theme file ({e})"),
            },
        }
    }

    /// Pick a manuscript file and import it as a sheet. The browser build
    /// has no native dialog: dropping the file on the window does the same.
    pub(crate) fn import_manuscript_dialog(&mut self) {
        #[cfg(feature = "dialogs")]
        {
            let all: Vec<&str> = [
                import::Format::Docx,
                import::Format::Doc,
                import::Format::Odt,
                import::Format::Rtf,
                import::Format::Html,
                import::Format::Epub,
                import::Format::Markdown,
                import::Format::Text,
            ]
            .into_iter()
            .flat_map(|format| format.extensions().iter().copied())
            .collect();
            self.dialogs.ask(
                craft_dialogs::FileDialog::open()
                    .title("Import manuscript")
                    .filter("Manuscripts", all.as_slice()),
                PendingDialog::ImportManuscript,
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            self.status = "Manuscript import isn't available in the browser build yet".to_string();
        }
    }
}
