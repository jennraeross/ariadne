//! The export window and its actions: preview window, share/open-with-app,
//! and writing the finished bytes to disk.

use std::path::PathBuf;
use std::time::Duration;

use crate::export::styles::{is_reserved_style, virtual_style_css, STYLE_TEMPLATE, VIRTUAL_STYLES};
use crate::icons as icon;
use crate::{ExportPending, ExportTheme, ExportWorkerResult, PendingDialog, Sheet, StyleEditState};

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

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

impl WritingApp {
    /// One styled row in the export style list.
    pub(crate) fn export_style_row(&self, ui: &mut egui::Ui, name: &str, selected: bool) -> bool {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
        if selected {
            ui.painter()
                .rect_filled(rect, 8.0, self.theme.accent_soft());
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, self.theme.card_hover());
        }
        let swatch = egui::Rect::from_min_size(
            rect.left_top() + Vec2::new(12.0, 9.0),
            Vec2::new(12.0, 12.0),
        );
        ui.painter().rect_filled(
            swatch,
            3.0,
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_faint()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_main()
            },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    /// One format card in the export grid.
    pub(crate) fn export_format_card(
        &self,
        ui: &mut egui::Ui,
        fmt: ExportFormat,
        selected: bool,
        width: f32,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 76.0), egui::Sense::click());
        let fill = if selected {
            self.theme.accent_soft()
        } else if resp.hovered() {
            self.theme.card_hover()
        } else {
            self.theme.card_selected()
        };
        ui.painter().rect(
            rect,
            10.0,
            fill,
            egui::Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    self.theme.accent()
                } else {
                    self.theme.bg_sheets_header()
                },
            ),
            egui::StrokeKind::Inside,
        );
        let tile =
            egui::Rect::from_min_size(rect.left_top() + Vec2::new(12.0, 12.0), Vec2::splat(26.0));
        ui.painter().rect_filled(
            tile,
            6.0,
            if selected {
                self.theme.card_selected()
            } else {
                self.theme.bg_sidebar()
            },
        );
        ui.painter().text(
            tile.center(),
            egui::Align2::CENTER_CENTER,
            fmt.icon(),
            FontId::proportional(13.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_dim()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.top() + 44.0),
            egui::Align2::LEFT_TOP,
            fmt.short_label(),
            FontId::proportional(12.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_bright()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.top() + 60.0),
            egui::Align2::LEFT_TOP,
            match fmt {
                ExportFormat::Pdf => "Print-ready",
                ExportFormat::Docx => "Word",
                ExportFormat::Epub => "Ebook",
                ExportFormat::Html => "Web page",
                ExportFormat::Rtf => "Rich text",
                ExportFormat::Md => "Source",
                ExportFormat::Odt => "LibreOffice",
                ExportFormat::Latex => "Typesetting",
            },
            FontId::proportional(9.5),
            self.theme.text_faint(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    pub(crate) fn show_export_popover(&mut self, ctx: &egui::Context) {
        if !self.show_export_popover {
            return;
        }
        // Deferred so the card rows stay read-only inside their closures.
        let mut apply_style: Option<String> = None;
        let mut apply_format: Option<ExportFormat> = None;
        let mut do_new_style = false;
        let mut do_edit_style = false;
        let mut do_remove_style = false;
        let mut do_import_style = false;
        let mut do_attach_font = false;
        let mut do_clear_fonts = false;
        let mut do_preview = false;
        let mut do_save = false;
        let mut do_share = false;
        let mut do_archive = false;
        let mut do_import_archive = false;
        let mut close = false;
        let targets = self.export_targets();
        let count = targets.len();
        let can_act = !targets.is_empty();
        let mut styles = vec!["Built-in".to_string()];
        styles.extend(VIRTUAL_STYLES.iter().map(|(n, _)| n.to_string()));
        styles.extend(Self::list_styles());
        if !styles.contains(&self.export_css_name) {
            styles.push(self.export_css_name.clone());
        }
        let preview_title = self
            .sheets
            .get(self.selected_sheet)
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "Untitled".to_string());
        let preview_theme = ExportTheme::from_css(&self.export_css);
        let preview_title_family = self.preview_font(ctx, &preview_theme.title);
        let preview_body_family = self.preview_font(ctx, &preview_theme.body);
        let preview_title_size = (preview_theme.title.size_pt * 0.62).clamp(7.0, 10.0);
        let preview_body_size = (preview_theme.body.size_pt * 0.62).clamp(6.0, 8.5);
        let preview_body_text = self
            .sheets
            .get(self.selected_sheet)
            .map(|s| {
                s.content
                    .lines()
                    .map(|line| line.trim())
                    .find(|line| !line.is_empty() && !line.starts_with('#'))
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect::<String>()
            })
            .unwrap_or_default();
        let screen = ctx.viewport_rect();
        // The rail stays as long as it fits (down to 640, a wasm case);
        // the preview goes first, below 860. The popover keeps clear of the
        // window edges.
        let dropdown = screen.width() < 640.0;
        let no_preview = screen.width() < 860.0;
        let size = Vec2::new(
            (screen.width() - 40.0).clamp(660.0, 760.0),
            (screen.height() - 40.0).clamp(380.0, 640.0),
        );
        egui::Window::new("Export")
        .id(egui::Id::new("export_modal"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .fixed_pos(screen.center() - size * 0.5)
        .fixed_size(size)
        .frame(self.modal_frame())
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            self.modal_top_bar(ui, "Export", &mut close, size.x - 8.0);
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 32,
                    right: 32,
                    top: 18,
                    bottom: 14,
                })
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    ui.label(
                        RichText::new("Export")
                            .size(24.0)
                            .strong()
                            .color(self.theme.text_bright()),
                    );
                    ui.label(
                        RichText::new(if count == 0 {
                            "Nothing selected to export".to_string()
                        } else if count == 1 {
                            "1 sheet selected  ·  Ariadne library".to_string()
                        } else {
                            format!("{count} sheets selected  ·  Ariadne library")
                        })
                        .size(11.5)
                        .color(self.theme.text_dim()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(12.0);
                    let body_h = (size.y - 250.0).max(290.0);
                    if dropdown {
                        let block_w = 396.0;
                        let body_max = (size.y - 170.0).max(160.0);
                        ScrollArea::vertical()
                            .max_height(body_max)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(
                                        ((ui.available_width() - block_w) * 0.5).max(0.0),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_width(block_w);
                                        Self::dashboard_section(
                                            ui,
                                            self.theme,
                                            "STYLE",
                                        );
                                        let mut chosen: Option<String> = None;
                                        egui::ComboBox::from_id_salt(
                                            "export style narrow",
                                        )
                                        .selected_text(self.export_css_name.clone())
                                        .width(block_w)
                                        .show_ui(ui, |ui| {
                                            for name in &styles {
                                                if ui
                                                    .selectable_label(
                                                        self.export_css_name == *name,
                                                        name,
                                                    )
                                                    .clicked()
                                                {
                                                    chosen = Some(name.clone());
                                                }
                                            }
                                            ui.separator();
                                            if ui.button("New style…").clicked() {
                                                do_new_style = true;
                                                ui.close();
                                            }
                                            if ui
                                                .button("Edit this style…")
                                                .clicked()
                                            {
                                                do_edit_style = true;
                                                ui.close();
                                            }
                                            if ui
                                                .button("Import a .css style…")
                                                .clicked()
                                            {
                                                do_import_style = true;
                                                ui.close();
                                            }
                                            if ui.button("Attach a font…").clicked() {
                                                do_attach_font = true;
                                                ui.close();
                                            }
                                        });
                                        if let Some(name) = chosen {
                                            apply_style = Some(name);
                                        }
                                        ui.add_space(10.0);
                                        Self::dashboard_section(
                                            ui,
                                            self.theme,
                                            "FORMAT",
                                        );
                                        for row in
                                            ExportFormat::grid_order().chunks(3)
                                        {
                                            ui.horizontal(|ui| {
                                                for &fmt in row {
                                                    if self.export_format_card(
                                                        ui,
                                                        fmt,
                                                        self.export_format == fmt,
                                                        128.0,
                                                    ) {
                                                        apply_format = Some(fmt);
                                                    }
                                                    ui.add_space(6.0);
                                                }
                                            });
                                            ui.add_space(8.0);
                                        }
                                        ui.horizontal(|ui| {
                                            ui.checkbox(
                                                &mut self.handout_notes,
                                                RichText::new(
                                                    "Handout notes  ·  include speaker notes",
                                                )
                                                .size(10.5),
                                            );
                                        });
                                        if !no_preview {
                                            ui.add_space(10.0);
                                            Self::dashboard_section(
                                                ui,
                                                self.theme,
                                                "PREVIEW",
                                            );
                                            egui::Frame::new()
                                                .fill(self.theme.bg_sheets())
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    self.theme.bg_sheets_header(),
                                                ))
                                                .corner_radius(10.0)
                                                .inner_margin(egui::Margin::symmetric(
                                                    14, 12,
                                                ))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        egui::Frame::new()
                                                            .fill(Color32::WHITE)
                                                            .corner_radius(4.0)
                                                            .inner_margin(
                                                                egui::Margin::symmetric(
                                                                    9, 9,
                                                                ),
                                                            )
                                                            .show(ui, |ui| {
                                                                ui.set_width(118.0);
                                                                ui.vertical(|ui| {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            &preview_title,
                                                                        )
                                                                        .font(FontId::new(
                                                                            preview_title_size,
                                                                            preview_title_family.clone(),
                                                                        ))
                                                                        .color(Color32::from_rgb(45, 42, 38)),
                                                                    );
                                                                    for width in
                                                                        [104.0, 88.0, 112.0]
                                                                    {
                                                                        let (rect, _) = ui.allocate_exact_size(
                                                                            Vec2::new(width, 3.0),
                                                                            egui::Sense::hover(),
                                                                        );
                                                                        ui.painter().rect_filled(
                                                                            rect,
                                                                            2.0,
                                                                            Color32::from_rgb(217, 208, 194),
                                                                        );
                                                                        ui.add_space(4.0);
                                                                    }
                                                                });
                                                            });
                                                        ui.add_space(14.0);
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}  ·  {}",
                                                                    self.export_css_name,
                                                                    self.export_format.short_label()
                                                                ))
                                                                .size(11.0)
                                                                .strong()
                                                                .color(self.theme.text_bright()),
                                                            );
                                                            ui.label(
                                                                RichText::new(
                                                                    "Preview opens a separate window with every page.",
                                                                )
                                                                .size(9.5)
                                                                .color(self.theme.text_faint()),
                                                            );
                                                        });
                                                    });
                                                });
                                        }
                                    });
                                });
                            });
                    } else {
                    // Content 624 wide at the 660 popover: rail 168 +
                    // 14 + 3x128 + 2x6 = 598, centred in the slack.
                    let block_w = 598.0;
                    ui.horizontal(|ui| {
                        ui.add_space(((ui.available_width() - block_w) * 0.5).max(0.0));
                        ui.allocate_ui_with_layout(
                            Vec2::new(168.0, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                Self::dashboard_section(ui, self.theme, "STYLE");
                                for name in &styles {
                                    if self.export_style_row(
                                        ui,
                                        name,
                                        self.export_css_name == *name,
                                    ) {
                                        apply_style = Some(name.clone());
                                    }
                                }
                                ui.add_space(12.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!(
                                                "{}  New style",
                                                icon::PLUS
                                            ))
                                            .size(11.0)
                                            .color(self.theme.accent()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    do_new_style = true;
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("Built-ins open as a copy to edit.")
                                        .size(9.5)
                                        .color(self.theme.text_faint()),
                                );
                                ui.add_space(12.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(icon::PENCIL_SIMPLE)
                                                    .size(15.0),
                                            )
                                            .fill(Color32::TRANSPARENT),
                                        )
                                        .on_hover_text(if self.export_css_name == "Built-in" {
                                            "Built-in cannot be edited"
                                        } else if is_reserved_style(&self.export_css_name) {
                                            "Open a customizable copy"
                                        } else {
                                            "Edit this style"
                                        })
                                        .clicked()
                                    {
                                        do_edit_style = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(icon::DOWNLOAD_SIMPLE)
                                                    .size(15.0),
                                            )
                                            .fill(Color32::TRANSPARENT),
                                        )
                                        .on_hover_text("Import a .css style file")
                                        .clicked()
                                    {
                                        do_import_style = true;
                                    }
                                    if ui
                                        .add_enabled(
                                            !is_reserved_style(&self.export_css_name),
                                            egui::Button::new(
                                                RichText::new(icon::TRASH).size(15.0),
                                            )
                                            .fill(Color32::TRANSPARENT),
                                        )
                                        .on_hover_text("Delete this style file")
                                        .clicked()
                                    {
                                        do_remove_style = true;
                                    }
                                    ui.label(
                                        RichText::new(if self.attached_fonts.is_empty() {
                                            "system fonts".to_string()
                                        } else {
                                            format!(
                                                "{} attached",
                                                self.attached_fonts.len()
                                            )
                                        })
                                        .size(9.0)
                                        .color(self.theme.text_faint()),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(icon::PAPERCLIP).size(14.0),
                                            )
                                            .fill(Color32::TRANSPARENT),
                                        )
                                        .on_hover_text(
                                            "Attach a font file (.ttf, .otf, .ttc)",
                                        )
                                        .clicked()
                                    {
                                        do_attach_font = true;
                                    }
                                    if !self.attached_fonts.is_empty()
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::X).size(14.0),
                                                )
                                                .fill(Color32::TRANSPARENT),
                                            )
                                            .on_hover_text("Clear attached fonts")
                                            .clicked()
                                    {
                                        do_clear_fonts = true;
                                    }
                                });
                            },
                        );
                        ui.add_space(14.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                Self::dashboard_section(ui, self.theme, "FORMAT");
                                for row in ExportFormat::grid_order().chunks(3) {
                                    ui.horizontal(|ui| {
                                        for &fmt in row {
                                            if self.export_format_card(
                                                ui,
                                                fmt,
                                                self.export_format == fmt,
                                                128.0,
                                            ) {
                                                apply_format = Some(fmt);
                                            }
                                            ui.add_space(6.0);
                                        }
                                    });
                                    ui.add_space(10.0);
                                }
                                ui.horizontal(|ui| {
                                    ui.checkbox(
                                        &mut self.handout_notes,
                                        RichText::new(
                                            "Handout notes  ·  include speaker notes",
                                        )
                                        .size(10.5),
                                    );
                                });
                                ui.add_space(10.0);
                                if !no_preview {
                                Self::dashboard_section(ui, self.theme, "PREVIEW");
                                egui::Frame::new()
                                    .fill(self.theme.bg_sheets())
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        self.theme.bg_sheets_header(),
                                    ))
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::symmetric(16, 14))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            egui::Frame::new()
                                                .fill(Color32::WHITE)
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    self.theme.bg_sheets_header(),
                                                ))
                                                .corner_radius(4.0)
                                                .inner_margin(egui::Margin::symmetric(10, 10))
                                                .show(ui, |ui| {
                                                    ui.set_width(158.0);
                                                    ui.vertical(|ui| {
                                                        let mut title_text =
                                                            RichText::new(&preview_title)
                                                                .font(FontId::new(
                                                                    preview_title_size,
                                                                    preview_title_family
                                                                        .clone(),
                                                                ))
                                                                .color(Color32::from_rgb(
                                                                    45, 42, 38,
                                                                ));
                                                        if preview_theme.title.bold {
                                                            title_text = title_text.strong();
                                                        }
                                                        ui.label(title_text);
                                                        if !preview_body_text.is_empty() {
                                                            ui.add_space(2.0);
                                                            ui.label(
                                                                RichText::new(
                                                                    &preview_body_text,
                                                                )
                                                                .font(FontId::new(
                                                                    preview_body_size,
                                                                    preview_body_family
                                                                        .clone(),
                                                                ))
                                                                .color(Color32::from_rgb(
                                                                    92, 86, 76,
                                                                )),
                                                            );
                                                        }
                                                        ui.add_space(4.0);
                                                        for width in [
                                                            146.0, 122.0, 138.0, 100.0,
                                                            142.0, 128.0,
                                                        ] {
                                                            let (rect, _) = ui
                                                                .allocate_exact_size(
                                                                    Vec2::new(width, 4.0),
                                                                    egui::Sense::hover(),
                                                                );
                                                            ui.painter().rect_filled(
                                                                rect,
                                                                2.0,
                                                                Color32::from_rgb(
                                                                    217, 208, 194,
                                                                ),
                                                            );
                                                            ui.add_space(4.0);
                                                        }
                                                    });
                                                });
                                            ui.add_space(20.0);
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{}  ·  {}",
                                                        self.export_css_name,
                                                        self.export_format.short_label()
                                                    ))
                                                    .size(12.0)
                                                    .strong()
                                                    .color(self.theme.text_bright()),
                                                );
                                                ui.add_space(3.0);
                                                ui.label(
                                                    RichText::new(
                                                        "The selected style applies to every page.",
                                                    )
                                                    .size(10.0)
                                                    .color(self.theme.text_faint()),
                                                );
                                                ui.label(
                                                    RichText::new(
                                                        "Preview opens a separate window with every page.",
                                                    )
                                                    .size(10.0)
                                                    .color(self.theme.text_faint()),
                                                );
                                            });
                                        });
                                    });
                                }
                            },
                        );
                    });
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if dropdown
                                        || screen.width() < 760.0
                                    {
                                        format!("{}  Share", icon::ARCHIVE)
                                    } else {
                                        format!(
                                            "{}  Share project archive (.zip)",
                                            icon::ARCHIVE
                                        )
                                    })
                                    .size(10.5)
                                    .color(self.theme.accent()),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            do_archive = true;
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add_enabled(
                                        can_act,
                                        egui::Button::new(
                                            RichText::new("Save to file")
                                                .size(10.5)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(self.theme.accent())
                                        .min_size(Vec2::new(100.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    do_save = true;
                                }
                                if !no_preview {
                                    ui.add_space(6.0);
                                    if ui
                                        .add_enabled(
                                            can_act,
                                            egui::Button::new(
                                                RichText::new("Preview").size(10.5),
                                            )
                                            .fill(self.theme.card_selected())
                                            .stroke(egui::Stroke::new(
                                                1.0,
                                                self.theme.bg_sheets_header(),
                                            ))
                                            .min_size(Vec2::new(72.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        do_preview = true;
                                    }
                                }
                                ui.add_space(6.0);
                                if ui
                                    .add_enabled(
                                        can_act,
                                        egui::Button::new(
                                            RichText::new("Open").size(10.5),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("Open with the default app")
                                    .clicked()
                                {
                                    do_share = true;
                                }
                            },
                        );
                    });
                });
                // Rare enough for the wide layout; at the narrow sizes
                // it would push the dialog past the window.
                if screen.width() >= 760.0 {
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}  Import project archive…",
                                    icon::FILE_ZIP
                                ))
                                .size(10.5)
                                .color(self.theme.text_faint()),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Merge a .zip backup into this library")
                        .clicked()
                    {
                        do_import_archive = true;
                    }
                }
            self.modal_bar_finish(ui, "Export", &mut close);
        });
        if close {
            self.show_export_popover = false;
            return;
        }
        if let Some(name) = apply_style {
            self.apply_named_style(&name);
        }
        if let Some(fmt) = apply_format {
            self.export_format = fmt;
            self.save_library();
        }
        if do_new_style {
            self.style_editor = Some(StyleEditState {
                name: String::new(),
                content: STYLE_TEMPLATE.to_string(),
                is_new: true,
            });
        }
        if do_edit_style {
            match self.export_css_name.as_str() {
                "Built-in" => {}
                name if virtual_style_css(name).is_some() => {
                    self.style_editor = Some(StyleEditState {
                        name: format!("{name} copy"),
                        content: virtual_style_css(name).unwrap_or_default().to_string(),
                        is_new: true,
                    });
                }
                name => {
                    let content = Self::styles_dir()
                        .and_then(|d| std::fs::read_to_string(d.join(format!("{name}.css"))).ok())
                        .unwrap_or_default();
                    self.style_editor = Some(StyleEditState {
                        name: name.to_string(),
                        content,
                        is_new: false,
                    });
                }
            }
        }
        if do_remove_style {
            let name = self.export_css_name.clone();
            self.remove_style(&name);
        }
        if do_import_style {
            #[cfg(feature = "dialogs")]
            self.dialogs.ask(
                craft_dialogs::FileDialog::open().filter("CSS stylesheet", &["css"]),
                PendingDialog::ImportStyle,
            );
            #[cfg(not(feature = "dialogs"))]
            {
                self.status = "Loading a style needs the dialogs feature".to_string();
            }
        }
        if do_attach_font {
            self.attach_font_file();
        }
        if do_clear_fonts {
            self.attached_fonts.clear();
            self.status = "Attached fonts cleared".to_string();
            self.save_library();
        }
        let fmt = self.export_format;
        if do_import_archive {
            self.show_export_popover = false;
            self.import_project_archive();
        } else if do_archive {
            self.save_project_archive();
            self.show_export_popover = false;
        } else if do_preview {
            self.open_preview_window(fmt);
        } else if do_save {
            self.export_format = fmt;
            self.save_library();
            self.do_export(fmt);
            self.show_export_popover = false;
        } else if do_share {
            self.share_export(fmt);
        }
    }
}

