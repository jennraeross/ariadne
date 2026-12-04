//! Settings.

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

use crate::gdrive::TokenStore as _;

use crate::icons as icon;
use crate::theme::desktop::desktop_theme;
use crate::{
    default_editor_font_size, default_scroll_speed, gdrive, proof_language_label,
    proof_language_tag, sanitize_editor_font_size, update, AppTheme, FocusScope, GdriveMode,
    SettingsTab, SpellDialect, SystemTime, UpdateStatus, WritingApp, PROOF_LANGUAGES,
};

impl WritingApp {
    pub(crate) fn show_settings_popup(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        // Deferred so the combo rows stay read-only inside their closures.
        let mut apply_family: Option<Option<String>> = None;
        let mut apply_theme: Option<AppTheme> = None;
        let mut apply_custom: Option<String> = None;
        let mut open_theme_editor: Option<Option<String>> = None;
        let mut delete_custom: Option<String> = None;
        let mut duplicate_custom: Option<String> = None;
        let mut export_custom: Option<String> = None;
        let mut do_import_custom = false;
        let mut do_move_icloud = false;
        let mut do_unmove_icloud = false;
        let mut do_review_conflicts = false;
        let mut do_gdrive_connect = false;
        let mut do_gdrive_disconnect = false;
        // Listed once per opening, not once per frame: the db is cached.
        let families = self.system_font_families();
        let mut close = false;
        let screen = ctx.viewport_rect();
        // Breakpoints from the design: the rail narrows below 980 and
        // becomes a tab strip below 760. The dialog itself never touches
        // the window edge.
        let narrow = screen.width() < 760.0;
        let mid = screen.width() < 980.0;
        let rail_w = if mid { 168.0 } else { 200.0 };
        let size = Vec2::new(
            (screen.width() - 48.0).clamp(420.0, 760.0),
            (screen.height() - 96.0).clamp(420.0, 780.0),
        );
        egui::Window::new("Settings")
        .id(egui::Id::unique("settings_modal"))
        .open(&mut open)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        // Position from the current screen every frame: an anchor is
        // applied once, so a later interface-scale change left the
        // dialog at the old size and off-centre.
        .fixed_pos(screen.center() - size * 0.5)
        .fixed_size(size)
        .frame(self.modal_frame())
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            self.modal_top_bar(ui, "Settings", &mut close, size.x - 8.0);
            // Roomier modal type: everything without an explicit size
            // inherits this instead of the default body text.
            ui.style_mut().override_font_id =
                Some(egui::FontId::proportional(15.0));
            let content_h =
                (size.y - 48.0 - 56.0 - if narrow { 40.0 } else { 0.0 }).max(300.0);
            // The window is auto-sized, so cap it: without this the
            // theme grid widens it past the screen and the title bar is
            // left short.
            ui.set_max_width(size.x);
            let body_max = (size.x - if narrow { 32.0 } else { rail_w + 40.0 })
                .max(300.0);
            if narrow {
                // The rail becomes the same tabs in a row, daily first,
                // divider before the occasional ones.
                ui.horizontal_wrapped(|ui| {
                    for tab in [
                        SettingsTab::Appearance,
                        SettingsTab::Editor,
                        SettingsTab::Checking,
                        SettingsTab::Sync,
                        SettingsTab::Updates,
                    ] {
                        if tab == SettingsTab::Sync {
                            ui.separator();
                        }
                        if ui
                            .selectable_label(
                                self.settings_tab == tab,
                                RichText::new(tab.title()).size(10.0),
                            )
                            .clicked()
                        {
                            self.settings_tab = tab;
                        }
                    }
                });
                ui.separator();
            }
            ui.horizontal(|ui| {
                if !narrow {
                egui::Frame::new()
                    .fill(self.theme.bg_sidebar())
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 14,
                        top: 18,
                        bottom: 12,
                    })
                    .show(ui, |ui| {
                        ui.set_width(rail_w);
                        ui.set_height(content_h);
                        ui.vertical(|ui| {
                        ui.label(
                            RichText::new("PREFERENCES")
                                .size(9.5)
                                .strong()
                                .color(self.theme.text_faint()),
                        );
                        ui.add_space(8.0);
                        for tab in [
                            SettingsTab::Appearance,
                            SettingsTab::Editor,
                            SettingsTab::Checking,
                            SettingsTab::Sync,
                            SettingsTab::Updates,
                        ] {
                            if self.settings_nav_row(
                                ui,
                                tab,
                                self.settings_tab == tab,
                            ) {
                                self.settings_tab = tab;
                            }
                        }
                        });
                    });
                ui.separator();
                }
                // Right content: the selected tab, scrollable.
                ui.vertical(|ui| {
                    ui.set_max_width(body_max);
                    // Force the column, not just cap it: a ScrollArea's
                    // outer width otherwise takes the window's full
                    // width and pushes the dialog wide.
                    ui.set_width(body_max);
                    if narrow {
                        ui.set_min_width(body_max);
                    } else {
                        ui.set_min_width(440.0);
                    }
                    // The rail used to be what held the dialog open; on
                    // the tab strip the content has to state its height.
                    ui.set_min_height(content_h);
                    let (title, subtitle) = match self.settings_tab {
                        SettingsTab::Appearance => (
                            "Appearance",
                            "Theme, interface scale, and scroll behavior",
                        ),
                        SettingsTab::Editor => {
                            ("Editor", "Font, size, and reading modes")
                        }
                        SettingsTab::Checking => (
                            "Checking",
                            "Spelling, grammar, and style suggestions",
                        ),
                        SettingsTab::Sync => {
                            ("Sync", "iCloud and Google Drive")
                        }
                        SettingsTab::Updates => {
                            ("Updates", "Version and update checks")
                        }
                    };
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(title)
                            .size(26.0)
                            .strong()
                            .color(self.theme.text_bright()),
                    );
                    ui.label(
                        RichText::new(subtitle)
                            .size(11.5)
                            .color(self.theme.text_dim()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    let scroll_h = (content_h - 104.0).max(180.0);
                    ScrollArea::vertical()
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Wrap the tab's content at the column, not at
                            // the window: otherwise the theme grid widens
                            // the dialog past the screen at 125%.
                            ui.set_max_width(body_max);
                            match self.settings_tab {
                            SettingsTab::Appearance => {
            Self::dashboard_section(ui, self.theme, "THEME");
            let mut sections: Vec<(&str, Vec<AppTheme>, &str)> = Vec::new();
            if desktop_theme().is_some() {
                sections.push(("Desktop", vec![AppTheme::Desktop], "theme grid desktop"));
            }
            sections.push(("Dark", AppTheme::dark_themes().to_vec(), "theme grid dark"));
            sections.push(("Light", AppTheme::light_themes().to_vec(), "theme grid light"));
            for (label, themes, grid_id) in sections {
                let mut shown: Vec<AppTheme> = Vec::new();
                if themes.contains(&self.app_theme) {
                    shown.push(self.app_theme);
                }
                for theme in &themes {
                    if shown.len() >= 4 {
                        break;
                    }
                    if !shown.contains(theme) {
                        shown.push(*theme);
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).small().color(self.theme.text_dim()));
                    ui.add_space(6.0);
                    ui.menu_button(
                        RichText::new("More themes…")
                            .size(9.0)
                            .color(self.theme.accent()),
                        |ui| {
                            for theme in &themes {
                                if ui
                                    .selectable_label(
                                        self.app_theme == *theme,
                                        theme.title(),
                                    )
                                    .clicked()
                                {
                                    apply_theme = Some(*theme);
                                    ui.close();
                                }
                            }
                        },
                    );
                });
                if let Some(theme) = self.theme_grid(ui, grid_id, &shown) {
                    apply_theme = Some(theme);
                }
                ui.add_space(4.0);
            }
            ui.label(RichText::new("Custom").small().color(self.theme.text_dim()));
            let custom_ids: Vec<(String, String, bool)> = self
                .custom_themes
                .iter()
                .map(|t| {
                    (
                        t.id.clone(),
                        t.name.clone(),
                        self.active_custom.as_deref() == Some(t.id.as_str()),
                    )
                })
                .collect();
            for (id, name, is_active) in custom_ids {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(is_active, &name)
                        .on_hover_text("Apply this custom theme")
                        .clicked()
                    {
                        apply_custom = Some(id.clone());
                    }
                    if ui.small_button("Edit").on_hover_text("Edit this theme").clicked() {
                        open_theme_editor = Some(Some(id.clone()));
                    }
                    if ui.small_button("Save…").on_hover_text("Export to a file").clicked() {
                        export_custom = Some(id.clone());
                    }
                    if ui.small_button("Copy").on_hover_text("Duplicate this theme").clicked() {
                        duplicate_custom = Some(id.clone());
                    }
                    if ui.small_button("×").on_hover_text("Delete this theme").clicked() {
                        delete_custom = Some(id.clone());
                    }
                });
            }
            ui.horizontal(|ui| {
                if ui.button("New theme…").clicked() {
                    open_theme_editor = Some(None);
                }
                if ui.button("Import…").clicked() {
                    do_import_custom = true;
                }
            });
            ui.add_space(8.0);
            Self::dashboard_section(ui, self.theme, "INTERFACE");
            Self::dashboard_card(ui, self.theme, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{:.0}%",
                                    self.ui_scale * 100.0
                                ))
                                .size(13.0)
                                .strong()
                                .color(self.theme.accent()),
                            );
                        },
                    );
                });
                ui.add_space(6.0);
                let mut scale = self.ui_scale;
                ui.spacing_mut().slider_width = (ui.available_width() - 10.0).max(120.0);
                let resp = ui.add(
                    egui::Slider::new(&mut scale, 0.75..=2.0)
                        .text("Interface scale")
                        .step_by(0.05)
                        .show_value(false),
                );
                if resp.changed() {
                    self.set_ui_scale(scale);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for pct in [75u32, 90, 100, 110, 125, 150, 175, 200] {
                        let scale = pct as f32 / 100.0;
                        if ui
                            .selectable_label(
                                (self.ui_scale - scale).abs() < 0.001,
                                RichText::new(format!("{pct}%")).size(9.5),
                            )
                            .clicked()
                        {
                            self.set_ui_scale(scale);
                        }
                    }
                });
            });
            ui.add_space(8.0);
            Self::dashboard_card(ui, self.theme, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Reset")
                                            .size(9.5)
                                            .color(self.theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.set_scroll_speed(default_scroll_speed());
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{:.2}×",
                                    self.scroll_speed
                                ))
                                .size(13.0)
                                .strong()
                                .color(self.theme.accent()),
                            );
                        },
                    );
                });
                ui.add_space(6.0);
                let mut speed = self.scroll_speed;
                ui.spacing_mut().slider_width = (ui.available_width() - 10.0).max(120.0);
                let resp = ui.add(
                    egui::Slider::new(&mut speed, 0.25..=4.0)
                        .text("Scroll speed")
                        .step_by(0.05)
                        .show_value(false),
                );
                if resp.changed() {
                    self.set_scroll_speed(speed);
                }
            });
                            }
                            SettingsTab::Editor => {

            Self::dashboard_section(ui, self.theme, "EXPORT");
            Self::dashboard_card(ui, self.theme, |ui| {
                // The card fills the pane, so its fields do too; at the
                // narrow width the form is one full-width column.
                let field_w = ui.available_width();
                ui.set_min_width(field_w);
                ui.label(RichText::new("Author").small().color(self.theme.text_dim()));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.export_author)
                            .hint_text("Name written into EPUB metadata")
                            .desired_width(field_w),
                    )
                    .changed()
                {
                    self.save_library();
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("eBook language")
                        .small()
                        .color(self.theme.text_dim()),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.export_language)
                            .hint_text("BCP 47, e.g. en, en-GB, de")
                            .desired_width(field_w),
                    )
                    .changed()
                {
                    self.save_library();
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("EPUB cover")
                        .small()
                        .color(self.theme.text_dim()),
                );
                let current = self
                    .export_cover
                    .as_ref()
                    .and_then(|id| self.attached_images.iter().find(|img| &img.id == id))
                    .map(|img| img.name.clone())
                    .unwrap_or_else(|| "None".to_string());
                egui::ComboBox::from_id_salt("epub cover")
                    .selected_text(current)
                    .width(field_w)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(self.export_cover.is_none(), "None")
                            .clicked()
                        {
                            self.export_cover = None;
                            self.save_library();
                        }
                        for img in self.attached_images.clone() {
                            let picked = self.export_cover.as_deref() == Some(img.id.as_str());
                            if ui.selectable_label(picked, &img.name).clicked() {
                                self.export_cover = Some(img.id.clone());
                                self.save_library();
                            }
                        }
                    });
                ui.add_space(6.0);
                if ui
                    .checkbox(&mut self.smart_quotes, "Smart quotes")
                    .on_hover_text(
                        "Straight quotes become typographic ones in HTML, EPUB, DOCX, ODT, LaTeX, RTF and PDF. The sheet keeps its straight quotes.",
                    )
                    .changed()
                {
                    self.save_library();
                }
            });

            ui.horizontal(|ui| {
                ui.label("Font:");
                let current = self
                    .editor_font_family
                    .clone()
                    .unwrap_or_else(|| "Built-in".to_string());
                egui::ComboBox::from_id_salt("editor font family")
                    .selected_text(current)
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.editor_font_family.is_none(),
                                "Built-in",
                            )
                            .on_hover_text("The default proportional font")
                            .clicked()
                        {
                            apply_family = Some(None);
                        }
                        for name in &families {
                            if ui
                                .selectable_label(
                                    self.editor_font_family.as_deref() == Some(name),
                                    name,
                                )
                                .clicked()
                            {
                                apply_family = Some(Some(name.clone()));
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Size");
                let resp = ui.add(
                    egui::Slider::new(&mut self.editor_font_size, 8.0..=32.0)
                        .text("Editor font size")
                        .suffix(" pt"),
                );
                if resp.changed() {
                    self.editor_font_size =
                        sanitize_editor_font_size(self.editor_font_size);
                    self.save_library();
                }
            });
            if ui.button("Reset to default").clicked() {
                self.editor_font_size = default_editor_font_size();
                self.save_library();
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Reading").size(16.0).color(self.theme.text_dim()));
            if ui
                .checkbox(&mut self.typewriter, "Typewriter scrolling (keep the caret line centered)")
                .on_hover_text(format!(
                    "Keep the caret line centered ({})",
                    Self::shortcut_label(
                        ui.ctx(),
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::T,
                    )
                ))
                .changed()
            {
                // Recenter immediately when switched on.
                self.typewriter_last = None;
                self.save_library();
            }
            if ui
                .checkbox(&mut self.focus_mode, "Focus mode (dim text outside the caret's)")
                .on_hover_text(format!(
                    "Dim everything outside the caret's current region ({})",
                    Self::shortcut_label(
                        ui.ctx(),
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::F,
                    )
                ))
                .changed()
            {
                self.save_library();
            }
            if self.focus_mode {
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    ui.label(
                        RichText::new("Keep bright:")
                            .size(12.0)
                            .color(self.theme.text_faint()),
                    );
                    for scope in [
                        FocusScope::Paragraph,
                        FocusScope::Line,
                        FocusScope::Sentence,
                    ] {
                        if ui
                            .selectable_label(self.focus_scope == scope, scope.title())
                            .clicked()
                        {
                            self.focus_scope = scope;
                            self.save_library();
                        }
                    }
                });
            }
            ui.checkbox(&mut self.zen_mode, "Zen mode (hide all interface except the editor)")
                .on_hover_text(format!(
                    "Show only the editor; Esc leaves ({})",
                    Self::shortcut_label(
                        ui.ctx(),
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::Z,
                    )
                ));
                            }
                            SettingsTab::Checking => {
            // Grammar checking: master toggle plus the synced custom
            // dictionary (words added from the fix popup land here and
            // can be removed again, which also syncs).
            if ui
                .checkbox(&mut self.grammar.enabled, "Check spelling and grammar as I type")
                .changed()
            {
                self.grammar.cache.clear();
                self.grammar.generation += 1;
                self.save_library();
            }
            ui.horizontal(|ui| {
                ui.label("Spelling variety:");
                egui::ComboBox::from_id_salt("spell dialect")
                    .selected_text(self.grammar.dialect.label())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for d in SpellDialect::ALL {
                            let picked = self.grammar.dialect == d;
                            if ui.selectable_label(picked, d.label()).clicked() && !picked {
                                self.grammar.dialect = d;
                                // Every cached issue was decided under the
                                // old variety, and in-flight work too.
                                self.grammar.cache.clear();
                                self.grammar.generation += 1;
                                self.save_library();
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Spelling language:");
                egui::ComboBox::from_id_salt("proof language")
                    .selected_text(proof_language_label(&self.grammar.language))
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for (tag, label) in PROOF_LANGUAGES {
                            let picked = proof_language_tag(&self.grammar.language) == tag;
                            if ui.selectable_label(picked, label).clicked() && !picked {
                                self.grammar.language = tag.to_string();
                                // Cached issues came from the old language.
                                self.grammar.cache.clear();
                                self.grammar.generation += 1;
                                self.save_library();
                            }
                        }
                    });
            });
            // A language other than English needs its Hunspell dictionary;
            // say so instead of leaving the page silently unmarked.
            if proof_language_tag(&self.grammar.language) != "en" {
                if let Some(name) =
                    craft_proof::missing_dictionary(Some(&self.grammar.language))
                {
                    ui.label(
                        RichText::new(format!(
                            "No {name} dictionary installed. Add a Hunspell .aff/.dic pair where craft-proof looks (your Hunspell or LibreOffice dictionaries folder)."
                        ))
                        .small()
                        .color(self.theme.text_dim()),
                    );
                }
            }
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Dictionary: {} word{}",
                    self.grammar.dict_adds.len(),
                    if self.grammar.dict_adds.len() == 1 { "" } else { "s" }
                ));
            });
            if !self.grammar.dict_adds.is_empty() {
                let mut remove_word: Option<String> = None;
                egui::ScrollArea::vertical()
                    .max_height(90.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for w in self.grammar.dict_adds.iter() {
                            ui.horizontal(|ui| {
                                ui.label(w);
                                if ui.small_button("×").on_hover_text(format!("Remove “{w}” from the dictionary")).clicked() {
                                    remove_word = Some(w.clone());
                                }
                            });
                        }
                    });
                if let Some(w) = remove_word {
                    self.grammar.dict_adds.remove(&w);
                    self.grammar.dict_removes.insert(w);
                    self.grammar.cache.clear();
                    self.grammar.generation += 1;
                    self.save_library();
                    self.status = "Removed from dictionary".to_string();
                }
            }
                            }
                            SettingsTab::Sync => {
            // Each sync backend gets its own card so the two
            // sections and their actions stay visually distinct.
            #[cfg(target_arch = "wasm32")]
            ui.label(
                RichText::new(
                    "Sync isn't available in the browser build: your library stays in this browser. Use the desktop app for iCloud and Google Drive sync.",
                )
                .small()
                .color(self.theme.text_dim()),
            );
            #[cfg(target_arch = "wasm32")]
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(420.0);
            // iCloud sync for the iCloud section (Documents stays local).

            let using_drive = Self::icloud_drive_dir().is_some();
            let on_drive = Self::icloud_store_dir(self.icloud_dir.as_deref())
                .map(|d| Some(d) == Self::icloud_drive_dir().map(|dd| dd.join("Ariadne")))
                .unwrap_or(false);
            ui.label(
                RichText::new(if on_drive {
                    "iCloud section syncs via iCloud Drive."
                } else if using_drive {
                    "iCloud section is on this Mac only."
                } else {
                    "iCloud Drive is off; iCloud section is on this Mac only."
                })
                .small()
                .color(self.theme.text_dim()),
            );
            ui.horizontal(|ui| {
                if !on_drive && using_drive
                    && ui.button("Move iCloud section to iCloud Drive").clicked() {
                        do_move_icloud = true;
                    }
                if on_drive
                    && ui.button("Move iCloud section back to this Mac").clicked() {
                        do_unmove_icloud = true;
                    }
                let conflicts = self.conflict_pairs().len();
                if conflicts > 0 {
                    let label = if conflicts == 1 {
                        "Review 1 sync conflict".to_string()
                    } else {
                        format!("Review {conflicts} sync conflicts")
                    };
                    if ui.button(label).clicked() {
                        do_review_conflicts = true;
                    }
                }
            });
            });
            ui.add_space(8.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(420.0);
            // Google Drive sync for the Google Drive section. Auth is
            // OAuth in the browser; tokens stay in the OS keychain.
            ui.label(
                RichText::new("Google Drive")
                    .size(16.0)
                    .color(self.theme.text_dim()),
            );
            let gdrive_status = match self.gdrive.mode {
                GdriveMode::Disabled => {
                    "Google Drive is not configured in this build.".to_string()
                }
                GdriveMode::SigningIn => {
                    "Waiting for the browser sign-in to complete…".to_string()
                }
                GdriveMode::SignedIn => {
                    let when = self
                        .gdrive
                        .last_synced
                        .and_then(|t| {
                            t.elapsed().ok().map(|d| {
                                if d.as_secs() < 60 {
                                    "just now".to_string()
                                } else {
                                    format!("{}m ago", d.as_secs() / 60)
                                }
                            })
                        })
                        .unwrap_or_else(|| "never".to_string());
                    if self.gdrive.email.is_empty() {
                        format!("Google Drive section syncs (last sync {when}).")
                    } else {
                        format!(
                            "Google Drive section syncs as {} (last sync {when}).",
                            self.gdrive.email
                        )
                    }
                }
                GdriveMode::SignedOut => {
                    "Google Drive section is on this Mac only.".to_string()
                }
            };
            ui.label(
                RichText::new(gdrive_status)
                    .small()
                    .color(self.theme.text_dim()),
            );
            ui.horizontal(|ui| {
                match self.gdrive.mode {
                    GdriveMode::SignedOut => {
                        if ui.button("Connect Google Drive").clicked() {
                            do_gdrive_connect = true;
                        }
                    }
                    GdriveMode::SignedIn | GdriveMode::SigningIn => {
                        if ui.button("Disconnect Google Drive").clicked() {
                            do_gdrive_disconnect = true;
                        }
                    }
                    GdriveMode::Disabled => {}
                }
            });
            });
        }
                            SettingsTab::Updates => {
            // In-app updates: check GitHub Releases, download the
            // installer for this OS. The app never replaces itself.
            // Browser build: the site serves the latest build; nothing to check.
            #[cfg(target_arch = "wasm32")]
            ui.label(
                RichText::new(
                    "The browser build updates itself: reloading the page loads the latest version.",
                )
                .small()
                .color(self.theme.text_dim()),
            );
            let mut do_check_updates = false;
            let mut do_open_download: Option<String> = None;

            ui.label(match option_env!("ARIADNE_GIT_HASH") {
                Some(hash) if !hash.is_empty() => {
                    format!("Ariadne {} · build {hash}", update::current_version())
                }
                _ => format!("Ariadne {}", update::current_version()),
            });
            match &self.update_state.status {
                UpdateStatus::Idle => {
                    ui.label(
                        RichText::new("Never checked for updates in this session.")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                }
                UpdateStatus::Checking => {
                    ui.label(
                        RichText::new("Checking for updates…")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    ui.spinner();
                }
                UpdateStatus::UpToDate => {
                    ui.label(
                        RichText::new("You are on the latest version.")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                }
                UpdateStatus::Available { info } => {
                    let title = if info.name.is_empty() {
                        info.tag.clone()
                    } else {
                        info.name.clone()
                    };
                    ui.label(RichText::new(format!("{title} is available")).strong());
                    if !info.notes.is_empty() {
                        let excerpt: String = info.notes.chars().take(500).collect();
                        let more = if info.notes.chars().count() > 500 { "…" } else { "" };
                        ui.label(
                            RichText::new(format!("{excerpt}{more}"))
                                .small()
                                .color(self.theme.text_dim()),
                        );
                    }
                    if ui.button("Download update").clicked() {
                        do_open_download = Some(info.download_url.clone());
                    }
                }
                UpdateStatus::Failed(msg) => {
                    ui.label(
                        RichText::new(format!("Last check failed: {msg}"))
                            .small()
                            .color(self.theme.text_dim()),
                    );
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Check for updates").clicked() {
                    do_check_updates = true;
                }
            });
            let mut auto = self.update_state.prefs.auto_check;
            if ui.checkbox(&mut auto, "Check for updates automatically").changed() {
                self.update_state.prefs.auto_check = auto;
                update::save_prefs(Self::library_dir(), &self.update_state.prefs);
            }
            if do_check_updates {
                // Deferred: the borrow of `self.update_state.status`
                // above ends before the check mutates it.
                self.update_check_now();
                self.status = "Checking for updates…".to_string();
            }
            if let Some(url) = do_open_download {
                // Browser build: open the release page in a new tab.
                #[cfg(target_arch = "wasm32")]
                {
                    crate::web::open_new_tab(&url);
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    gdrive::open_url(&url);
                }
                self.status = "Opening the download in your browser…".to_string();
            }
        }
        }
        });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if narrow
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Cancel").size(10.5),
                                    )
                                    .min_size(Vec2::new(90.0, 26.0)),
                                )
                                .clicked()
                        {
                            close = true;
                        }
                        ui.label(
                            RichText::new("Changes save automatically")
                                .size(10.0)
                                .color(self.theme.text_faint()),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Done")
                                                .size(11.0)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(self.theme.accent())
                                        .min_size(Vec2::new(80.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    close = true;
                                }
                            },
                        );
                    });
                });
            });
            self.modal_bar_finish(ui, "Settings", &mut close);
        });
        if !open || close {
            self.settings_open = false;
            return;
        }
        if let Some(theme) = apply_theme {
            if theme != self.app_theme || self.active_custom.is_some() {
                self.app_theme = theme;
                // A built-in pick wins over any custom.
                self.active_custom = None;
                self.save_library();
            }
        }
        if let Some(id) = apply_custom {
            if self.active_custom.as_deref() != Some(id.as_str()) {
                self.active_custom = Some(id);
                let saved = self.save_custom_themes();
                self.status = if saved {
                    "Custom theme applied".to_string()
                } else {
                    "Custom theme applied for this session only: could not write themes.json"
                        .to_string()
                };
            }
        }
        if let Some(which) = open_theme_editor {
            self.open_theme_editor(which);
        }
        if let Some(id) = delete_custom {
            self.delete_custom_theme(&id);
        }
        if let Some(id) = duplicate_custom {
            self.duplicate_custom_theme(&id);
        }
        if let Some(id) = export_custom {
            self.export_custom_theme(&id);
        }
        if do_import_custom {
            self.import_custom_theme();
        }
        if let Some(family) = apply_family {
            if family != self.editor_font_family {
                self.editor_font_family = family;
                // The loader picks the new bytes up next frame; a stale
                // custom font falls back to built-in until then.
                self.loaded_editor_font = None;
                self.save_library();
            }
        }
        if do_move_icloud {
            if let Some(drive) = Self::icloud_drive_dir() {
                let dest = drive.join("Ariadne");
                if Some(dest.clone()) != Self::icloud_store_dir(self.icloud_dir.as_deref()) {
                    self.move_icloud_store(dest);
                } else {
                    self.status = "Already using iCloud Drive".to_string();
                }
            } else {
                self.status = "iCloud Drive is not available on this Mac".to_string();
            }
        }
        if do_unmove_icloud {
            if let Some(local) = Self::library_dir() {
                let dest = local.join("icloud");
                if Some(dest.clone()) != Self::icloud_store_dir(self.icloud_dir.as_deref()) {
                    self.move_icloud_store(dest);
                } else {
                    self.status = "Already stored on this Mac".to_string();
                }
            }
        }
        if do_review_conflicts {
            self.show_conflicts = true;
        }
        if do_gdrive_disconnect {
            gdrive::KeyringTokenStore.clear();
            self.gdrive.mode = GdriveMode::SignedOut;
            self.gdrive.email.clear();
            self.gdrive.busy = false;
            self.gdrive.pending_push = false;
            self.status = "Disconnected Google Drive".to_string();
        }
        if do_gdrive_connect {
            if !Self::gdrive_configured() {
                self.status = "Google Drive is not configured in this build".to_string();
            } else {
                self.ensure_gdrive_worker();
                self.gdrive.mode = GdriveMode::SigningIn;
                if self.gdrive_send(gdrive::DriveJob::Login) {
                    self.status = "Opening the browser to sign in…".to_string();
                } else {
                    self.gdrive.mode = GdriveMode::SignedOut;
                    self.status = "Google Drive sync is busy; try again in a moment".to_string();
                }
            }
        }
    }

    /// Sync-conflict review: each pair shows the surviving sheet and its
    /// conflict copy with their timestamps. Keeping either side deletes the
    /// other (tombstoned, so the choice propagates); keeping both unlinks
    /// them into independent sheets.
    pub(crate) fn show_conflicts_popup(&mut self, ctx: &egui::Context) {
        if !self.show_conflicts {
            return;
        }
        let mut open = true;
        let mut resolve: Vec<(usize, usize, Option<bool>)> = Vec::new();
        let mut resolve_all_keep = false;
        egui::Window::new("Sync conflicts")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_min_width(360.0);
            ui.label(
                RichText::new(
                    "The same sheet changed on two devices. Pick which version to keep per conflict, or keep both as separate sheets.",
                )
                .small()
                .color(self.theme.text_dim()),
            );
            ui.add_space(6.0);
            for (wi, ci) in self.conflict_pairs() {
                let (wtitle, wtime) = self.sheets.get(wi).map(|s| {
                    (
                        Self::inferred_title(&s.content),
                        s.modified
                            .duration_since(SystemTime::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                    )
                }).unwrap_or_else(|| ("(missing)".to_string(), 0));
                let ctime = self.sheets.get(ci).and_then(|s| {
                    s.modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).ok()
                }).unwrap_or(0);
                ui.group(|ui| {
                    ui.label(RichText::new(format!("“{wtitle}”")).strong());
                    ui.label(
                        RichText::new(format!(
                            "Current (saved {wtime}) vs copy (saved {ctime})"
                        ))
                        .small()
                        .color(self.theme.text_dim()),
                    );
                    ui.horizontal(|ui| {
                        if ui.small_button("Keep current").clicked() {
                            resolve.push((wi, ci, Some(true)));
                        }
                        if ui.small_button("Keep copy").clicked() {
                            resolve.push((wi, ci, Some(false)));
                        }
                        if ui.small_button("Keep both").clicked() {
                            resolve.push((wi, ci, None));
                        }
                    });
                });
            }
            ui.add_space(4.0);
            if ui.button("Resolve all: keep current versions").clicked() {
                resolve_all_keep = true;
            }
        });
        if !open {
            self.show_conflicts = false;
            return;
        }
        if resolve_all_keep {
            for (wi, ci) in self.conflict_pairs() {
                resolve.push((wi, ci, Some(true)));
            }
        }
        // Apply deepest-first so indices stay valid as sheets are removed.
        resolve.sort_by_key(|b| std::cmp::Reverse(b.1));
        for (wi, ci, action) in resolve {
            self.resolve_conflict(wi, ci, action);
        }
    }

    /// Export popover: style list and format grid, style/file management,
    /// and Preview / Save / Share actions. Opened from the toolbar.
    /// One row in the Settings preference rail.
    pub(crate) fn settings_nav_row(
        &self,
        ui: &mut egui::Ui,
        tab: SettingsTab,
        active: bool,
    ) -> bool {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
        if active {
            ui.painter()
                .rect_filled(rect, 8.0, self.theme.accent_soft());
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, self.theme.card_hover());
        }
        let icon =
            egui::Rect::from_min_size(rect.left_top() + Vec2::new(8.0, 13.0), Vec2::splat(8.0));
        ui.painter().rect_filled(
            icon,
            2.0,
            if active {
                self.theme.accent()
            } else {
                self.theme.text_faint()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 28.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            tab.title(),
            FontId::proportional(13.0),
            if active {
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

    /// Shared shell frame for the Settings and Export modals.
    pub(crate) fn modal_frame(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.theme.bg_app())
            .corner_radius(16.0)
            .stroke(egui::Stroke::new(1.0, self.theme.bg_sheets_header()))
            .shadow(egui::epaint::Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(70),
            })
    }

    /// Custom title bar: window dots, title, and close button.
    pub(crate) fn modal_top_bar(
        &self,
        ui: &mut egui::Ui,
        _title: &str,
        _close: &mut bool,
        _width: f32,
    ) {
        ui.add_space(40.0);
    }

    /// Paint the title bar across the dialog's final width. Run at the end of
    /// the body, when the auto-sized window's real width is known.
    pub(crate) fn modal_bar_finish(&self, ui: &mut egui::Ui, title: &str, close: &mut bool) {
        let top = ui.max_rect().top();
        let right = ui.min_rect().right().max(ui.max_rect().right());
        let rect = egui::Rect::from_min_max(
            egui::pos2(ui.max_rect().left(), top),
            egui::pos2(right, top + 40.0),
        );
        ui.painter().rect_filled(rect, 0.0, self.theme.bg_panel());
        ui.painter().text(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            FontId::proportional(14.0),
            self.theme.text_bright(),
        );
        let close_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 24.0, rect.center().y),
            egui::vec2(28.0, 28.0),
        );
        let resp = ui.interact(
            close_rect,
            ui.scope_id().with("modal-close"),
            egui::Sense::click(),
        );
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            icon::X,
            FontId::proportional(14.0),
            if resp.hovered() {
                self.theme.text_bright()
            } else {
                self.theme.text_faint()
            },
        );
        if resp.clicked() {
            *close = true;
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(1.0, self.theme.bg_sheets_header()),
        );
    }
}
