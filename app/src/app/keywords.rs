//! Keywords.

use egui::{Color32, RichText, ScrollArea, Vec2};

use crate::icons as icon;
use crate::ui::color::readable_group_color;
use crate::{SystemTime, WritingApp, GROUP_COLORS};

impl WritingApp {
    /// Library-wide keyword occurrence counts, keyed by lowercased text.
    pub(crate) fn keyword_counts(&self) -> std::collections::BTreeMap<String, usize> {
        let mut counts = std::collections::BTreeMap::new();
        for sheet in &self.sheets {
            for keyword in &sheet.keywords {
                *counts.entry(keyword.to_lowercase()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// Replace (or delete, when `to` is `None`) one keyword across every
    /// sheet. Returns how many sheets changed.
    pub(crate) fn replace_keyword_in_sheets(&mut self, from: &str, to: Option<&str>) -> usize {
        let from = from.trim().to_lowercase();
        let to = to
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty() && t != &from);
        let now = SystemTime::now();
        let mut changed_sheets = 0;
        for sheet in &mut self.sheets {
            let mut changed = false;
            let mut out: Vec<String> = Vec::new();
            for keyword in std::mem::take(&mut sheet.keywords) {
                if keyword.eq_ignore_ascii_case(&from) {
                    changed = true;
                    if let Some(target) = &to {
                        if !out.iter().any(|k| k.eq_ignore_ascii_case(target)) {
                            out.push(target.clone());
                        }
                    }
                } else if !out.iter().any(|k| k.eq_ignore_ascii_case(&keyword)) {
                    out.push(keyword);
                }
            }
            sheet.keywords = out;
            if changed {
                sheet.modified = now;
                changed_sheets += 1;
            }
        }
        changed_sheets
    }

    pub(crate) fn rename_keyword(&mut self, from: &str, to: &str) {
        let from = from.trim().to_lowercase();
        let to = to.trim().to_lowercase();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&from, Some(&to));
        // Keep the target's existing color/favorite when both exist.
        if let Some(mut style) = self.keyword_styles.remove(&from) {
            style.modified = SystemTime::now();
            self.keyword_styles.entry(to.clone()).or_insert(style);
        }
        self.status = format!(
            "Renamed keyword to “{to}” in {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    pub(crate) fn merge_keyword(&mut self, from: &str, into: &str) {
        let from = from.trim().to_lowercase();
        let into = into.trim().to_lowercase();
        if from.is_empty() || into.is_empty() || from == into {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&from, Some(&into));
        self.keyword_styles.remove(&from);
        self.status = format!(
            "Merged “{from}” into “{into}” across {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    pub(crate) fn delete_keyword(&mut self, keyword: &str) {
        let keyword = keyword.trim().to_lowercase();
        if keyword.is_empty() {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&keyword, None);
        self.keyword_styles.remove(&keyword);
        self.status = format!(
            "Deleted keyword from {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    pub(crate) fn set_keyword_color(&mut self, keyword: &str, color: Option<String>) {
        let keyword = keyword.trim().to_lowercase();
        let style = self.keyword_styles.entry(keyword).or_default();
        style.color = color;
        style.modified = SystemTime::now();
        self.save_library();
    }

    pub(crate) fn toggle_keyword_favorite(&mut self, keyword: &str) {
        let keyword = keyword.trim().to_lowercase();
        let entry = self.keyword_styles.entry(keyword).or_default();
        entry.favorite = !entry.favorite;
        entry.modified = SystemTime::now();
        self.save_library();
    }

    /// Library-wide keyword manager: rename, merge, delete, color, favorite,
    /// and filter. Works on every sheet at once, so tags stay consistent.
    pub(crate) fn show_keyword_manager(&mut self, ctx: &egui::Context) {
        if !self.keywords_open {
            return;
        }
        enum KeywordAction {
            Color(String, Option<String>),
            Favorite(String),
            Rename(String, String),
            Merge(String, String),
            Delete(String),
        }
        let counts = self.keyword_counts();
        let mut open = true;
        let mut action: Option<KeywordAction> = None;
        let filter_id = egui::Id::unique("keyword-manager-filter");
        let edit_id = egui::Id::unique("keyword-manager-edit");
        let edit_draft_id = egui::Id::unique("keyword-manager-edit-draft");
        let merge_id = egui::Id::unique("keyword-manager-merge");
        let merge_draft_id = egui::Id::unique("keyword-manager-merge-draft");
        egui::Window::new("Keywords")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(560.0, 520.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                let mut filter = ui.data(|d| d.get_temp::<String>(filter_id).unwrap_or_default());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("All keywords in this library")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut filter)
                                .hint_text("Filter")
                                .desired_width(140.0),
                        );
                    });
                });
                ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
                ui.separator();
                if counts.is_empty() {
                    ui.label(
                        RichText::new("No keywords yet. Add them from a sheet's Overview.")
                            .small()
                            .color(self.theme.text_faint()),
                    );
                    return;
                }
                let needle = filter.trim().to_lowercase();
                let mut rows: Vec<(String, usize)> = counts
                    .into_iter()
                    .filter(|(k, _)| needle.is_empty() || k.contains(&needle))
                    .collect();
                rows.sort_by(|a, b| {
                    let fav_a = self
                        .keyword_styles
                        .get(&a.0)
                        .map(|s| s.favorite)
                        .unwrap_or(false);
                    let fav_b = self
                        .keyword_styles
                        .get(&b.0)
                        .map(|s| s.favorite)
                        .unwrap_or(false);
                    fav_b.cmp(&fav_a).then_with(|| a.0.cmp(&b.0))
                });
                ui.label(
                    RichText::new(format!("{} keywords", rows.len()))
                        .small()
                        .color(self.theme.text_faint()),
                );
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (keyword, count) in rows {
                            let style = self
                                .keyword_styles
                                .get(&keyword)
                                .cloned()
                                .unwrap_or_default();
                            let color = style
                                .color
                                .as_deref()
                                .and_then(Self::present_color_from_hex)
                                .unwrap_or(self.theme.accent());
                            let editing = ui.data(|d| {
                                d.get_temp::<Option<String>>(edit_id).flatten().as_deref()
                                    == Some(keyword.as_str())
                            });
                            let merging = ui.data(|d| {
                                d.get_temp::<Option<String>>(merge_id).flatten().as_deref()
                                    == Some(keyword.as_str())
                            });
                            egui::Frame::new()
                                .fill(self.theme.bg_sheets())
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .outer_margin(egui::Margin::symmetric(2, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.menu_button(
                                            RichText::new(icon::CIRCLE).size(16.0).color(color),
                                            |ui| {
                                                if ui.button("No color").clicked() {
                                                    action = Some(KeywordAction::Color(
                                                        keyword.clone(),
                                                        None,
                                                    ));
                                                    ui.close();
                                                }
                                                for (hex, label) in GROUP_COLORS {
                                                    let c = Self::present_color_from_hex(hex)
                                                        .unwrap_or(Color32::GRAY);
                                                    if ui
                                                        .button(
                                                            RichText::new(format!(
                                                                "{}  {label}",
                                                                icon::CIRCLE
                                                            ))
                                                            .color(readable_group_color(
                                                                c,
                                                                self.theme.bg_sheets(),
                                                            )),
                                                        )
                                                        .clicked()
                                                    {
                                                        action = Some(KeywordAction::Color(
                                                            keyword.clone(),
                                                            Some(hex.to_string()),
                                                        ));
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::STAR).size(13.0).color(
                                                        if style.favorite {
                                                            self.theme.accent()
                                                        } else {
                                                            self.theme.text_faint()
                                                        },
                                                    ),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(if style.favorite {
                                                "Remove from favorites"
                                            } else {
                                                "Favorite keyword"
                                            })
                                            .clicked()
                                        {
                                            action = Some(KeywordAction::Favorite(keyword.clone()));
                                        }
                                        ui.label(RichText::new(&keyword).size(12.5).color(
                                            if style.favorite {
                                                self.theme.text_bright()
                                            } else {
                                                self.theme.text_main()
                                            },
                                        ));
                                        ui.label(
                                            RichText::new(format!("{count}"))
                                                .size(9.5)
                                                .color(self.theme.text_faint()),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Delete").clicked() {
                                                    action = Some(KeywordAction::Delete(
                                                        keyword.clone(),
                                                    ));
                                                }
                                                if ui.small_button("Merge…").clicked() {
                                                    ui.data_mut(|d| {
                                                        d.insert_temp(
                                                            merge_id,
                                                            Some(keyword.clone()),
                                                        );
                                                        d.insert_temp(
                                                            merge_draft_id,
                                                            String::new(),
                                                        );
                                                    });
                                                }
                                                if ui.small_button("Rename").clicked() {
                                                    ui.data_mut(|d| {
                                                        d.insert_temp(
                                                            edit_id,
                                                            Some(keyword.clone()),
                                                        );
                                                        d.insert_temp(
                                                            edit_draft_id,
                                                            keyword.clone(),
                                                        );
                                                    });
                                                }
                                            },
                                        );
                                    });
                                    if editing {
                                        let mut draft = ui.data(|d| {
                                            d.get_temp::<String>(edit_draft_id).unwrap_or_default()
                                        });
                                        ui.horizontal(|ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut draft)
                                                    .hint_text("New keyword")
                                                    .desired_width(160.0),
                                            );
                                            let enter = resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui.small_button("Save").clicked() || enter {
                                                action = Some(KeywordAction::Rename(
                                                    keyword.clone(),
                                                    draft.clone(),
                                                ));
                                                ui.data_mut(|d| {
                                                    d.insert_temp(edit_id, Option::<String>::None)
                                                });
                                            }
                                            if ui.small_button("Cancel").clicked() {
                                                ui.data_mut(|d| {
                                                    d.insert_temp(edit_id, Option::<String>::None)
                                                });
                                            }
                                        });
                                        ui.data_mut(|d| d.insert_temp(edit_draft_id, draft));
                                    }
                                    if merging {
                                        let mut draft = ui.data(|d| {
                                            d.get_temp::<String>(merge_draft_id).unwrap_or_default()
                                        });
                                        ui.horizontal(|ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut draft)
                                                    .hint_text("Merge into…")
                                                    .desired_width(160.0),
                                            );
                                            let enter = resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui.small_button("Merge").clicked() || enter {
                                                action = Some(KeywordAction::Merge(
                                                    keyword.clone(),
                                                    draft.clone(),
                                                ));
                                                ui.data_mut(|d| {
                                                    d.insert_temp(merge_id, Option::<String>::None)
                                                });
                                            }
                                            if ui.small_button("Cancel").clicked() {
                                                ui.data_mut(|d| {
                                                    d.insert_temp(merge_id, Option::<String>::None)
                                                });
                                            }
                                        });
                                        ui.data_mut(|d| d.insert_temp(merge_draft_id, draft));
                                    }
                                });
                        }
                    });
            });
        if let Some(action) = action {
            match action {
                KeywordAction::Color(keyword, color) => self.set_keyword_color(&keyword, color),
                KeywordAction::Favorite(keyword) => self.toggle_keyword_favorite(&keyword),
                KeywordAction::Rename(from, to) => self.rename_keyword(&from, &to),
                KeywordAction::Merge(from, into) => self.merge_keyword(&from, &into),
                KeywordAction::Delete(keyword) => self.delete_keyword(&keyword),
            }
        }
        if !open {
            self.keywords_open = false;
        }
    }
}
