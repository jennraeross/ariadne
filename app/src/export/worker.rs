//! Export workers: the headless app a background export runs in, the
//! presentation export job, and writing the bytes to the user's chosen file.

use egui::{Color32, Vec2};

use crate::{
    default_scroll_speed, AppTheme, AttachedImage, ExportFormat, FocusScope, GdriveSync,
    GrammarState, PaneFocus, PendingDialog, PresentAspect, PresentTab, PreviewCache, ResolvedTheme,
    Section, SettingsTab, Sheet, SidebarSelection, Slide, SmartFilter, SystemTime, UpdateState,
    WritingApp,
};

impl WritingApp {
    /// Slide title for the PPTX core-properties title: the presented sheet's
    /// inferred title, without needing the sheet itself.
    pub(crate) fn inferred_title_from_slide(slide: &Slide) -> String {
        if slide.title.is_empty() {
            "Ariadne presentation".to_string()
        } else {
            slide.title.clone()
        }
    }

    /// Save the presented deck from the Style tab: aspect-sized PDF
    /// (slides only) or editable PPTX (with real notes slides), styled like
    /// the audience window.
    /// Minimal app for the export worker thread: only the fields the
    /// presenter renderers read are populated; everything else is empty.
    /// Bytes are byte-identical to the in-app renderers because they call
    /// the same methods.
    /// Minimal app for worker threads that only need export/present data.
    /// Every UI/session field is empty or at its default; callers fill in
    /// the sheets/assets they need.
    pub(crate) fn worker_app_base() -> WritingApp {
        WritingApp {
            groups: Vec::new(),
            sheets: Vec::new(),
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
            style_guide_added: false,
            present_demo_added: false,
            style_guide_version: 0,
            attached_fonts: Vec::new(),
            attached_images: Vec::new(),
            font_db: None,
            image_textures: std::collections::HashMap::new(),
            style_editor: None,
            export_format: ExportFormat::default(),
            editor_font_size: 17.0,
            ui_scale: 1.0,
            applied_ui_scale: 0.0,
            scroll_speed: default_scroll_speed(),
            last_viewport_size: Vec2::ZERO,
            typewriter: false,
            focus_mode: false,
            focus_scope: FocusScope::default(),
            zen_mode: false,
            library_visible: true,
            sheets_visible: true,
            word_goal: 0,
            daily_goal: 0,
            deadline: None,
            deadline_target: 0,
            daily_words: std::collections::HashMap::new(),
            goals_visible: false,
            sheets_hover: None,
            last_counted_words: None,
            last_metrics_tick: 0.0,
            last_metrics_save: 0.0,
            pane_focus: PaneFocus::default(),
            templates_open: false,
            split_open: false,
            split_side_by_side: true,
            split_sheet: None,
            table_editor: None,
            revision_mode: false,
            revision_prev: None,
            created_dates: std::collections::HashMap::new(),
            group_styles: std::collections::HashMap::new(),
            keyword_styles: std::collections::HashMap::new(),
            keywords_open: false,
            app_theme: AppTheme::default(),
            theme: ResolvedTheme::default(),
            custom_themes: Vec::new(),
            active_custom: None,
            theme_draft: None,
            theme_editor: None,
            editor_font_family: None,
            icloud_dir: None,
            loaded_editor_font: None,
            preview_fonts_queued: std::collections::HashSet::new(),
            settings_open: false,
            settings_tab: SettingsTab::default(),
            goal_draft: String::new(),
            outline_open: false,
            swipe_accum_x: 0.0,
            swipe_accum_y: 0.0,
            swipe_cooldown_until: 0.0,
            show_export_popover: false,
            search_open: false,
            search_query: String::new(),
            search_cursor: 0,
            typewriter_last: None,
            find_open: false,
            find_query: String::new(),
            find_replace: String::new(),
            find_undo: None,
            find_case: false,
            find_whole_word: false,
            find_regex: false,
            find_all_sheets: false,
            find_replace_open: false,
            find_global: Vec::new(),
            find_global_index: 0,
            find_index: 0,
            find_matches: Vec::new(),
            find_scroll: false,
            search_focus: false,
            history_open: false,
            group_rename: None,
            group_rename_draft: String::new(),
            group_rename_focus: false,
            history: std::collections::HashMap::new(),
            preview_window_open: false,
            preview_window_placed: false,
            present_window_open: false,
            present_window_placed: false,
            present_sheet: None,
            present_index: 0,
            present_notes_visible: true,
            present_started_at: None,
            present_paused: false,
            present_paused_at: None,
            present_paused_total: 0.0,
            present_black: false,
            handout_notes: false,
            present_colors: Vec::new(),
            present_font_family: None,
            present_header_font: None,
            present_body_font: None,
            present_aspect: PresentAspect::default(),
            present_tab: PresentTab::default(),
            coolors_draft: String::new(),
            preview_cache: PreviewCache::default(),
            present_slides_cache: None,
            cached_font_families: None,
            font_db_rx: None,
            present_export_rx: None,
            present_export_pending: None,
            export_rx: None,
            export_pending: None,
            image_decodes_this_frame: 0,
            present_image_tx: None,
            present_image_rx: None,
            present_image_pending: std::collections::HashSet::new(),
            present_image_failed: std::collections::HashSet::new(),
            present_open_ticks: 0,
            image_bytes_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            image_dims_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            save_error: None,
            save_pending: false,
            save_due: None,
            save_retry_at: None,
            mirror_files: std::collections::HashMap::new(),
            mirror_assets: std::collections::HashMap::new(),
            mirror_error: None,
            confirm_delete: None,
            metrics_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            card_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            lower_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            links_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            backlinks_cache: std::cell::RefCell::new(None),
            status: String::new(),
            screenshot_path: None,
            frame_count: 0,
            screenshot_requested: false,
            caret_blink_start: 0.0,
            caret_key: (usize::MAX, usize::MAX),
            group_scroll_next: None,
            sheet_scroll_next: None,
            #[cfg(feature = "dialogs")]
            dialogs: craft_dialogs::Dialogs::new(craft_dialogs::Wake::none()),
            tombstones: Vec::new(),
            sync_hashes: std::collections::HashMap::new(),
            last_sync_check: 0.0,
            show_conflicts: false,
            gdrive: GdriveSync::default(),
            update_state: UpdateState::default(),
            grammar: GrammarState::default(),
            last_window_state: None,
            last_window_save: 0.0,
            window_t0: None,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
        }
    }

