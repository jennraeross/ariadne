//! The export window and its actions: preview window, share/open-with-app,
//! and writing the finished bytes to disk.

use std::path::PathBuf;

use egui::{RichText, ScrollArea, Vec2};

use crate::{ExportFormat, WritingApp};

impl WritingApp {
    /// Build the selected export and stash it for the preview dialog.
    /// Closes the export popover; the preview dialog offers Save and Open.
    pub(crate) fn open_preview_window(&mut self, fmt: ExportFormat) {
        if self.export_targets().is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        self.export_format = fmt;
        self.preview_window_open = true;
        self.show_export_popover = false;
    }

    /// Viewport id of the live export preview window.
    pub(crate) fn preview_viewport_id() -> egui::ViewportId {
        egui::ViewportId::from_hash_of("ariadne-export-preview")
    }

    /// Live export preview in a separate OS window, refreshed every frame
    /// from the current sheets and stylesheet. Save / Open / Copy act on
    /// the live content; closing happens via the window chrome or Close.
    pub(crate) fn show_preview_window(&mut self, ctx: &egui::Context) {
        // Browser build: eframe serves a single canvas, so second OS windows
        // don't exist. Host the same preview contents in a modal main-window
        // panel instead.
        if cfg!(target_arch = "wasm32") {
            if !self.preview_window_open {
                return;
            }
            let mut open = true;
            egui::Window::new("Export preview")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_size(Vec2::new(640.0, 560.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_width(560.0);
                    self.render_preview_viewport(ctx, ui);
                });
            if !open {
                self.preview_window_open = false;
                self.preview_window_placed = false;
            }
            return;
        }
        if !self.preview_window_open {
            return;
        }
        // Respect the OS close button: a closed window must not reopen.
        let closed = ctx.input(|i| {
            i.raw
                .viewports
                .get(&Self::preview_viewport_id())
                .map(|v| v.close_requested())
                .unwrap_or(false)
        });
        if closed {
            self.preview_window_open = false;
            self.preview_window_placed = false;
            return;
        }
        let fmt = self.export_format;
        let targets = self.export_targets();
        let title = if targets.is_empty() {
            "Preview".to_string()
        } else {
            format!(
                "Preview — {}.{}",
                Self::export_stem(&self.sheets, &targets),
                fmt.extension()
            )
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([660.0, 560.0])
            .with_min_inner_size([380.0, 300.0]);
        if !self.preview_window_placed {
            // Open beside the main window so the two snap side by side.
            if let Some(outer) = ctx.input(|i| i.raw.viewport().outer_rect) {
                builder = builder.with_position([outer.right() + 24.0, outer.top().max(0.0)]);
            }
            self.preview_window_placed = true;
        }
        ctx.show_viewport_immediate(Self::preview_viewport_id(), builder, |ui, _| {
            // 0.37 hands the viewport's Ui to the callback; panels hang off it.
            let vctx = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                self.render_preview_viewport(&vctx, ui);
            });
        });
    }

    /// Live export preview window contents: format/style header, actions,
    /// and the current export rendered from today's sheets and stylesheet.
    /// Everything rebuilds when the inputs change, so edits, style tweaks,
    /// and format switches show up immediately.
    pub(crate) fn render_preview_viewport(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let fmt = self.export_format;
        let targets = self.export_targets();
        if targets.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label("Nothing selected to export.");
            });
            return;
        }
        let docs = self.live_preview_docs(&targets);
        let css = self.export_css.clone();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} · Style: {} · {} {}",
                    fmt.label(),
                    self.export_css_name,
                    targets.len(),
                    if targets.len() == 1 {
                        "sheet"
                    } else {
                        "sheets"
                    },
                ))
                .small()
                .color(self.theme.text_dim()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    self.preview_window_open = false;
                    self.preview_window_placed = false;
                }
            });
        });
        let rendered = matches!(
            fmt,
            ExportFormat::Html | ExportFormat::Pdf | ExportFormat::Docx
        );
        if rendered && fmt != ExportFormat::Html {
            ui.label(
                RichText::new("Page breaks are estimates — check the actual export.")
                    .small()
                    .color(self.theme.text_dim()),
            );
        }
        ui.separator();
        if rendered {
            ScrollArea::vertical().show(ui, |ui| {
                self.show_rendered_preview(ctx, ui, fmt, &docs, &css);
            });
        } else if matches!(
            fmt,
            ExportFormat::Md | ExportFormat::Rtf | ExportFormat::Latex
        ) {
            // Plain text is cheap to rebuild; refresh it on content change.
            let tkey = Self::preview_cache_key(fmt, &css, &docs, 0.0);
            if self.preview_cache.text_key != Some(tkey) {
                let text = match fmt {
                    ExportFormat::Md => self.export_markdown(&targets),
                    ExportFormat::Latex => self.export_latex(&targets),
                    _ => self.export_rtf(&targets),
                };
                self.preview_cache.text = Some(text);
                self.preview_cache.text_key = Some(tkey);
            }
            let mut text = self.preview_cache.text.clone().unwrap_or_default();
            ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .interactive(false)
                        .desired_rows(20)
                        .desired_width(f32::INFINITY),
                );
            });
        } else {
            // ePub: rebuilding the whole book every frame is wasteful, so
            // only the one-line summary refreshes with the content.
            let tkey = Self::preview_cache_key(fmt, &css, &docs, 0.0);
            if self.preview_cache.text_key != Some(tkey) {
                let bytes = match fmt {
                    ExportFormat::Epub => self.export_epub_bytes(&targets),
                    _ => self.export_bytes_for(fmt, &targets).0,
                };
                self.preview_cache.summary = Some(Self::export_summary(fmt, &bytes));
                self.preview_cache.text_key = Some(tkey);
            }
            ui.label(self.preview_cache.summary.clone().unwrap_or_default());
            ui.label(
                RichText::new("Binary output cannot be shown as text.")
                    .small()
                    .color(self.theme.text_dim()),
            );
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Save…").clicked() {
                self.do_export(fmt);
            }
            if ui.button("Open").clicked() {
                self.open_export_with_default_app(fmt);
            }
            if matches!(
                fmt,
                ExportFormat::Md | ExportFormat::Html | ExportFormat::Rtf | ExportFormat::Latex
            ) && ui.button("Copy").clicked()
            {
                let targets = self.export_targets();
                if targets.is_empty() {
                    self.status = "Nothing to export".to_string();
                } else {
                    let (bytes, _) = self.export_bytes_for(fmt, &targets);
                    ctx.copy_text(String::from_utf8_lossy(&bytes).into_owned());
                    self.status = "Preview copied to the clipboard".to_string();
                }
            }
        });
    }

    /// Write the current export to a temp file and open it with the
    /// operating system's default application. Browser build: no OS handoff
    /// exists, so the export opens in a new browser tab instead.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn open_export_with_default_app(&mut self, fmt: ExportFormat) {
        let targets = self.export_targets();
        if targets.is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        let stem = Self::export_stem(&self.sheets, &targets);
        let filename = format!("{stem}.{}", fmt.extension());
        let (bytes, warnings) = self.export_bytes_for(fmt, &targets);
        #[cfg(target_arch = "wasm32")]
        {
            if crate::web::open_blob_new_tab(
                &filename,
                &bytes,
                crate::web::mime_for_ext(&fmt.extension()),
            ) {
                self.status = format!("Opened {filename}");
                Self::append_warnings(&mut self.status, &warnings);
            } else {
                self.status = "Could not open: the browser blocked the new tab".to_string();
            }
            return;
        }
        match self.write_temp_export(&bytes, &filename) {
            Some(path) => match Self::open_with_default_app(&path) {
                Ok(()) => {
                    self.status = format!("Opened {filename}");
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Could not open: {e}"),
            },
            None => self.status = "Could not prepare the preview".to_string(),
        }
    }

    /// Share the current export: build it, write it to a temp file, and hand
    /// it to the operating system to open with the default app. Browser
    /// build: no OS handoff exists, so the export downloads instead.
    pub(crate) fn share_export(&mut self, fmt: ExportFormat) {
        self.start_document_export(fmt, true);
    }

    /// Hand finished bytes to the OS (or download them in the browser).
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn finish_share_export(
        &mut self,
        bytes: &[u8],
        filename: &str,
        warnings: &[String],
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            if crate::web::download(
                filename,
                bytes,
                crate::web::mime_for_ext(
                    std::path::Path::new(filename)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or(""),
                ),
            ) {
                self.status = format!("Downloaded {filename}");
                Self::append_warnings(&mut self.status, warnings);
            } else {
                self.status = "Could not share: the browser blocked the download".to_string();
            }
            self.show_export_popover = false;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.write_temp_export(bytes, filename) {
                Some(path) => match Self::open_with_default_app(&path) {
                    Ok(()) => {
                        self.status = format!("Shared {filename}");
                        Self::append_warnings(&mut self.status, warnings);
                    }
                    Err(e) => self.status = format!("Could not share: {e}"),
                },
                None => self.status = "Could not prepare the export for sharing".to_string(),
            }
        }
        self.show_export_popover = false;
    }

    /// Write finished export bytes to a temp file (kept for the preview and
    /// share flows on native), returning its path. Browser build: no temp
    /// files exist, so sharing goes straight to a download (see below).
    pub(crate) fn write_temp_export(&self, bytes: &[u8], filename: &str) -> Option<PathBuf> {
        // Browser build: no temp files exist, so sharing goes straight to a
        // download (see below).
        if cfg!(target_arch = "wasm32") {
            let _ = (bytes, filename);
            return None;
        }
        let path = std::env::temp_dir().join(filename);
        std::fs::write(&path, bytes).ok()?;
        Some(path)
    }

    /// Open a file with the operating system's default application.
    pub(crate) fn open_with_default_app(path: &std::path::Path) -> std::io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(target_os = "linux")]
        {
            std::process::Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(target_os = "windows")]
        {
            // Explorer opens the path with its default app without going
            // through cmd.exe, so characters like `&` in a title can never
            // be parsed as another command.
            std::process::Command::new("explorer.exe")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = path;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "opening files is not supported on this platform",
            ))
        }
    }
}
