//! Dashboard.

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

use crate::icons as icon;
use crate::ui::color::readable_group_color;
use crate::{
    civil_from_days, format_created_date, grammar, parse_created_date, ResolvedTheme, SystemTime,
    WritingApp, UNIX_EPOCH,
};

impl WritingApp {
    /// True while the right-hand sheet dashboard is showing, regardless of
    /// which tab (overview, review, or history) is active.
    pub(crate) fn dashboard_open(&self) -> bool {
        self.goals_visible || self.grammar.style_visible || self.history_open
    }

    /// Close every dashboard tab.
    pub(crate) fn close_dashboard(&mut self) {
        self.goals_visible = false;
        self.grammar.style_visible = false;
        self.history_open = false;
        self.save_library();
    }

    /// Switch to the overview tab, seeding the goal field when the panel
    /// opens from a keyboard shortcut or palette command.
    pub(crate) fn open_dashboard_overview(&mut self) {
        self.goals_visible = true;
        self.grammar.style_visible = false;
        self.history_open = false;
        if self.goal_draft.trim().is_empty() && self.word_goal > 0 {
            self.goal_draft = self.word_goal.to_string();
        }
        self.save_library();
    }

    pub(crate) fn dashboard_section(ui: &mut egui::Ui, theme: ResolvedTheme, text: &str) {
        ui.label(
            RichText::new(text)
                .size(9.5)
                .strong()
                .color(theme.text_faint()),
        );
        ui.add_space(4.0);
    }

    pub(crate) fn dashboard_card(
        ui: &mut egui::Ui,
        theme: ResolvedTheme,
        add: impl FnOnce(&mut egui::Ui),
    ) {
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .outer_margin(egui::Margin {
                left: 0,
                right: 0,
                top: 3,
                bottom: 3,
            })
            .show(ui, add);
    }

    pub(crate) fn dashboard_stat(
        ui: &mut egui::Ui,
        theme: ResolvedTheme,
        label: &str,
        value: String,
    ) {
        ui.label(RichText::new(label).size(9.5).color(theme.text_faint()));
        ui.label(
            RichText::new(value)
                .size(12.0)
                .strong()
                .color(theme.text_bright()),
        );
    }