    /// Minimal app for the presenter export worker.
    pub(crate) fn present_export_worker_app(snap: &PresentExportSnapshot) -> WritingApp {
        let mut app = Self::worker_app_base();
        app.sheets = vec![Sheet {
            id: "export".to_string(),
            content: snap.content.clone(),
            group: None,
            section: Section::Documents,
            trashed: false,
            modified: SystemTime::now(),
            conflict_of: None,
            material: false,
            favorite: false,
            keywords: Vec::new(),
        }];
        app.selection = SidebarSelection::Sheet(0);
        app.selected_sheet = 0;
        app.selected_sheets = vec![0];
        app.attached_fonts = snap.attached_fonts.clone();
        app.attached_images = snap.attached_images.clone();
        app.icloud_dir = snap.icloud_dir.clone();
        app.present_colors = snap.present_colors.clone();
        app.present_header_font = snap.header_family.clone();
        app.present_body_font = snap.body_family.clone();
        app.present_aspect = snap.aspect;
        app.present_sheet = Some(0);
        let mut theme = ResolvedTheme::default();
        theme.palette.bg_app = snap.theme_bg;
        theme.palette.text_bright = snap.theme_bright;
        theme.palette.text_main = snap.theme_main;
        theme.palette.text_dim = snap.theme_dim;
        app.theme = theme;
        app
    }

