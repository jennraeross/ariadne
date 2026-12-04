//! Editor chrome: the style editor, the style sidebar, sidebar swipes, the
//! drag ghost, and the header button.

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

use crate::icons as icon;
use crate::ui::color::{contrasting_text, review_chip_colors, tinted_badge};
use crate::{grammar, ReviewFilter, WritingApp};

impl WritingApp {
    /// Opened from the export popover; `None` means closed.
    pub(crate) fn show_style_editor(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.style_editor.take() else {
            return;
        };
        let mut save = false;
        let mut cancelled = false;
        let mut open = true;
        egui::Window::new(if ed.is_new { "New style" } else { "Edit style" })
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(480.0, 420.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    if ed.is_new {
                        ui.text_edit_singleline(&mut ed.name)
                            .on_hover_text("Saved as <name>.css");
                    } else {
                        ui.label(RichText::new(&ed.name).strong());
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut ed.content)
                        .code_editor()
                        .desired_rows(18)
                        .desired_width(f32::INFINITY)
                        .hint_text("CSS rules…"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancelled = true;
                    }
                });
            });
        if save {
            if self.save_style_from_editor(&ed.name, &ed.content, ed.is_new) {
                // Saved (and applied): close the dialog.
            } else {
                // Keep the dialog open so nothing is lost.
                self.style_editor = Some(ed);
            }
        } else if !cancelled && open {
            self.style_editor = Some(ed);
        }
        // Otherwise the dialog was cancelled or closed: drop the draft.
    }

    /// Two-finger trackpad swipe to step the sidebars. Swipe right opens
    /// them sheets-first; swipe left closes library-first so sheets stay
    /// longest. Horizontal scroll deltas are otherwise unused (every
    /// ScrollArea is vertical-only), so a deliberate sideways flick is
    /// unambiguous — but it must be a real flick, not scroll jitter.
    pub(crate) fn handle_sidebar_swipe(&mut self, ctx: &egui::Context) {
        // Shift+wheel is a deliberate horizontal scroll (wheel notches are
        // scaled by the scroll-speed setting), not a two-finger swipe.
        if ctx.input(|i| i.modifiers.shift) {
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return;
        }
        let (dx, dy) = ctx.input(|i| (i.smooth_scroll_delta.x, i.smooth_scroll_delta.y));
        let now = ctx.input(|i| i.time);
        match self.swipe_step(dx, dy, now) {
            d if d > 0 => {
                if !self.sheets_visible {
                    self.sheets_visible = true;
                } else if !self.library_visible {
                    self.library_visible = true;
                } else {
                    return;
                }
                self.save_library();
            }
            d if d < 0 => {
                if self.library_visible {
                    self.library_visible = false;
                } else if self.sheets_visible {
                    self.sheets_visible = false;
                } else {
                    return;
                }
                self.save_library();
            }
            _ => {}
        }
    }

    /// Feed one frame of scroll deltas into the swipe detector. Returns +1
    /// for a completed right swipe, -1 for left, 0 otherwise. Keeps the
    /// accumulation here so tests can drive it without a context.
    pub(crate) fn swipe_step(&mut self, dx: f32, dy: f32, now: f64) -> i32 {
        // A fast flick clears this in a frame or two; sustained deliberate
        // motion accumulates across frames.
        const THRESHOLD: f32 = 60.0;
        // Swipe must be clearly sideways, not scroll jitter or a diagonal.
        const RATIO: f32 = 2.0;
        // Post-fire momentum is swallowed so one swipe toggles once.
        const COOLDOWN: f64 = 0.6;
        if dx == 0.0 && dy == 0.0 {
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return 0;
        }
        if now < self.swipe_cooldown_until {
            // Momentum after the fingers lift keeps arriving: push the cooldown
            // out for as long as the stream continues, so one swipe toggles once.
            self.swipe_cooldown_until = now + COOLDOWN;
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return 0;
        }
        if self.swipe_accum_x != 0.0 && dx.signum() != self.swipe_accum_x.signum() {
            // New gesture in the opposite direction; start fresh.
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
        }
        if dy.abs() > dx.abs() * 3.0 && dy.abs() > 6.0 {
            // Plain vertical scrolling, not a swipe; leave any sideways
            // accumulation alone rather than destroying it.
            return 0;
        }
        self.swipe_accum_x += dx;
        self.swipe_accum_y += dy;
        if self.swipe_accum_x.abs() >= THRESHOLD
            && self.swipe_accum_x.abs() >= self.swipe_accum_y.abs() * RATIO
        {
            let dir = if self.swipe_accum_x > 0.0 { 1 } else { -1 };
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            self.swipe_cooldown_until = now + COOLDOWN;
            return dir;
        }
        0
    }

    /// Paint a drag ghost following the pointer, in the tooltip layer.
    /// A floating [`egui::Area`] is used (rather than a scoped child ui)
    /// so the ghost takes no space in the list itself. Drawn
    /// semi-transparent so the drop target stays visible underneath it.
    /// Call only while egui reports the widget as being dragged.
    /// Floating drag preview. The area gets its own id namespace: sharing
    /// the row's interact id here once panicked egui ("widget changed
    /// layer_id") because the same id ended up registered on both the
    /// content layer and the tooltip layer within one frame.
    pub(crate) fn drag_ghost(ui: &mut egui::Ui, id: egui::Id, render: impl FnOnce(&mut egui::Ui)) {
        if let Some(pointer_pos) = ui.ctx().pointer_interact_pos() {
            egui::Area::new(id.with("ghost"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer_pos)
                .pivot(egui::Align2::CENTER_CENTER)
                .show(ui.ctx(), |ui| {
                    ui.multiply_opacity(0.55);
                    render(ui);
                });
        }
    }

    /// One headerbar icon slot. Every toolbar icon gets the same fixed
    /// box, so the bar keeps a constant height and icon positions never
    /// shift when sidebar zones appear or disappear.
    pub(crate) fn header_button(ui: &mut egui::Ui, label: RichText) -> egui::Response {
        ui.add_sized(Vec2::new(28.0, 28.0), egui::Button::new(label).frame(false))
    }

    /// Style sidebar: Harper's style-bucket lints for the focused sheet,
    /// with click-to-jump and one-click fixes. Inline squiggles stay
    /// spelling + grammar; this panel owns clarity and concision.
    pub(crate) fn show_style_sidebar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme;
        if self.revision_mode {
            let mut exit = false;
            egui::Frame::new()
                .fill(theme.accent_soft())
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}  Revision mode", icon::CHECK))
                                .strong()
                                .size(12.0)
                                .color(theme.accent()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Exit").clicked() {
                                exit = true;
                            }
                        });
                    });
                    ui.label(
                    RichText::new(
                        "Outside-paragraph text is dimmed. Apply suggestions below, then move on.",
                    )
                    .size(9.5)
                    .color(theme.text_faint()),
                );
                });
            ui.add_space(8.0);
            if exit {
                self.set_revision_mode(false);
                return;
            }
        }
        if !self.grammar.enabled {
            egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Checking is off")
                        .size(12.0)
                        .strong()
                        .color(theme.text_bright()),
                );
                ui.label(
                    RichText::new(
                        "Turn on “Check spelling and grammar as I type” in Settings to see suggestions.",
                    )
                    .size(10.0)
                    .color(theme.text_faint()),
                );
            });
            return;
        }
        let Some(sel) = self.grammar_focused_sheet() else {
            ui.label("No sheet open.");
            return;
        };
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let all: Vec<grammar::Issue> = self
            .grammar
            .cache
            .get(&sel)
            .map(|c| c.issues.clone())
            .unwrap_or_default();
        let style_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Style)
            .count();
        let spelling_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Spelling)
            .count();
        let grammar_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Grammar)
            .count();
        let total = all.len();
        // Summary card: clarity score at a glance.
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if style_count == 1 {
                                "1 style note".to_string()
                            } else {
                                format!("{style_count} style notes")
                            })
                            .size(13.0)
                            .strong()
                            .color(theme.text_bright()),
                        );
                        ui.label(
                            RichText::new("Concision and clarity")
                                .size(9.5)
                                .color(theme.text_faint()),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(46.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(rect.center(), 23.0, theme.bg_sidebar());
                        ui.painter().circle_stroke(
                            rect.center(),
                            23.0,
                            egui::Stroke::new(1.0, theme.bg_sheets_header()),
                        );
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            style_count.to_string(),
                            FontId::proportional(14.0),
                            theme.accent(),
                        );
                    });
                });
            });
        // Filter chips.
        let filter_id = egui::Id::unique("review-filter");
        let mut filter = ui
            .data(|d| d.get_temp::<ReviewFilter>(filter_id))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let chips = [
                ("All", total, ReviewFilter::All),
                ("Style", style_count, ReviewFilter::Style),
                ("Spelling", spelling_count, ReviewFilter::Spelling),
                ("Grammar", grammar_count, ReviewFilter::Grammar),
            ];
            for (label, count, value) in chips {
                let active = filter == value;
                let text = format!("{label} {count}");
                // Chip labels are small; measure each against the fill the
                // text actually sits on and lift it to 4.5:1 when a theme
                // (or a custom one) leaves it too faint.
                let (fill, text_color, stroke) = review_chip_colors(theme, active);
                let label = if active {
                    RichText::new(text).size(9.0).strong()
                } else {
                    RichText::new(text).size(9.0)
                };
                let resp = ui.add(
                    egui::Button::new(label.color(text_color))
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0, stroke))
                        .min_size(Vec2::new(0.0, 24.0)),
                );
                if resp.clicked() {
                    filter = value;
                    ui.data_mut(|d| d.insert_temp(filter_id, filter));
                }
            }
        });
        ui.add_space(6.0);
        let shown: Vec<&grammar::Issue> = all
            .iter()
            .filter(|i| match filter {
                ReviewFilter::All => true,
                ReviewFilter::Style => i.kind == grammar::IssueKind::Style,
                ReviewFilter::Spelling => i.kind == grammar::IssueKind::Spelling,
                ReviewFilter::Grammar => i.kind == grammar::IssueKind::Grammar,
            })
            .collect();
        let mut jump: Option<(usize, usize)> = None;
        let mut apply: Option<(usize, usize, usize, grammar::AppliedSuggestion)> = None;
        let scroll_h = (ui.available_height() - 38.0).max(120.0);
        ScrollArea::vertical()
            .id_salt("review-suggestions")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if shown.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(if total == 0 {
                            "No suggestions for this sheet. Clear, concise prose."
                        } else {
                            "No suggestions in this category."
                        })
                        .size(10.5)
                        .color(theme.text_faint()),
                    );
                }
                for issue in shown.iter().take(100) {
                    let (kind, kind_color) = match issue.kind {
                        grammar::IssueKind::Style => ("STYLE", theme.accent()),
                        grammar::IssueKind::Spelling => ("SPELLING", theme.ed_code()),
                        grammar::IssueKind::Grammar => ("GRAMMAR", theme.ed_italic()),
                    };
                    // The badge is a translucent tint of the category color
                    // over the card. Flatten it, then lift the small label
                    // to 4.5:1 so grammar/spelling stay readable on themes
                    // where the raw green and amber are too pale.
                    let (kind_bg, kind_color) = tinted_badge(kind_color, theme.card_selected());
                    let excerpt = if issue.covered.chars().count() > 90 {
                        let mut s: String = issue.covered.chars().take(89).collect();
                        s.push('…');
                        s
                    } else {
                        issue.covered.clone()
                    };
                    egui::Frame::new()
                        .fill(theme.card_selected())
                        .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                egui::Frame::new()
                                    .fill(kind_bg)
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(icon::CIRCLE)
                                                    .size(6.0)
                                                    .color(kind_color),
                                            );
                                            ui.label(
                                                RichText::new(kind)
                                                    .size(8.0)
                                                    .strong()
                                                    .color(kind_color),
                                            );
                                        });
                                    });
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(issue.message.clone())
                                    .size(12.0)
                                    .strong()
                                    .color(theme.text_bright()),
                            );
                            ui.label(
                                RichText::new(format!("“{excerpt}”"))
                                    .size(10.0)
                                    .italics()
                                    .color(theme.text_faint()),
                            );
                            ui.add_space(6.0);
                            let mut primary: Option<&grammar::AppliedSuggestion> = None;
                            ui.horizontal(|ui| {
                                if let Some(first) = issue.suggestions.first() {
                                    let label = match first {
                                        grammar::AppliedSuggestion::Replace(t) => {
                                            format!("Apply: {}", Self::truncate_suggestion(t))
                                        }
                                        grammar::AppliedSuggestion::InsertAfter(t) => {
                                            format!("Apply: +{}", Self::truncate_suggestion(t))
                                        }
                                        grammar::AppliedSuggestion::Remove => {
                                            "Apply: remove".to_string()
                                        }
                                    };
                                    if ui
                                        .add_sized(
                                            Vec2::new(142.0, 28.0),
                                            egui::Button::new(
                                                RichText::new(label)
                                                    .size(9.5)
                                                    .strong()
                                                    .color(contrasting_text(theme.accent())),
                                            )
                                            .fill(theme.accent()),
                                        )
                                        .clicked()
                                    {
                                        primary = Some(first);
                                    }
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Show in editor")
                                                .size(9.5)
                                                .color(theme.accent()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    jump = Some((sel, issue.start));
                                }
                            });
                            if issue.suggestions.len() > 1 {
                                ui.horizontal_wrapped(|ui| {
                                    for s in issue.suggestions.iter().skip(1).take(2) {
                                        let label = match s {
                                            grammar::AppliedSuggestion::Replace(t) => {
                                                format!("→ {}", Self::truncate_suggestion(t))
                                            }
                                            grammar::AppliedSuggestion::InsertAfter(t) => {
                                                format!("+ {}", Self::truncate_suggestion(t))
                                            }
                                            grammar::AppliedSuggestion::Remove => {
                                                "Remove".to_string()
                                            }
                                        };
                                        if ui.small_button(label).clicked() {
                                            apply = Some((sel, issue.start, issue.end, s.clone()));
                                        }
                                    }
                                });
                            }
                            if let Some(first) = primary {
                                apply = Some((sel, issue.start, issue.end, first.clone()));
                            }
                        });
                }
                if shown.len() > 100 {
                    ui.label(
                        RichText::new(format!("…and {} more", shown.len() - 100))
                            .size(9.5)
                            .color(theme.text_faint()),
                    );
                }
            });
        ui.add_space(4.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(icon::CIRCLE)
                    .size(7.0)
                    .color(Color32::from_rgb(0x4f, 0xa8, 0x64)),
            );
            ui.label(
                RichText::new(format!(
                    "Checking is on  ·  {total} suggestion{}",
                    if total == 1 { "" } else { "s" }
                ))
                .size(9.0)
                .color(theme.text_faint()),
            );
        });
        if let Some((s, at)) = jump {
            self.jump_to_offset(ui.ctx(), s, at);
        }
        if let Some((s, start, end, suggestion)) = apply {
            self.apply_grammar_suggestion(ui.ctx(), s, start, end, &suggestion);
        }
    }
}
