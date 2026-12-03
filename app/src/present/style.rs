//! The presenter console's style panel: presets, colours, fonts and the
//! per-slide scheme controls.

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

use crate::icons as icon;
use crate::{PresentAspect, PresentTab, Slide, WritingApp};

impl WritingApp {
    /// Style-tab sidebar: the existing style controls in a scrollable panel.
    pub(crate) fn presenter_style_sidebar(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        _slides: &[Slide],
        height: f32,
    ) {
        let theme = self.theme;
        egui::Frame::new()
            .fill(theme.bg_sidebar())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(12.0)
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_height((height - 24.0).max(220.0));
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("present-style-sidebar")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.presenter_style(ctx, ui);
                    });
            });
    }

    /// One color-theme card in the presenter style panel.
    pub(crate) fn presenter_theme_card(
        &self,
        ui: &mut egui::Ui,
        name: &str,
        swatches: &[Color32],
        selected: bool,
    ) -> bool {
        let theme = self.theme;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(162.0, 52.0), egui::Sense::click());
        let fill = if selected {
            theme.accent_soft()
        } else if resp.hovered() {
            theme.card_hover()
        } else {
            theme.card_selected()
        };
        ui.painter().rect(
            rect,
            9.0,
            fill,
            egui::Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    theme.accent()
                } else {
                    theme.bg_sheets_header()
                },
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 10.0, rect.top() + 8.0),
            egui::Align2::LEFT_TOP,
            name,
            FontId::proportional(11.0),
            if selected {
                theme.accent()
            } else {
                theme.text_bright()
            },
        );
        for (i, color) in swatches.iter().take(5).enumerate() {
            let sw = egui::Rect::from_min_size(
                rect.left_top() + Vec2::new(10.0 + i as f32 * 15.0, 30.0),
                Vec2::new(11.0, 11.0),
            );
            ui.painter().rect_filled(sw, 3.0, *color);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    /// Presenter Style tab: header/body fonts plus rotating background
    /// colors. Empty colors follow the app theme; otherwise slide `i` uses
    /// `colors[i % len]`, so multiple colors rotate every slide.
    pub(crate) fn presenter_style(&mut self, _ctx: &egui::Context, ui: &mut egui::Ui) {
        let theme = self.theme;
        // Large Play button: moves to the Slides tab and launches the
        // audience window.
        ui.add_space(4.0);
        if ui
            .add_sized(
                egui::Vec2::new(ui.available_width(), 48.0),
                egui::Button::new(
                    RichText::new(format!("{}  Play", icon::PLAY))
                        .size(18.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(theme.accent()),
            )
            .on_hover_text("Start presenting: open the Slides tab and the audience window")
            .clicked()
        {
            self.present_tab = PresentTab::Slides;
            self.present_window_placed = false;
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Slide style")
                .size(22.0)
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
            RichText::new("Fonts and background colors for the audience window and minis.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(10.0);
        // Prebuilt color themes: a compact card grid, with the selected
        // preset (or the app theme) visible first and the rest behind a menu.
        Self::dashboard_section(ui, theme, "COLOR THEME");
        let matched = self.present_preset_match();
        let mut visible: Vec<(&'static str, [&'static str; 5])> = Vec::new();
        if let Some(name) = matched {
            if let Some(preset) = Self::PRESENT_THEMES.iter().find(|(n, _)| *n == name) {
                visible.push(*preset);
            }
        }
        for preset in Self::PRESENT_THEMES.iter() {
            if visible.len() >= 3 {
                break;
            }
            if !visible.iter().any(|(n, _)| *n == preset.0) {
                visible.push(*preset);
            }
        }
        let mut apply_preset: Option<Option<&'static str>> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let app_swatches = [
                theme.bg_app(),
                theme.bg_panel(),
                theme.accent(),
                theme.text_main(),
                theme.text_dim(),
            ];
            if self.presenter_theme_card(
                ui,
                "App theme",
                &app_swatches,
                self.present_colors.is_empty(),
            ) {
                apply_preset = Some(None);
            }
            for (name, cols) in &visible {
                let swatches: Vec<Color32> = cols
                    .iter()
                    .filter_map(|h| Self::present_color_from_hex(h))
                    .collect();
                if self.presenter_theme_card(ui, name, &swatches, matched == Some(*name)) {
                    apply_preset = Some(Some(*name));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.menu_button(
                RichText::new("More themes…")
                    .size(9.5)
                    .color(theme.accent()),
                |ui| {
                    for (name, cols) in Self::PRESENT_THEMES {
                        let swatches: Vec<Color32> = cols
                            .iter()
                            .filter_map(|h| Self::present_color_from_hex(h))
                            .collect();
                        ui.horizontal(|ui| {
                            for color in &swatches {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, 3.0, *color);
                            }
                            if ui.selectable_label(matched == Some(name), name).clicked() {
                                apply_preset = Some(Some(name));
                                ui.close();
                            }
                        });
                    }
                },
            );
            if !self.present_colors.is_empty() && matched.is_none() {
                ui.label(
                    RichText::new("Custom colors")
                        .size(9.5)
                        .color(theme.text_faint()),
                );
            }
        });
        if let Some(p) = apply_preset {
            match p {
                None => {
                    self.present_colors.clear();
                    self.save_library();
                }
                Some(name) => {
                    self.present_colors = Self::present_preset_colors(name);
                    self.save_library();
                }
            }
        }
        ui.add_space(12.0);
        // Header + body font pickers. Deferred apply so combo rows stay read-only.
        let families = self.system_font_families();
        ui.label(
            RichText::new("Header font")
                .strong()
                .color(theme.text_bright()),
        );
        let header_current = self
            .present_header_family()
            .unwrap_or_else(|| "Built-in".to_string());
        let mut apply_header: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("present header font")
            .selected_text(header_current)
            .width(200.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.present_header_family().is_none(), "Built-in")
                    .on_hover_text("The default proportional font")
                    .clicked()
                {
                    apply_header = Some(None);
                }
                for name in &families {
                    if ui
                        .selectable_label(
                            self.present_header_family().as_deref() == Some(name),
                            name,
                        )
                        .clicked()
                    {
                        apply_header = Some(Some(name.clone()));
                    }
                }
            });
        if let Some(f) = apply_header {
            self.present_header_font = f;
            // Legacy field stays empty going forward.
            self.present_font_family = None;
            self.save_library();
        }
        ui.label(
            RichText::new("Slide titles and subheadings.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("Body font")
                .strong()
                .color(theme.text_bright()),
        );
        let body_current = self
            .present_body_family()
            .unwrap_or_else(|| "Built-in".to_string());
        let mut apply_body: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("present body font")
            .selected_text(body_current)
            .width(200.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.present_body_family().is_none(), "Built-in")
                    .on_hover_text("The default proportional font")
                    .clicked()
                {
                    apply_body = Some(None);
                }
                for name in &families {
                    if ui
                        .selectable_label(self.present_body_family().as_deref() == Some(name), name)
                        .clicked()
                    {
                        apply_body = Some(Some(name.clone()));
                    }
                }
            });
        if let Some(f) = apply_body {
            self.present_body_font = f;
            self.present_font_family = None;
            self.save_library();
        }
        ui.label(
            RichText::new("Bullets, quotes, and placeholders; code stays monospace.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(12.0);
        // Background colors, rotating per slide.
        ui.label(
            RichText::new("Background colors")
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
        RichText::new(
            "Slides rotate through these: slide 1 uses color 1, slide 2 uses color 2, then repeats. Empty = the app theme.",
        )
        .small()
        .color(theme.text_dim()),
    );
        ui.add_space(4.0);
        let mut remove_idx: Option<usize> = None;
        let mut colors_dirty = false;
        for i in 0..self.present_colors.len() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}", i + 1))
                        .small()
                        .color(theme.text_dim()),
                );
                let mut col =
                    Self::present_color_from_hex(&self.present_colors[i]).unwrap_or(Color32::GRAY);
                if ui
                    .color_edit_button_srgba(&mut col)
                    .on_hover_text("Pick this slide color")
                    .changed()
                {
                    self.present_colors[i] = Self::present_color_hex(col);
                    colors_dirty = true;
                }
                // Hex field for precise edits and paste.
                let mut hex = self.present_colors[i].clone();
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut hex)
                        .desired_width(80.0)
                        .hint_text("#rrggbb"),
                );
                if resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                    let norm = if hex.starts_with('#') {
                        hex.clone()
                    } else {
                        format!("#{hex}")
                    };
                    if Self::present_color_from_hex(&norm).is_some() {
                        self.present_colors[i] = norm;
                        colors_dirty = true;
                    } else {
                        self.status = format!("Invalid color “{hex}” — use #rrggbb");
                    }
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove this color")
                    .clicked()
                {
                    remove_idx = Some(i);
                }
            });
        }
        if let Some(idx) = remove_idx {
            self.present_colors.remove(idx);
            self.save_library();
        } else if colors_dirty {
            self.save_library();
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .button("＋ Add color")
                .on_hover_text("Add another rotating background color")
                .clicked()
            {
                const PRESETS: [&str; 8] = [
                    "#1f2933", "#0f2a44", "#264653", "#5b2333", "#1e3a2f", "#3d2b56", "#7a2e2e",
                    "#134e4a",
                ];
                let next = PRESETS
                    .iter()
                    .find(|p| {
                        !self
                            .present_colors
                            .iter()
                            .any(|c| c.eq_ignore_ascii_case(*p))
                    })
                    .unwrap_or(&PRESETS[0]);
                self.present_colors.push(next.to_string());
                self.save_library();
            }
            if !self.present_colors.is_empty()
                && ui
                    .button("Use app theme")
                    .on_hover_text("Clear custom colors")
                    .clicked()
            {
                self.present_colors.clear();
                self.save_library();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Text contrast")
                    .strong()
                    .color(theme.text_bright()),
            );
            for color in [Color32::WHITE, Color32::from_rgb(24, 24, 24)] {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, color);
                ui.painter().rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.0, theme.bg_sheets_header()),
                    egui::StrokeKind::Inside,
                );
            }
            ui.label(
                RichText::new("Automatic")
                    .size(9.5)
                    .color(theme.text_faint()),
            );
        });
        ui.label(
            RichText::new("Light and dark text switch per background for contrast.")
                .size(9.5)
                .color(theme.text_faint()),
        );
        ui.add_space(8.0);
        // Coolors palette import: paste a coolors.co/palette/… link to
        // replace the colors above (offline string parsing, no network).
        ui.label(
            RichText::new("Import from Coolors")
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
        RichText::new("Paste a palette link, e.g. coolors.co/palette/ccd5ae-e9edc9-fefae0-faedcd-d4a373. Importing replaces the colors above.")
            .small()
            .color(theme.text_dim()),
    );
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.coolors_draft)
                    .desired_width(220.0)
                    .hint_text("coolors.co/palette/…"),
            );
            let import_clicked = ui
                .button("Import")
                .on_hover_text("Replace colors with the linked palette")
                .clicked();
            let enter_pressed =
                resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
            if import_clicked || enter_pressed {
                match Self::present_colors_from_coolors_link(&self.coolors_draft) {
                    Some(colors) => {
                        let n = colors.len();
                        self.present_colors = colors;
                        self.coolors_draft.clear();
                        self.save_library();
                        self.status = format!("Imported {n} colors from Coolors");
                    }
                    None => {
                        self.status =
                            "Couldn't find colors in that link — paste a coolors.co/palette/… link"
                                .to_string();
                    }
                }
            }
        });
        if !self.present_colors.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{} color{}: slide 1 uses {}, slide 2 uses {}, and so on.",
                    self.present_colors.len(),
                    if self.present_colors.len() == 1 {
                        ""
                    } else {
                        "s"
                    },
                    self.present_colors[0],
                    if self.present_colors.len() > 1 {
                        self.present_colors[1].as_str()
                    } else {
                        self.present_colors[0].as_str()
                    },
                ))
                .small()
                .color(theme.text_dim()),
            );
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(RichText::new("Export").strong().color(theme.text_bright()));
        ui.label(
        RichText::new("Save this deck with the style above: background colors, header/body fonts, and contrast text.")
            .small()
            .color(theme.text_dim()),
    );
        ui.label(
            RichText::new("Aspect ratio")
                .strong()
                .color(theme.text_bright()),
        );
        let aspect_title = self.present_aspect.hint().to_string();
        let mut apply_aspect: Option<PresentAspect> = None;
        egui::ComboBox::from_id_salt("present aspect")
            .selected_text(aspect_title)
            .width(200.0)
            .show_ui(ui, |ui| {
                for aspect in [PresentAspect::SixteenNine, PresentAspect::FourThree] {
                    if ui
                        .selectable_label(self.present_aspect == aspect, aspect.hint())
                        .on_hover_text(if aspect == PresentAspect::SixteenNine {
                            "Widescreen slides (13.33×7.5in)"
                        } else {
                            "Classic slides (10×7.5in)"
                        })
                        .clicked()
                    {
                        apply_aspect = Some(aspect);
                    }
                }
            });
        if let Some(aspect) = apply_aspect {
            self.present_aspect = aspect;
            self.save_library();
        }
        let aspect_hint = self.present_aspect.title();
        let busy = self.present_export_busy();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if ui
                    .button(format!("{} PDF", icon::FILE_PDF))
                    .on_hover_text(format!("One {aspect_hint} page per slide, no notes"))
                    .clicked()
                {
                    self.do_present_export(false);
                }
                if ui
                    .button(format!("{} PowerPoint", icon::FILE_DOC))
                    .on_hover_text(format!(
                        "Editable {aspect_hint} .pptx with real notes slides"
                    ))
                    .clicked()
                {
                    self.do_present_export(true);
                }
            });
            if busy {
                ui.spinner();
            }
        });
        ui.label(
        RichText::new("PDF has slides only; PowerPoint includes the speaker notes as real notes slides. Shapes stay editable.")
            .small()
            .color(theme.text_dim()),
    );
    }
}