    /// Minimal app for a document-export worker.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn export_worker_app(
        sheets: Vec<Sheet>,
        export_css: String,
        attached_fonts: Vec<String>,
        attached_images: Vec<AttachedImage>,
        export_author: String,
        export_language: String,
        export_cover: Option<String>,
        smart_quotes: bool,
    ) -> WritingApp {
        let mut app = Self::worker_app_base();
        if !sheets.is_empty() {
            app.selection = SidebarSelection::Sheet(0);
            app.selected_sheet = 0;
            app.selected_sheets = vec![0];
        }
        app.sheets = sheets;
        app.export_css = export_css;
        app.attached_fonts = attached_fonts;
        app.attached_images = attached_images;
        app.export_author = export_author;
        app.export_language = export_language;
        app.export_cover = export_cover;
        app.smart_quotes = smart_quotes;
        app
    }

    /// Snapshot the presenter inputs for the worker thread.
    pub(crate) fn present_export_snapshot(&self, idx: usize) -> Option<PresentExportSnapshot> {
        let sheet = self.sheets.get(idx)?;
        Some(PresentExportSnapshot {
            content: sheet.content.clone(),
            aspect: self.present_aspect,
            header_family: self.present_header_family(),
            body_family: self.present_body_family(),
            present_colors: self.present_colors.clone(),
            theme_bg: self.theme.bg_app(),
            theme_bright: self.theme.text_bright(),
            theme_main: self.theme.text_main(),
            theme_dim: self.theme.text_dim(),
            attached_images: self.attached_images.clone(),
            attached_fonts: self.attached_fonts.clone(),
            icloud_dir: self.icloud_dir.clone(),
        })
    }

    /// Whether a presenter export is currently rendering.
    pub(crate) fn present_export_busy(&self) -> bool {
        self.present_export_pending.is_some()
    }

    /// Poll a finished worker export (non-blocking). Shows the save dialog
    /// on the main thread once bytes are ready.
    pub(crate) fn poll_present_export(&mut self, _ctx: &egui::Context) {
        let done = match &self.present_export_rx {
            Some(rx) => match rx.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.status = "Export failed".to_string();
                    self.present_export_rx = None;
                    self.present_export_pending = None;
                    return;
                }
            },
            None => None,
        };
        if let Some(result) = done {
            self.present_export_rx = None;
            let pending = self.present_export_pending.take();
            if result.bytes.is_empty() && !result.pptx {
                self.status = "Nothing to present".to_string();
                return;
            }
            let (filename, label) = match pending {
                Some(p) => (p.filename, p.label),
                None => (
                    result.filename.clone(),
                    if result.pptx {
                        "PowerPoint".to_string()
                    } else {
                        "PDF".to_string()
                    },
                ),
            };
            self.write_present_file(&result.bytes, &filename, &label, &result.warnings);
        }
    }

    pub(crate) fn do_present_export(&mut self, pptx: bool) {
        if self.present_export_busy() {
            self.status = "Export already rendering…".to_string();
            return;
        }
        // Drop a stale finished receiver before starting.
        if let Some(rx) = &self.present_export_rx {
            if rx.try_recv().is_ok() {
                self.present_export_rx = None;
                self.present_export_pending = None;
            }
        }
        let Some(idx) = self.present_sheet else {
            self.status = "Nothing to present".to_string();
            return;
        };
        if self.sheets.get(idx).is_none() {
            self.status = "Nothing to present".to_string();
            return;
        }
        let Some(snap) = self.present_export_snapshot(idx) else {
            self.status = "Nothing to present".to_string();
            return;
        };
        let stem = Self::export_stem(&self.sheets, &[idx]);
        let aspect = self.present_aspect;
        let (filename, label) = if pptx {
            (format!("{stem}.pptx"), "PowerPoint".to_string())
        } else {
            (format!("{stem}.pdf"), "PDF".to_string())
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.present_export_rx = Some(rx);
        self.present_export_pending = Some(PresentExportPending {
            filename: filename.clone(),
            label: label.clone(),
        });
        self.status = format!("Rendering presentation ({label})…");
        // Browser build: threads don't exist on wasm, so render inline and
        // deliver through the same result channel the poller drains.
        #[cfg(target_arch = "wasm32")]
        {
            let mut worker = Self::present_export_worker_app(&snap);
            let (bytes, warnings) = if pptx {
                (worker.export_present_pptx_bytes(aspect), Vec::new())
            } else {
                worker.export_present_pdf_bytes(aspect)
            };
            let _ = tx.send(PresentExportResult {
                pptx,
                bytes,
                warnings,
                filename,
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let mut worker = Self::present_export_worker_app(&snap);
            let (bytes, warnings) = if pptx {
                (worker.export_present_pptx_bytes(aspect), Vec::new())
            } else {
                worker.export_present_pdf_bytes(aspect)
            };
            let _ = tx.send(PresentExportResult {
                pptx,
                bytes,
                warnings,
                filename,
            });
        });
    }

    /// Write finished presenter bytes via a save dialog (or Downloads without
    /// the dialogs feature), reporting into the status bar.
    pub(crate) fn write_present_file(
        &mut self,
        bytes: &[u8],
        filename: &str,
        label: &str,
        warnings: &[String],
    ) {
        #[cfg(feature = "dialogs")]
        {
            let dialog = if label == "PDF" {
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter("PDF", &["pdf"])
            } else {
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter("PowerPoint", &["pptx"])
            };
            self.dialogs.ask(
                dialog,
                PendingDialog::SavePresentation {
                    bytes: bytes.to_vec(),
                    label: label.to_string(),
                    warnings: warnings.to_vec(),
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            // Browser build: no save dialog exists, so hand the bytes to
            // the browser as a download.
            #[cfg(target_arch = "wasm32")]
            {
                let ext = filename.rsplit('.').next().unwrap_or("pdf");
                if crate::web::download(filename, bytes, crate::web::mime_for_ext(ext)) {
                    self.status = format!("Downloaded presentation ({label})");
                    Self::append_warnings(&mut self.status, warnings);
                } else {
                    self.status = "Export failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = label;
                let dir = directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(std::env::temp_dir);
                let path = dir.join(filename);
                match std::fs::write(&path, bytes) {
                    Ok(()) => {
                        self.status = format!("Exported presentation to {}", path.display());
                        Self::append_warnings(&mut self.status, warnings);
                    }
                    Err(e) => self.status = format!("Export failed: {e}"),
                }
            }
        }
    }
}

/// Owned inputs for a presenter PDF/PPTX render. Everything the worker
/// thread needs; all `Send`, no egui handles.
#[derive(Clone)]
pub(crate) struct PresentExportSnapshot {
    pub(crate) content: String,
    pub(crate) aspect: PresentAspect,
    pub(crate) header_family: Option<String>,
    pub(crate) body_family: Option<String>,
    pub(crate) present_colors: Vec<String>,
    pub(crate) theme_bg: Color32,
    pub(crate) theme_bright: Color32,
    pub(crate) theme_main: Color32,
    pub(crate) theme_dim: Color32,
    pub(crate) attached_images: Vec<AttachedImage>,
    pub(crate) attached_fonts: Vec<String>,
    pub(crate) icloud_dir: Option<String>,
}

/// Finished presenter bytes from the worker thread.
pub(crate) struct PresentExportResult {
    pub(crate) pptx: bool,
    pub(crate) bytes: Vec<u8>,
    pub(crate) warnings: Vec<String>,
    pub(crate) filename: String,
}

/// Finished document-export bytes from the worker thread.
pub(crate) struct ExportWorkerResult {
    pub(crate) bytes: Vec<u8>,
    pub(crate) warnings: Vec<String>,
}

/// What to do with a finished document export.
pub(crate) struct ExportPending {
    pub(crate) filename: String,
    pub(crate) fmt: ExportFormat,
    /// Open with the default app instead of asking where to save.
    pub(crate) open_with_app: bool,
}

/// Pending save metadata while the worker thread renders.
pub(crate) struct PresentExportPending {
    pub(crate) filename: String,
    pub(crate) label: String,
}
