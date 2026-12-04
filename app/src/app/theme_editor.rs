//! Theme Editor.

use egui::{FontId, Vec2};

use crate::{custom_theme, AppTheme, PendingDialog, ThemeEditorState, WritingApp};

impl WritingApp {
    /// Settings window: app theme plus the editor font family and size.
    /// Everything applies live and is remembered across restarts.
    /// One theme picker grid. Returns the clicked theme, if any; the
    /// caller applies it through the deferred `apply_theme` slot.
    pub(crate) fn theme_grid(
        &self,
        ui: &mut egui::Ui,
        id: &str,
        themes: &[AppTheme],
    ) -> Option<AppTheme> {
        let mut picked = None;
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                for theme in themes {
                    let selected = self.app_theme == *theme && self.active_custom.is_none();
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(128.0, 52.0), egui::Sense::click());
                    let palette = theme.palette();
                    ui.painter().rect(
                        rect,
                        9.0,
                        palette.bg_app,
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
                    let preview = egui::Rect::from_min_size(
                        rect.left_top() + Vec2::new(10.0, 8.0),
                        Vec2::new(108.0, 18.0),
                    );
                    ui.painter().rect_filled(preview, 5.0, palette.bg_panel);
                    let line = egui::Rect::from_min_size(
                        preview.left_top() + Vec2::new(10.0, 8.0),
                        Vec2::new(54.0, 4.0),
                    );
                    ui.painter().rect_filled(line, 2.0, palette.text_dim);
                    ui.painter().text(
                        egui::pos2(rect.left() + 10.0, rect.top() + 32.0),
                        egui::Align2::LEFT_TOP,
                        theme.title(),
                        FontId::proportional(10.5),
                        palette.text_bright,
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, theme.title())
                    });
                    if resp
                        .on_hover_text(format!("{} theme", theme.title()))
                        .clicked()
                    {
                        picked = Some(*theme);
                    }
                }
            });
        });
        picked
    }

    /// Unused theme name based on `base`, ignoring `except_id` (so saving
    /// without renaming keeps its name).
    pub(crate) fn unused_custom_name(&self, base: &str, except_id: Option<&str>) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Untitled" } else { base };
        let taken: Vec<&str> = self
            .custom_themes
            .iter()
            .filter(|t| Some(t.id.as_str()) != except_id)
            .map(|t| t.name.as_str())
            .collect();
        if !taken.contains(&base) {
            return base.to_string();
        }
        let mut n = 2;
        loop {
            let candidate = format!("{base} {n}");
            if !taken.iter().any(|t| *t == candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Open the theme editor: seeded from the current look for a new
    /// theme, or from the stored theme being edited. The draft
    /// live-previews until saved or cancelled.
    pub(crate) fn open_theme_editor(&mut self, which: Option<String>) {
        let (id, name, keys) = match which {
            Some(id) => match self.custom_themes.iter().find(|t| t.id == id) {
                Some(t) => (Some(t.id.clone()), t.name.clone(), t.keys),
                None => {
                    self.status = "That theme is gone".to_string();
                    return;
                }
            },
            None => {
                let keys = match self
                    .active_custom
                    .as_ref()
                    .and_then(|aid| self.custom_themes.iter().find(|t| &t.id == aid))
                {
                    Some(t) => t.keys,
                    None => self.app_theme.custom_keys(),
                };
                (None, self.unused_custom_name("My theme", None), keys)
            }
        };
        self.theme_draft = Some(keys);
        self.theme_editor = Some(ThemeEditorState { id, name, keys });
    }

    /// Commit the editor draft: update in place or create, then activate.
    pub(crate) fn save_theme_editor(&mut self) {
        let Some(ed) = self.theme_editor.take() else {
            return;
        };
        if ed.name.trim().is_empty() {
            self.theme_editor = Some(ed);
            self.status = "Give the theme a name first".to_string();
            return;
        }
        let id = match ed.id {
            Some(id) => {
                let name = self.unused_custom_name(&ed.name, Some(&id));
                if let Some(t) = self.custom_themes.iter_mut().find(|t| t.id == id) {
                    t.name = name;
                    t.keys = ed.keys;
                }
                id
            }
            None => {
                let name = self.unused_custom_name(&ed.name, None);
                let t = custom_theme::CustomTheme::new(name, ed.keys);
                let id = t.id.clone();
                self.custom_themes.push(t);
                id
            }
        };
        self.active_custom = Some(id);
        self.theme_draft = None;
        let saved = self.save_custom_themes();
        self.status = if saved {
            "Theme saved".to_string()
        } else {
            "Theme saved for this session only: could not write themes.json".to_string()
        };
    }

    /// Delete a custom theme, falling back to the built-in when active.
    pub(crate) fn delete_custom_theme(&mut self, id: &str) {
        let before = self.custom_themes.len();
        self.custom_themes.retain(|t| t.id != id);
        if self.custom_themes.len() == before {
            return;
        }
        if self.active_custom.as_deref() == Some(id) {
            self.active_custom = None;
        }
        if self.theme_editor.as_ref().and_then(|e| e.id.as_deref()) == Some(id) {
            self.theme_editor = None;
            self.theme_draft = None;
        }
        let saved = self.save_custom_themes();
        self.status = if saved {
            "Theme deleted".to_string()
        } else {
            "Theme deleted for this session only: could not write themes.json".to_string()
        };
    }

    /// Duplicate a custom theme under a fresh name (not activated).
    pub(crate) fn duplicate_custom_theme(&mut self, id: &str) {
        let Some(src) = self.custom_themes.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let name = self.unused_custom_name(&format!("{} copy", src.name), None);
        self.custom_themes
            .push(custom_theme::CustomTheme::new(name.clone(), src.keys));
        let saved = self.save_custom_themes();
        self.status = if saved {
            format!("Duplicated as {name}")
        } else {
            format!("Duplicated as {name} for this session only: could not write themes.json")
        };
    }

    /// Write a custom theme to a `.json` file.
    pub(crate) fn export_custom_theme(&mut self, id: &str) {
        let Some(t) = self.custom_themes.iter().find(|t| t.id == id) else {
            return;
        };
        #[cfg(feature = "dialogs")]
        {
            let filename = format!("{}.json", Self::sanitize_style_name(&t.name));
            let name = t.name.clone();
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter("JSON theme", &["json"]),
                PendingDialog::SaveTheme {
                    json: custom_theme::export_json(t),
                    name,
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            // Browser build: no save dialog exists, so hand the theme to
            // the browser as a download.
            #[cfg(target_arch = "wasm32")]
            {
                let filename = format!("{}.json", Self::sanitize_style_name(&t.name));
                if crate::web::download(
                    &filename,
                    custom_theme::export_json(t).as_bytes(),
                    "application/json",
                ) {
                    self.status = format!("Downloaded {}", t.name);
                } else {
                    self.status = "Export failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = id;
                self.status = "Exporting a theme needs the dialogs feature".to_string();
            }
        }
    }

    /// Read a `.json` theme file, validate it, and activate the result.
    pub(crate) fn import_custom_theme(&mut self) {
        #[cfg(feature = "dialogs")]
        self.dialogs.ask(
            craft_dialogs::FileDialog::open().filter("JSON theme", &["json"]),
            PendingDialog::ImportTheme,
        );
        #[cfg(not(feature = "dialogs"))]
        {
            self.status = "Importing a theme needs the dialogs feature".to_string();
        }
    }

    /// Theme builder window: name, base seed, and the ten key colors.
    /// Edits land in the draft for live preview; closing without saving
    /// discards them.
    pub(crate) fn show_theme_editor(&mut self, ctx: &egui::Context) {
        if self.theme_editor.is_none() {
            return;
        }
        let mut open = true;
        let mut do_save = false;
        let mut do_cancel = false;
        let mut reseed: Option<AppTheme> = None;
        let (mut name, mut keys) = self
            .theme_editor
            .as_ref()
            .map(|e| (e.name.clone(), e.keys))
            .unwrap_or_default();
        egui::Window::new("Theme editor")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(430.0, 540.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(390.0);
                ui.style_mut().override_font_id = Some(egui::FontId::proportional(16.0));
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut name);
                });
                egui::ComboBox::from_id_salt("theme base")
                    .selected_text("Start from a built-in…")
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for theme in AppTheme::all() {
                            if ui.selectable_label(false, theme.title()).clicked() {
                                reseed = Some(theme);
                            }
                        }
                    });
                ui.separator();
                for (label, slot) in keys.entries() {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let mut c = custom_theme::rgb(*slot);
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            *slot = custom_theme::triple(c);
                        }
                        ui.monospace(custom_theme::to_hex(*slot));
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Save theme").clicked() {
                        do_save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_cancel = true;
                    }
                });
            });
        if !open || do_cancel {
            self.theme_editor = None;
            self.theme_draft = None;
            return;
        }
        if do_save {
            // Name travels through the editor state so empty-name
            // rejection can restore the draft.
            if let Some(ed) = self.theme_editor.as_mut() {
                ed.name = name;
                ed.keys = keys;
            }
            self.save_theme_editor();
            return;
        }
        let mut preview = false;
        if let Some(ed) = self.theme_editor.as_mut() {
            if ed.name != name {
                ed.name = name;
            }
            if ed.keys != keys {
                ed.keys = keys;
                preview = true;
            }
        }
        if let Some(base) = reseed {
            if let Some(ed) = self.theme_editor.as_mut() {
                ed.keys = base.custom_keys();
                preview = true;
            }
            self.status = format!("Seeded from {}", base.title());
        }
        if preview {
            self.theme_draft = self.theme_editor.as_ref().map(|e| e.keys);
        }
    }
}