impl WritingApp {
    /// Filename stem from the first selected sheet's title, made filesystem-safe.
    pub(crate) fn export_stem(sheets: &[Sheet], idxs: &[usize]) -> String {
        let first = idxs
            .first()
            .and_then(|i| sheets.get(*i))
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "untitled".to_string());
        let mut stem: String = first
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else if c.is_whitespace() {
                    '-'
                } else {
                    '\0'
                }
            })
            .filter(|c| *c != '\0')
            .collect();
        while stem.contains("--") {
            stem = stem.replace("--", "-");
        }
        stem = stem.trim_matches('-').to_string();
        if stem.is_empty() {
            stem = "ariadne-export".to_string();
        }
        if stem.chars().count() > 40 {
            stem = stem.chars().take(40).collect();
        }
        if idxs.len() > 1 {
            stem = format!("{stem}-plus-{}", idxs.len() - 1);
        }
        stem
    }

    /// Build the export bytes and write them to disk: through a save dialog
    /// when the `dialogs` feature is on, otherwise into the Downloads folder
    /// (or temp dir) with the path reported in the status bar.
    pub(crate) fn do_export(&mut self, fmt: ExportFormat) {
        self.start_document_export(fmt, false);
    }

    /// Build an export and deliver it. Page-heavy formats (PDF/DOCX/EPUB)
    /// run on a worker thread so a long manuscript cannot freeze the UI;
    /// text formats stay synchronous because they are effectively instant.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn start_document_export(&mut self, fmt: ExportFormat, open_with_app: bool) {
        let targets = self.export_targets();
        if targets.is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        if self.export_rx.is_some() {
            self.status = "An export is already running".to_string();
            return;
        }
        let stem = Self::export_stem(&self.sheets, &targets);
        let filename = format!("{stem}.{}", fmt.extension());
        let heavy = !cfg!(target_arch = "wasm32")
            && matches!(
                fmt,
                ExportFormat::Pdf | ExportFormat::Docx | ExportFormat::Epub | ExportFormat::Odt
            );
        if !heavy {
            let (bytes, warnings) = self.export_bytes_for(fmt, &targets);
            if open_with_app {
                self.finish_share_export(&bytes, &filename, &warnings);
            } else {
                self.write_export_file(&bytes, &filename, fmt, &warnings);
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut warnings = Vec::new();
            if let Some(warning) = self.refresh_active_style() {
                warnings.push(warning);
            }
            let sheets = self.sheets.clone();
            let export_css = self.export_css.clone();
            let attached_fonts = self.attached_fonts.clone();
            let attached_images = self.attached_images.clone();
            let export_author = self.export_author.clone();
            let export_language = self.export_language.clone();
            let export_cover = self.export_cover.clone();
            let smart_quotes = self.smart_quotes;
            let idxs = targets.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut app = Self::export_worker_app(
                    sheets,
                    export_css,
                    attached_fonts,
                    attached_images,
                    export_author,
                    export_language,
                    export_cover,
                    smart_quotes,
                );
                let (bytes, mut worker_warnings) = match fmt {
                    ExportFormat::Pdf => app.export_pdf_bytes(&idxs),
                    ExportFormat::Docx => (app.export_docx_bytes(&idxs), Vec::new()),
                    ExportFormat::Epub => (app.export_epub_bytes(&idxs), Vec::new()),
                    ExportFormat::Odt => (app.export_odt_bytes(&idxs), Vec::new()),
                    _ => (Vec::new(), Vec::new()),
                };
                worker_warnings.extend(warnings);
                let _ = tx.send(ExportWorkerResult {
                    bytes,
                    warnings: worker_warnings,
                });
            });
            self.export_rx = Some(rx);
            self.export_pending = Some(ExportPending {
                filename,
                fmt,
                open_with_app,
            });
            self.status = "Exporting…".to_string();
            self.show_export_popover = false;
        }
    }

    /// Poll the export worker and deliver finished bytes on the UI thread
    /// (dialogs and browser downloads must run here).
    pub(crate) fn poll_export_job(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.export_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.export_rx = None;
                let Some(pending) = self.export_pending.take() else {
                    return;
                };
                if pending.open_with_app {
                    self.finish_share_export(&result.bytes, &pending.filename, &result.warnings);
                } else {
                    self.write_export_file(
                        &result.bytes,
                        &pending.filename,
                        pending.fmt,
                        &result.warnings,
                    );
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.export_rx = None;
                self.export_pending = None;
                self.status = "Export failed: the worker stopped unexpectedly".to_string();
            }
        }
    }

    /// Build export bytes for the given sheets, refreshing the active style
    /// from its file first so outside edits apply.
    pub(crate) fn export_bytes_for(
        &mut self,
        fmt: ExportFormat,
        targets: &[usize],
    ) -> (Vec<u8>, Vec<String>) {
        let mut warnings: Vec<String> = Vec::new();
        if let Some(warning) = self.refresh_active_style() {
            warnings.push(warning);
        }
        let bytes: Vec<u8> = match fmt {
            ExportFormat::Md => self.export_markdown(targets).into_bytes(),
            ExportFormat::Html => self.export_html(targets).into_bytes(),
            ExportFormat::Rtf => self.export_rtf(targets).into_bytes(),
            ExportFormat::Pdf => {
                let (bytes, mut w) = self.export_pdf_bytes(targets);
                warnings.append(&mut w);
                bytes
            }
            ExportFormat::Docx => self.export_docx_bytes(targets),
            ExportFormat::Epub => self.export_epub_bytes(targets),
            ExportFormat::Odt => self.export_odt_bytes(targets),
            ExportFormat::Latex => self.export_latex(targets).into_bytes(),
        };
        (bytes, warnings)
    }

    /// Write finished export bytes to disk via a save dialog (or straight to
    /// Downloads without the dialogs feature), reporting into the status bar.
    pub(crate) fn write_export_file(
        &mut self,
        bytes: &[u8],
        filename: &str,
        fmt: ExportFormat,
        warnings: &[String],
    ) {
        let count = self.export_targets().len();
        let noun = if count == 1 { "sheet" } else { "sheets" };
        #[cfg(feature = "dialogs")]
        {
            let (label, ext) = match fmt {
                ExportFormat::Md => ("Markdown", "md"),
                ExportFormat::Html => ("Web page", "html"),
                ExportFormat::Rtf => ("Rich Text", "rtf"),
                ExportFormat::Pdf => ("PDF", "pdf"),
                ExportFormat::Docx => ("Word", "docx"),
                ExportFormat::Epub => ("ePub", "epub"),
                ExportFormat::Odt => ("OpenDocument", "odt"),
                ExportFormat::Latex => ("LaTeX", "tex"),
            };
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter(label, &[ext]),
                PendingDialog::SaveExport {
                    bytes: bytes.to_vec(),
                    fmt,
                    count,
                    noun: noun.to_string(),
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
                if crate::web::download(filename, bytes, crate::web::mime_for_ext(&fmt.extension()))
                {
                    self.status = format!("Downloaded {count} {noun}");
                    Self::append_warnings(&mut self.status, warnings);
                } else {
                    self.status = "Export failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(std::env::temp_dir);
                let path = dir.join(&filename);
                match std::fs::write(&path, &bytes) {
                    Ok(()) => {
                        self.status = format!("Exported {count} {noun} to {}", path.display());
                        Self::append_warnings(&mut self.status, &warnings);
                    }
                    Err(e) => self.status = format!("Export failed: {e}"),
                }
            }
        }
    }

    pub(crate) fn append_warnings(status: &mut String, warnings: &[String]) {
        for w in warnings {
            status.push_str(" (");
            status.push_str(w);
            status.push(')');
        }
    }

    /// Human-readable byte size for the preview dialog.
    pub(crate) fn human_size(bytes: usize) -> String {
        if bytes < 1024 {
            format!("{bytes} B")
        } else if bytes < 1024 * 1024 {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        } else {
            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
        }
    }

    /// Count non-overlapping occurrences of a byte needle.
    pub(crate) fn count_occurrences(haystack: &[u8], needle: &[u8]) -> usize {
        if needle.is_empty() || haystack.len() < needle.len() {
            return 0;
        }
        haystack
            .windows(needle.len())
            .filter(|w| *w == needle)
            .count()
    }

    /// One-line summary of binary export output for the preview dialog.
    pub(crate) fn export_summary(fmt: ExportFormat, bytes: &[u8]) -> String {
        let size = Self::human_size(bytes.len());
        match fmt {
            ExportFormat::Pdf => {
                let mut parts = vec![format!("PDF document"), format!("{size}")];
                let pages = Self::count_occurrences(bytes, b"/Type /Page ")
                    + Self::count_occurrences(bytes, b"/Type/Page");
                if pages > 0 {
                    parts.push(format!(
                        "{} {}",
                        pages,
                        if pages == 1 { "page" } else { "pages" }
                    ));
                }
                let fonts = Self::count_occurrences(bytes, b"FontFile2");
                if fonts > 0 {
                    parts.push(format!(
                        "{} embedded {}",
                        fonts,
                        if fonts == 1 { "font" } else { "fonts" }
                    ));
                }
                let images = Self::count_occurrences(bytes, b"/Subtype/Image")
                    + Self::count_occurrences(bytes, b"/Subtype /Image");
                if images > 0 {
                    parts.push(format!(
                        "{} {}",
                        images,
                        if images == 1 { "image" } else { "images" }
                    ));
                }
                parts.join(" · ")
            }
            ExportFormat::Docx => {
                let media = Self::count_occurrences(bytes, b"word/media/");
                let mut s = format!("Word document · {size}");
                if media > 0 {
                    s.push_str(&format!(
                        " · {} {}",
                        media,
                        if media == 1 { "image" } else { "images" }
                    ));
                }
                s
            }
            ExportFormat::Epub => {
                let media = Self::count_occurrences(bytes, b"OEBPS/images/");
                let mut s = format!("ePub book · {size}");
                if media > 0 {
                    s.push_str(&format!(
                        " · {} {}",
                        media,
                        if media == 1 { "image" } else { "images" }
                    ));
                }
                s
            }
            _ => format!("{} · {size}", fmt.label()),
        }
    }
}