    /// The unified right sidebar: a header, three tabs, and the selected
    /// sheet's overview, review, or history.
    pub(crate) fn show_dashboard_sidebar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme;
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Sheet details")
                    .size(14.5)
                    .strong()
                    .color(theme.text_bright()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(icon::X).size(13.0).color(theme.text_faint()),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Close dashboard")
                    .clicked()
                {
                    close = true;
                }
            });
        });
        let sel = self.grammar_focused_sheet();
        if let Some(sel) = sel {
            if let Some(sheet) = self.sheets.get(sel) {
                let title = Self::inferred_title(&sheet.content);
                let group = sheet
                    .group
                    .and_then(|g| self.groups.get(g))
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| sheet.section.title().to_string());
                let at = sheet
                    .modified
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ui.label(
                    RichText::new(title)
                        .size(15.5)
                        .strong()
                        .color(theme.text_bright()),
                );
                ui.label(
                    RichText::new(format!(
                        "{group} · edited {}",
                        Self::snapshot_age(Self::now_secs(), at)
                    ))
                    .size(10.5)
                    .color(theme.text_faint()),
                );
            }
        }
        ui.add_space(7.0);
        ui.horizontal(|ui| {
            let tabs = [(0u8, "Overview"), (1u8, "Review"), (2u8, "History")];
            let width = ((ui.available_width() - 8.0) / 3.0).max(70.0);
            for (id, label) in tabs {
                let active = (id == 0 && self.goals_visible)
                    || (id == 1 && self.grammar.style_visible)
                    || (id == 2 && self.history_open);
                let response = ui.add_sized(
                    [width, 30.0],
                    egui::Button::new(RichText::new(label).size(10.5).color(if active {
                        theme.accent()
                    } else {
                        theme.text_dim()
                    }))
                    .frame(active)
                    .fill(if active {
                        theme.accent_soft()
                    } else {
                        Color32::TRANSPARENT
                    }),
                );
                if response.clicked() {
                    match id {
                        0 => self.open_dashboard_overview(),
                        1 => {
                            self.grammar.style_visible = true;
                            self.goals_visible = false;
                            self.history_open = false;
                            self.save_library();
                        }
                        _ => {
                            self.history_open = true;
                            self.goals_visible = false;
                            self.grammar.style_visible = false;
                            self.save_library();
                        }
                    }
                }
            }
        });
        ui.separator();
        if self.goals_visible {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.show_dashboard_overview(ui, sel);
                });
        } else if self.grammar.style_visible {
            self.show_style_sidebar(ui);
        } else if self.history_open {
            if let Some(sel) = sel {
                self.show_history_sidebar(ui, sel);
            }
        }
        if close {
            self.close_dashboard();
        }
    }

    /// Overview tab: writing goal, outline, sheet facts, review, history.
    pub(crate) fn show_dashboard_overview(&mut self, ui: &mut egui::Ui, sel: Option<usize>) {
        let theme = self.theme;
        let Some(sel) = sel else {
            ui.label(
                RichText::new("No sheet open.")
                    .small()
                    .color(theme.text_dim()),
            );
            return;
        };
        let sheet = match self.sheets.get(sel) {
            Some(sheet) => sheet,
            None => return,
        };
        let (words, chars) = self.sheet_metrics(sel);
        let media = sheet
            .content
            .lines()
            .filter(|line| Self::is_image_line(line.trim()))
            .count();
        let goal = self.word_goal;
        let selection_words = self.selection_words();

        Self::dashboard_section(ui, theme, "WRITING GOAL");
        Self::dashboard_card(ui, theme, |ui| {
            let progress = if goal == 0 {
                0.0
            } else {
                selection_words as f32 / goal as f32
            };
            ui.horizontal(|ui| {
                let label = if goal == 0 {
                    "—".to_string()
                } else {
                    format!("{:.0}%", (progress * 100.0).round())
                };
                let faint = theme.text_faint();
                let track = Color32::from_rgba_unmultiplied(
                    faint.r(),
                    faint.g(),
                    faint.b(),
                    if theme.dark { 80 } else { 45 },
                );
                Self::progress_ring(
                    ui,
                    58.0,
                    progress,
                    &label,
                    if goal == 0 { "" } else { "of goal" },
                    theme.accent(),
                    track,
                    theme.text_bright(),
                    theme.text_faint(),
                );
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    if goal == 0 {
                        ui.label(
                            RichText::new("No target yet")
                                .size(12.0)
                                .strong()
                                .color(theme.text_bright()),
                        );
                        ui.label(
                            RichText::new("Set a word target below.")
                                .size(10.0)
                                .color(theme.text_faint()),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("{selection_words} of {goal} words"))
                                .size(12.0)
                                .strong()
                                .color(theme.text_bright()),
                        );
                        let remaining = goal.saturating_sub(selection_words as u32);
                        ui.label(
                            RichText::new(if remaining == 0 {
                                "Goal reached".to_string()
                            } else {
                                format!("{remaining} to go")
                            })
                            .size(10.0)
                            .color(theme.text_faint()),
                        );
                        ui.add_space(3.0);
                        ui.add(
                            egui::ProgressBar::new(progress.clamp(0.0, 1.0))
                                .desired_width(150.0)
                                .desired_height(4.0),
                        );
                    }
                });
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Target").size(10.0).color(theme.text_faint()));
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut self.goal_draft)
                        .hint_text(if goal == 0 {
                            "e.g. 50000"
                        } else {
                            "New target"
                        })
                        .desired_width(74.0),
                )
                .on_hover_text("Word target for the current selection");
            let commit = ui.small_button("Set").clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if commit {
                self.commit_goal_draft();
            }
            if goal > 0
                && ui
                    .small_button("Clear")
                    .on_hover_text("Remove the word goal")
                    .clicked()
            {
                self.word_goal = 0;
                self.goal_draft.clear();
                self.save_library();
                self.status = "Writing goal cleared".to_string();
            }
        });
        // Daily goal: separate from the selection target above.
        let daily_today = self.today_daily_words();
        let daily_goal = self.daily_goal;
        let daily_draft_id = egui::Id::unique("dashboard-daily-goal-draft");
        let mut daily_draft = ui.data(|d| {
            d.get_temp::<String>(daily_draft_id).unwrap_or_else(|| {
                if daily_goal == 0 {
                    String::new()
                } else {
                    daily_goal.to_string()
                }
            })
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Daily").size(10.0).color(theme.text_faint()));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut daily_draft)
                    .hint_text("e.g. 500")
                    .desired_width(70.0),
            );
            let commit = ui.small_button("Set").clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if commit {
                if let Ok(n) = daily_draft.trim().parse::<u32>() {
                    self.daily_goal = n;
                    self.save_library();
                    self.status = if n == 0 {
                        "Daily goal cleared".to_string()
                    } else {
                        format!("Daily goal set: {n} words")
                    };
                } else {
                    self.status = "Enter a daily word count".to_string();
                }
            }
            if daily_goal > 0 && ui.small_button("Clear").clicked() {
                self.daily_goal = 0;
                daily_draft.clear();
                self.save_library();
                self.status = "Daily goal cleared".to_string();
            }
        });
        ui.data_mut(|d| d.insert_temp(daily_draft_id, daily_draft));
        if daily_goal > 0 {
            let progress = (daily_today as f32 / daily_goal as f32).clamp(0.0, 1.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_width(180.0)
                    .desired_height(4.0)
                    .text(RichText::new(format!("{daily_today} / {daily_goal} today")).size(9.0)),
            );
        } else {
            ui.label(
                RichText::new(format!("{daily_today} words today"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "DEADLINE");
        let days_left = self.deadline_days_left();
        let required = self.required_daily_words();
        let total_words = self.total_library_words();
        Self::dashboard_card(ui, theme, |ui| {
            match self.deadline {
                Some(at) => {
                    let date = format_created_date(at);
                    let when = match days_left {
                        Some(d) if d < 0 => format!("passed {} days ago", -d),
                        Some(0) => "due today".to_string(),
                        Some(1) => "1 day left".to_string(),
                        Some(d) => format!("{d} days left"),
                        None => String::new(),
                    };
                    ui.label(
                        RichText::new(format!("{date} · {when}"))
                            .size(11.5)
                            .color(theme.text_bright()),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("No deadline set")
                            .size(10.5)
                            .color(theme.text_faint()),
                    );
                }
            }
            if self.deadline_target > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} of {} words",
                        Self::thousands(total_words as usize),
                        Self::thousands(self.deadline_target as usize)
                    ))
                    .size(9.5)
                    .color(theme.text_faint()),
                );
            }
            if let Some(required) = required {
                ui.label(
                    RichText::new(format!("Need {required} words/day to finish"))
                        .size(9.5)
                        .color(if days_left.is_some_and(|d| d < 0) {
                            theme.grammar_issue()
                        } else {
                            theme.accent()
                        }),
                );
            }
        });
        let date_draft_id = egui::Id::unique("dashboard-deadline-date-draft");
        let target_draft_id = egui::Id::unique("dashboard-deadline-target-draft");
        let mut date_draft = ui.data(|d| {
            d.get_temp::<String>(date_draft_id)
                .unwrap_or_else(|| self.deadline.map(format_created_date).unwrap_or_default())
        });
        let mut target_draft = ui.data(|d| {
            d.get_temp::<String>(target_draft_id).unwrap_or_else(|| {
                if self.deadline_target == 0 {
                    String::new()
                } else {
                    self.deadline_target.to_string()
                }
            })
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Due").size(10.0).color(theme.text_faint()));
            ui.add(
                egui::TextEdit::singleline(&mut date_draft)
                    .hint_text("YYYY-MM-DD")
                    .desired_width(92.0),
            );
            ui.label(RichText::new("Target").size(10.0).color(theme.text_faint()));
            ui.add(
                egui::TextEdit::singleline(&mut target_draft)
                    .hint_text("80000")
                    .desired_width(62.0),
            );
            if ui.small_button("Set").clicked() {
                match parse_created_date(&date_draft) {
                    Some(at) => {
                        self.deadline = Some(at);
                        self.deadline_target = target_draft.trim().parse::<u32>().unwrap_or(0);
                        self.save_library();
                        self.status = format!(
                            "Deadline set: {} ({} words)",
                            format_created_date(at),
                            Self::thousands(self.deadline_target as usize)
                        );
                    }
                    None => self.status = "Enter a due date as YYYY-MM-DD".to_string(),
                }
            }
            if self.deadline.is_some() && ui.small_button("Clear").clicked() {
                self.deadline = None;
                self.deadline_target = 0;
                date_draft.clear();
                target_draft.clear();
                self.save_library();
                self.status = "Deadline cleared".to_string();
            }
        });
        ui.data_mut(|d| {
            d.insert_temp(date_draft_id, date_draft);
            d.insert_temp(target_draft_id, target_draft);
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "WRITING HISTORY");
        let today_day = Self::local_today_day();
        let series: Vec<(String, u64)> = (0..14)
            .rev()
            .map(|offset| {
                let (y, m, d) = civil_from_days(today_day - offset);
                let key = format!("{y:04}-{m:02}-{d:02}");
                let words = self.daily_words.get(&key).copied().unwrap_or(0);
                (key, words)
            })
            .collect();
        let max = series.iter().map(|(_, n)| *n).max().unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            if max == 0 {
                ui.label(
                    RichText::new("Write a little to start the chart.")
                        .size(10.0)
                        .color(theme.text_faint()),
                );
                return;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (key, words) in &series {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(12.0, 46.0), egui::Sense::hover());
                    let ratio = *words as f32 / max as f32;
                    let h = (ratio * rect.height()).max(if *words > 0 { 2.0 } else { 0.0 });
                    if h > 0.0 {
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - h),
                            rect.max,
                        );
                        ui.painter().rect_filled(bar, 2.0, theme.accent());
                    } else {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(rect.left(), rect.bottom() - 1.0),
                                rect.max,
                            ),
                            1.0,
                            theme.text_faint(),
                        );
                    }
                    resp.on_hover_text(format!("{key}: {words} words"));
                }
            });
            ui.label(
                RichText::new(format!(
                    "{} words today · peak {}",
                    series.last().map(|(_, n)| *n).unwrap_or(0),
                    Self::thousands(max as usize)
                ))
                .size(9.5)
                .color(theme.text_faint()),
            );
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "STRUCTURE");
        let entries = self
            .sheets
            .get(sel)
            .map(|s| Self::outline_entries(&s.content))
            .unwrap_or_default();
        Self::dashboard_card(ui, theme, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(icon::LIST_BULLETS)
                        .size(13.0)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Outline")
                        .size(12.0)
                        .color(theme.text_bright()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(entries.len().to_string())
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                });
            });
            if entries.is_empty() {
                ui.label(
                    RichText::new("No headings yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                let mut jump: Option<(usize, usize)> = None;
                for entry in entries.iter().take(5) {
                    ui.horizontal(|ui| {
                        ui.add_space((entry.level.saturating_sub(1) as f32) * 10.0);
                        ui.label(
                            RichText::new(format!("H{}", entry.level))
                                .size(8.5)
                                .color(theme.text_faint()),
                        );
                        let response = ui.add(
                            egui::Button::new(
                                RichText::new(&entry.title)
                                    .size(11.0)
                                    .color(theme.text_main()),
                            )
                            .frame(false),
                        );
                        if response.clicked() {
                            jump = Some((sel, entry.offset));
                        }
                    });
                }
                if entries.len() > 5 {
                    ui.label(
                        RichText::new(format!("+{} more", entries.len() - 5))
                            .size(9.5)
                            .color(theme.text_faint()),
                    );
                }
                if let Some((sheet, offset)) = jump {
                    self.jump_to_offset(ui.ctx(), sheet, offset);
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "DETAILS");
        let created_at = self.sheet_created(sel);
        let modified_at = self
            .sheets
            .get(sel)
            .map(|s| {
                s.modified
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let created_secs = created_at
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let created = Self::snapshot_age(Self::now_secs(), created_secs);
        let modified = Self::snapshot_age(Self::now_secs(), modified_at);
        let mut corrected_created: Option<SystemTime> = None;
        Self::dashboard_card(ui, theme, |ui| {
            ui.columns(2, |cols| {
                Self::dashboard_stat(&mut cols[0], theme, "Words", Self::thousands(words));
                Self::dashboard_stat(&mut cols[0], theme, "Characters", Self::thousands(chars));
                Self::dashboard_stat(
                    &mut cols[1],
                    theme,
                    "Reading",
                    format!("{} min", Self::reading_minutes(words)),
                );
                Self::dashboard_stat(&mut cols[1], theme, "Media", media.to_string());
            });
            ui.add_space(5.0);
            ui.label(
                RichText::new(format!("Created {created}"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
            ui.label(
                RichText::new(format!("Edited {modified}"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
            let edit_id = egui::Id::unique(("created-edit-open", sel));
            let draft_id = egui::Id::unique(("created-edit-draft", sel));
            let mut editing = ui.data(|d| d.get_temp::<bool>(edit_id).unwrap_or(false));
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Correct created date")
                            .size(9.5)
                            .color(theme.accent()),
                    )
                    .frame(false),
                )
                .on_hover_text("Set when this sheet was created (YYYY-MM-DD)")
                .clicked()
            {
                editing = !editing;
                ui.data_mut(|d| d.insert_temp(edit_id, editing));
                if editing {
                    ui.data_mut(|d| {
                        d.insert_temp(draft_id, format_created_date(created_at));
                    });
                }
            }
            if editing {
                let mut draft = ui.data(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut draft)
                            .hint_text("YYYY-MM-DD")
                            .desired_width(105.0),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.small_button("Save").clicked() || enter {
                        if let Some(at) = parse_created_date(&draft) {
                            corrected_created = Some(at);
                            ui.data_mut(|d| d.insert_temp(edit_id, false));
                        }
                    }
                    if ui.small_button("Cancel").clicked() {
                        ui.data_mut(|d| d.insert_temp(edit_id, false));
                    }
                });
                ui.data_mut(|d| d.insert_temp(draft_id, draft));
            }
        });
        if let Some(at) = corrected_created {
            self.set_sheet_created(sel, at);
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "KEYWORDS");
        let draft_id = egui::Id::unique(("dashboard-keyword-draft", sel));
        let mut draft = ui.data_mut(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
        let mut add_keyword: Option<String> = None;
        let mut remove_keyword: Option<String> = None;
        let mut open_keyword_manager = false;
        Self::dashboard_card(ui, theme, |ui| {
            ui.horizontal(|ui| {
                let total = self.keyword_counts().len();
                if total > 0 {
                    ui.label(
                        RichText::new(format!("{total} in library"))
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Manage…")
                        .on_hover_text("Rename, merge, color, or delete keywords")
                        .clicked()
                    {
                        open_keyword_manager = true;
                    }
                });
            });
            let keywords = self
                .sheets
                .get(sel)
                .map(|s| s.keywords.clone())
                .unwrap_or_default();
            if keywords.is_empty() {
                ui.label(
                    RichText::new("No keywords yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for keyword in &keywords {
                        let color = self
                            .keyword_styles
                            .get(&keyword.to_lowercase())
                            .and_then(|s| s.color.as_deref())
                            .and_then(Self::present_color_from_hex)
                            .unwrap_or(theme.accent());
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(
                                color.r(),
                                color.g(),
                                color.b(),
                                38,
                            ))
                            .corner_radius(10.0)
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(keyword)
                                            .size(10.2)
                                            .color(readable_group_color(color, theme.bg_sheets())),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×")
                                                    .size(10.0)
                                                    .color(theme.text_faint()),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Remove keyword")
                                        .clicked()
                                    {
                                        remove_keyword = Some(keyword.clone());
                                    }
                                });
                            });
                    }
                });
            }
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .hint_text("Add keyword")
                        .desired_width(130.0),
                );
                let submit = ui.small_button("Add").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if submit && !draft.trim().is_empty() {
                    add_keyword = Some(draft.trim().to_string());
                }
            });
        });
        let keywords_changed = add_keyword.is_some() || remove_keyword.is_some();
        if open_keyword_manager {
            self.keywords_open = true;
        }
        if let Some(keyword) = add_keyword {
            let keyword = keyword.to_lowercase();
            let deduped = self
                .sheets
                .get(sel)
                .map(|s| s.keywords.iter().any(|k| k.eq_ignore_ascii_case(&keyword)))
                .unwrap_or(false);
            if !deduped {
                if let Some(sheet) = self.sheets.get_mut(sel) {
                    sheet.keywords.push(keyword);
                    sheet.modified = SystemTime::now();
                }
                self.save_library();
            }
        }
        if let Some(keyword) = remove_keyword {
            if let Some(sheet) = self.sheets.get_mut(sel) {
                sheet.keywords.retain(|k| !k.eq_ignore_ascii_case(&keyword));
                sheet.modified = SystemTime::now();
            }
            self.save_library();
        }
        if keywords_changed {
            draft.clear();
        }
        ui.data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "MEDIA");
        let media: Vec<(String, String)> = self
            .sheets
            .get(sel)
            .map(|s| {
                s.content
                    .lines()
                    .filter_map(|line| Self::parse_image_ref(line.trim()))
                    .take(6)
                    .collect()
            })
            .unwrap_or_default();
        let thumbs: Vec<Option<egui::TextureHandle>> = media
            .iter()
            .map(|(_, src)| self.export_preview_texture(ui.ctx(), src))
            .collect();
        Self::dashboard_card(ui, theme, |ui| {
            if media.is_empty() {
                ui.label(
                    RichText::new("No images in this sheet yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Paste or drop an image to attach it.")
                        .size(9.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for ((alt, _src), texture) in media.iter().zip(thumbs.iter()) {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(58.0, 58.0), egui::Sense::hover());
                        match texture {
                            Some(texture) => {
                                let size = Vec2::splat(52.0);
                                let image_rect = egui::Rect::from_center_size(rect.center(), size);
                                ui.painter().image(
                                    texture.id(),
                                    image_rect,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                            }
                            None => {
                                ui.painter().rect_filled(
                                    rect.shrink(3.0),
                                    6.0,
                                    theme.bg_sheets_header(),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    icon::IMAGE,
                                    FontId::proportional(18.0),
                                    theme.text_faint(),
                                );
                            }
                        }
                        let label = if alt.trim().is_empty() {
                            "Image"
                        } else {
                            alt.as_str()
                        };
                        resp.on_hover_text(label);
                    }
                });
                if media.len() >= 6 {
                    ui.label(
                        RichText::new("First 6 images shown")
                            .size(9.0)
                            .color(theme.text_faint()),
                    );
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "BACKLINKS");
        let backlinks = self.backlinks_for(sel);
        let mut open_backlink: Option<usize> = None;
        Self::dashboard_card(ui, theme, |ui| {
            if backlinks.is_empty() {
                ui.label(
                    RichText::new("No other sheet links here yet.")
                        .size(10.0)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Copy a heading link from the outline to start a web of links.")
                        .size(9.0)
                        .color(theme.text_faint()),
                );
            } else {
                for (source, text) in &backlinks {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(icon::ARROW_BEND_UP_RIGHT)
                                .size(10.0)
                                .color(theme.text_faint()),
                        );
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(text).size(10.5).color(theme.accent()),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            open_backlink = Some(*source);
                        }
                    });
                }
            }
        });
        if let Some(source) = open_backlink {
            self.select_single_sheet(source);
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "REVIEW");
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let style_count = Self::grammar_style_issues(&self.grammar, sel).len();
        let other_count = self
            .grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind != grammar::IssueKind::Style)
                    .count()
            })
            .unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            if !self.grammar.enabled {
                ui.label(
                    RichText::new("Checking is off in Settings.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else if style_count == 0 && other_count == 0 {
                ui.label(
                    RichText::new("No suggestions. Clear, concise prose.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} style · {} spelling & grammar",
                            style_count, other_count
                        ))
                        .size(10.5)
                        .color(theme.text_main()),
                    );
                });
                ui.add_space(2.0);
                if ui
                    .small_button("Open review")
                    .on_hover_text("See every suggestion in this sheet")
                    .clicked()
                {
                    self.grammar.style_visible = true;
                    self.goals_visible = false;
                    self.history_open = false;
                    self.save_library();
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "HISTORY");
        let count = self
            .sheets
            .get(sel)
            .and_then(|s| self.history.get(&s.id))
            .map(|l| l.len())
            .unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            let flashed = Self::snapshot_flashed(ui, sel);
            if flashed {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            }
            ui.horizontal(|ui| {
                let label = if flashed {
                    "Saved just now".to_string()
                } else if count == 0 {
                    "No snapshots yet".to_string()
                } else if count == 1 {
                    "1 snapshot".to_string()
                } else {
                    format!("{count} snapshots")
                };
                ui.label(RichText::new(label).size(10.5).color(if flashed {
                    Color32::from_rgb(0x4f, 0x8b, 0x57)
                } else {
                    theme.text_main()
                }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Open").clicked() {
                        self.history_open = true;
                        self.goals_visible = false;
                        self.grammar.style_visible = false;
                        self.save_library();
                    }
                    if ui
                        .small_button(if flashed { "Saved" } else { "Snapshot" })
                        .on_hover_text("Save a version right now")
                        .clicked()
                    {
                        let added = self.snapshot_sheet_now(sel);
                        ui.data_mut(|d| {
                            d.insert_temp(Self::snapshot_flash_id(sel), Self::now_secs())
                        });
                        self.status = if added {
                            "Snapshot saved".to_string()
                        } else {
                            "No changes since the last snapshot; timestamp refreshed".to_string()
                        };
                    }
                });
            });
        });
    }
}
