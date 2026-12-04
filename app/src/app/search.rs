//! The search popup: previews, fuzzy sheet matching.

use egui::{RichText, ScrollArea, Vec2};

use crate::{PaletteCommand, Sheet, WritingApp};

impl WritingApp {
    /// Sheet search in a Spotlight-style bar: a large top-centered field
    /// plus a clickable result list. Typing filters the sheets panel live;
    /// Up/Down moves the highlight and Enter jumps to it, Esc closes.
    pub(crate) fn show_search_popup(&mut self, ctx: &egui::Context) {
        if !self.search_open {
            return;
        }
        let mut open = true;
        let mut jump: Option<usize> = None;
        let mut run: Option<PaletteCommand> = None;
        egui::Window::new("Search sheets")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .show(ctx, |ui| {
                ui.set_min_width(640.0);
                let field = egui::Id::unique("sheet_search_field");
                if self.search_focus {
                    ui.memory_mut(|m| m.request_focus(field));
                    self.search_focus = false;
                }
                // Enter commits singleline edits (the field loses focus):
                // jump to the highlighted hit. Read keys before the field
                // consumes them.
                let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let go_up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                let go_down = ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .id(field)
                        .hint_text("Type a command or search sheets…")
                        .font(egui::FontId::proportional(26.0))
                        .margin(egui::Vec2::new(12.0, 10.0))
                        .desired_width(f32::INFINITY),
                );
                if resp.changed() {
                    self.search_cursor = 0;
                }
                let confirm = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let query = self.search_query.trim().to_string();
                // Sheets matching the query, ranked best-first, plus
                // palette commands (all of them, in definition order, when
                // the query is empty).
                let sheet_hits: Vec<usize> = if query.is_empty() {
                    Vec::new()
                } else {
                    let query_lower = query.to_lowercase();
                    let mut scored: Vec<(usize, i32)> = self
                        .sheets
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| !s.trashed)
                        .filter_map(|(i, _)| {
                            let title = self.sheet_title(i);
                            match Self::fuzzy_score(&title, &query) {
                                // Title hits rank above body-only hits.
                                Some(score) => Some((i, score)),
                                None if self.sheet_lower(i).as_str().contains(&query_lower) => {
                                    Some((i, 5))
                                }
                                None => None,
                            }
                        })
                        .collect();
                    // Stable: ties keep library order.
                    scored.sort_by_key(|b| std::cmp::Reverse(b.1));
                    scored.into_iter().map(|(i, _)| i).collect()
                };
                let commands = Self::palette_commands();
                let cmd_hits: Vec<usize> = if query.is_empty() {
                    (0..commands.len()).collect()
                } else {
                    let mut scored: Vec<(usize, i32)> = commands
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (title, _, _))| {
                            Self::fuzzy_score(title, &query).map(|s| (i, s))
                        })
                        .collect();
                    // Stable: ties keep definition order.
                    scored.sort_by_key(|b| std::cmp::Reverse(b.1));
                    scored.into_iter().map(|(i, _)| i).collect()
                };
                let total = sheet_hits.len() + cmd_hits.len();
                if total > 0 {
                    self.search_cursor = self.search_cursor.min(total - 1);
                } else {
                    self.search_cursor = 0;
                }
                if confirm && total > 0 {
                    let at = self.search_cursor.min(total - 1);
                    if at < sheet_hits.len() {
                        jump = Some(sheet_hits[at]);
                    } else if let Some(&ci) = cmd_hits.get(at - sheet_hits.len()) {
                        run = Some(commands[ci].2);
                    }
                }
                if go_up && total > 0 {
                    self.search_cursor = self
                        .search_cursor
                        .checked_sub(1)
                        .unwrap_or(total - 1)
                        .min(total - 1);
                }
                if go_down && total > 0 {
                    self.search_cursor = (self.search_cursor + 1) % total;
                }
                ui.separator();
                ScrollArea::vertical()
                    .max_height(380.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if !sheet_hits.is_empty() {
                            ui.label(RichText::new("Sheets").small().color(self.theme.text_dim()));
                            for (n, idx) in sheet_hits.iter().enumerate() {
                                let (title, group) = self
                                    .sheets
                                    .get(*idx)
                                    .map(|s| {
                                        (
                                            Self::inferred_title(&s.content),
                                            s.group
                                                .and_then(|g| self.groups.get(g))
                                                .map(|g| g.name.clone())
                                                .unwrap_or_else(|| "No group".to_string()),
                                        )
                                    })
                                    .unwrap_or_else(|| ("Untitled".to_string(), String::new()));
                                if ui
                                    .selectable_label(
                                        n == self.search_cursor,
                                        RichText::new(format!("{title}  ·  {group}")).size(17.0),
                                    )
                                    .clicked()
                                {
                                    jump = Some(*idx);
                                }
                            }
                        }
                        if !cmd_hits.is_empty() {
                            ui.label(
                                RichText::new("Commands")
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                            for (m, ci) in cmd_hits.iter().enumerate() {
                                let (title, shortcut, cmd) = &commands[*ci];
                                let n = sheet_hits.len() + m;
                                let mut run_here = false;
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            n == self.search_cursor,
                                            RichText::new(*title).size(17.0),
                                        )
                                        .clicked()
                                    {
                                        run_here = true;
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if let Some((mods, key)) = shortcut {
                                                ui.label(
                                                    RichText::new(Self::shortcut_label(
                                                        ui.ctx(),
                                                        *mods,
                                                        *key,
                                                    ))
                                                    .small()
                                                    .color(self.theme.text_faint()),
                                                );
                                            }
                                        },
                                    );
                                });
                                if run_here {
                                    run = Some(*cmd);
                                }
                            }
                        }
                        if total == 0 {
                            ui.label(
                                RichText::new("No matches")
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                        }
                    });
                if cancel {
                    self.close_search();
                }
            });
        if let Some(idx) = jump {
            self.select_single_sheet(idx);
            self.close_search();
        }
        if let Some(cmd) = run {
            self.run_palette_command(ctx, cmd);
            self.close_search();
        }
        if !open {
            self.close_search();
        }
    }

    pub(crate) fn sheet_preview(title: &str, content: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        for line in content.lines() {
            let mut t = line.trim();
            // Image lines never become the preview text.
            if Self::is_image_line(t) {
                continue;
            }
            // strip common markdown prefixes
            for prefix in [
                "# ", "## ", "### ", "> ", "- [ ] ", "- [x] ", "- [X] ", "- ", "* ",
            ] {
                if let Some(rest) = t.strip_prefix(prefix) {
                    t = rest.trim_start();
                    break;
                }
            }
            // strip inline markdown noise
            let t = t
                .replace("**", "")
                .replace("__", "")
                .replace('*', "")
                .trim()
                .to_string();
            if t.is_empty() {
                continue;
            }
            // skip a leading line that just repeats the sheet title
            if parts.is_empty() && t.eq_ignore_ascii_case(title.trim()) {
                continue;
            }
            parts.push(t);
            if parts.join(" ").chars().count() > 140 {
                break;
            }
        }
        let mut joined = parts.join(" ");
        // collapse whitespace
        joined = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        if joined.is_empty() {
            return "Empty sheet".to_string();
        }
        if joined.chars().count() > 120 {
            let truncated: String = joined.chars().take(117).collect();
            // avoid cutting mid-word when possible
            if let Some(pos) = truncated.rfind(' ') {
                format!("{}…", &truncated[..pos])
            } else {
                format!("{truncated}…")
            }
        } else {
            joined
        }
    }

    /// Whether a sheet matches a search query: title or body contains it,
    /// case-insensitively. Pure, so tests cover it directly.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn sheet_matches(sheet: &Sheet, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        sheet.content.to_lowercase().contains(&q)
            || Self::inferred_title(&sheet.content)
                .to_lowercase()
                .contains(&q)
            || sheet.keywords.iter().any(|k| k.to_lowercase().contains(&q))
    }
}
