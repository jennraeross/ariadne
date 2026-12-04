//! Find and replace: options, matches, highlighting, the find bar, and the
//! undo step a replace-all leaves behind.

use egui::{Color32, RichText};

use crate::icons as icon;
use crate::{FindUndo, FocusScope, SidebarSelection, SystemTime, WritingApp, FIND_MATCH_LIMIT};

impl WritingApp {
    /// Fuzzy match score for the command palette (higher = better),
    /// or `None` when `needle` is not a subsequence of `haystack`.
    /// Case-insensitive, with bonuses for exact-case hits, word starts
    /// and consecutive runs, and a penalty for late first matches, so
    /// "st" prefers "Style suggestions" over "Export Style Guide".
    pub(crate) fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
        fn fold(c: char) -> char {
            c.to_lowercase().next().unwrap_or(c)
        }
        if needle.is_empty() {
            return None;
        }
        let hay: Vec<char> = haystack.chars().collect();
        let low: Vec<char> = hay.iter().map(|&c| fold(c)).collect();
        let mut score = 0i32;
        let mut hi = 0usize;
        let mut prev_idx: Option<usize> = None;
        let mut first_idx: Option<usize> = None;
        for nc in needle.chars() {
            let nl = fold(nc);
            let mut found = None;
            for (i, hc) in low.iter().enumerate().skip(hi) {
                if *hc == nl {
                    found = Some(i);
                    break;
                }
            }
            let i = found?;
            if first_idx.is_none() {
                first_idx = Some(i);
            }
            score += 10;
            if nc == hay[i] {
                score += 2;
            }
            if i == 0
                || matches!(
                    hay.get(i.wrapping_sub(1)),
                    Some(' ' | '/' | '-' | '_' | '.' | ':')
                )
            {
                score += 15;
            }
            if i > 0 && prev_idx == Some(i - 1) {
                score += 12;
            }
            prev_idx = Some(i);
            hi = i + 1;
        }
        // Earlier first matches rank higher.
        Some(score - first_idx.unwrap_or(0) as i32)
    }

    /// Char-offset ranges of `query` in `content`, non-overlapping.
    /// Case-insensitive unless `case` is set (per-char folding keeps
    /// indices aligned with the source text).
    pub(crate) fn find_options(
        case: bool,
        whole_word: bool,
        regex: bool,
    ) -> craft_text::find::FindOptions {
        craft_text::find::FindOptions {
            match_case: case,
            whole_word,
            prefix: false,
            suffix: false,
            ignore_punctuation: false,
            ignore_space: false,
            wildcards: false,
            regex,
            // Plain searches take every character literally (no `^` codes).
            literal: !regex,
        }
    }

    /// The plain search: substring, case as asked, no pattern syntax.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn find_matches(content: &str, query: &str, case: bool) -> Vec<(usize, usize)> {
        Self::find_matches_with(content, query, &Self::find_options(case, false, false))
            .unwrap_or_default()
    }

    /// Char ranges of every match, at most [`FIND_MATCH_LIMIT`]. The pattern is
    /// craft-text's: whole words and linear-time regular expressions.
    pub(crate) fn find_matches_with(
        content: &str,
        query: &str,
        options: &craft_text::find::FindOptions,
    ) -> Result<Vec<(usize, usize)>, craft_text::find::FindError> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = craft_text::find::FindPattern::compile(query, options)?;
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        Ok(pattern
            .find_all(content, FIND_MATCH_LIMIT)
            .into_iter()
            .map(|r| (r.start, r.end))
            .collect())
    }

    /// The find bar's options, from the toggles.
    pub(crate) fn find_options_now(&self) -> craft_text::find::FindOptions {
        Self::find_options(self.find_case, self.find_whole_word, self.find_regex)
    }

    /// Matches for the current query and toggles; a bad pattern finds nothing.
    pub(crate) fn find_matches_now(&self, content: &str) -> Vec<(usize, usize)> {
        Self::find_matches_with(content, &self.find_query, &self.find_options_now())
            .unwrap_or_default()
    }

    /// Filled highlight rects for one char range, in screen space.
    /// Multi-row spans cover each overlapped row, clamped to the span's
    /// start/end carets like the grammar underlines.
    pub(crate) fn find_highlight_rects(
        galley: &egui::Galley,
        galley_pos: egui::Pos2,
        start: usize,
        end: usize,
    ) -> Vec<egui::Rect> {
        use egui::text::CCursor;
        let end = end.max(start);
        let start_c = galley.layout_from_cursor(CCursor::new(start));
        let end_c = galley.layout_from_cursor(CCursor::new(end));
        let (r0, r1) = (start_c.row, end_c.row);
        let mut out = Vec::new();
        for (ri, r) in galley.rows.iter().enumerate() {
            if ri < r0 || ri > r1 {
                continue;
            }
            let mut xs: Vec<f32> = r
                .glyphs
                .iter()
                .flat_map(|g| [g.pos.x, g.pos.x + g.advance_width])
                .collect();
            if xs.is_empty() {
                continue;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let x0 = if ri == r0 {
                galley.pos_from_cursor(CCursor::new(start)).center().x
            } else {
                xs[0]
            };
            let x1 = if ri == r1 {
                galley.pos_from_cursor(CCursor::new(end)).center().x
            } else {
                xs[xs.len() - 1]
            };
            let (x0, mut x1) = (x0.min(x1), x0.max(x1));
            if x1 - x0 < 3.0 {
                x1 = x0 + 3.0;
            }
            out.push(egui::Rect::from_min_max(
                egui::pos2(galley_pos.x + x0, galley_pos.y + r.rect().min.y),
                egui::pos2(galley_pos.x + x1, galley_pos.y + r.rect().max.y),
            ));
        }
        out
    }

    /// Char-offset range of the line containing `at`.
    pub(crate) fn line_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let start = (0..at)
            .rev()
            .find(|i| chars[*i] == '\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let end = (at..chars.len())
            .find(|i| chars[*i] == '\n')
            .unwrap_or(chars.len());
        (start, end)
    }

    /// Char-offset range of the sentence containing `at`. Sentence ends are
    /// `.`, `!`, `?`, or a line break. Abbreviations are not special-cased
    /// (the highlight is guidance, not a parser).
    pub(crate) fn sentence_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let is_end = |c: char| matches!(c, '.' | '!' | '?' | '\n');
        let mut start = (0..at)
            .rev()
            .find(|i| is_end(chars[*i]))
            .map(|i| i + 1)
            .unwrap_or(0);
        while start < at && chars[start].is_whitespace() {
            start += 1;
        }
        let end = (at..chars.len())
            .find(|i| is_end(chars[*i]))
            .map(|i| i + 1)
            .unwrap_or(chars.len());
        (start, end)
    }

    /// The bright region for focus mode, per the selected scope.
    pub(crate) fn focus_scope_range(content: &str, at: usize, scope: FocusScope) -> (usize, usize) {
        match scope {
            FocusScope::Paragraph => Self::paragraph_at(content, at),
            FocusScope::Line => Self::line_at(content, at),
            FocusScope::Sentence => Self::sentence_at(content, at),
        }
    }

    /// Char-offset range of the block (blank-line-delimited) containing
    /// `at`. Headings, list items and code fences each count as their own
    /// block; a caret on a blank line selects just that line.
    pub(crate) fn paragraph_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let mut starts = vec![0usize];
        for (i, &c) in chars.iter().enumerate() {
            if c == '\n' {
                starts.push(i + 1);
            }
        }
        let line_end = |l: usize| {
            if l + 1 < starts.len() {
                starts[l + 1] - 1
            } else {
                chars.len()
            }
        };
        let mut line = 0;
        for (i, &s) in starts.iter().enumerate() {
            if s <= at {
                line = i;
            } else {
                break;
            }
        }
        let blank = |l: usize| {
            let (s, e) = (starts[l], line_end(l));
            chars[s..e].iter().all(|c| c.is_whitespace())
        };
        if blank(line) {
            return (starts[line], line_end(line));
        }
        let mut first = line;
        while first > 0 && !blank(first - 1) {
            first -= 1;
        }
        let mut last = line;
        while last + 1 < starts.len() && !blank(last + 1) {
            last += 1;
        }
        (starts[first], line_end(last))
    }

    /// Replace every non-overlapping `query` hit with `replacement`.
    /// Returns the merged text plus the number of replacements made.
    /// Matching follows [`Self::find_matches`] (same case handling).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn replace_all_in(
        content: &str,
        query: &str,
        replacement: &str,
        case: bool,
    ) -> (String, usize) {
        let options = Self::find_options(case, false, false);
        Self::replace_matching(content, query, replacement, &options, None)
    }

    /// Replace the matches of `pattern` (all, or only the one at `only`),
    /// expanding `$1`/`${name}` when the search is an expression. Char
    /// ranges throughout, like the editor.
    pub(crate) fn replace_matching(
        content: &str,
        query: &str,
        replacement: &str,
        options: &craft_text::find::FindOptions,
        only: Option<usize>,
    ) -> (String, usize) {
        let Ok(pattern) = craft_text::find::FindPattern::compile(query, options) else {
            return (content.to_string(), 0);
        };
        let matches = pattern.find_all(content, FIND_MATCH_LIMIT);
        if matches.is_empty() {
            return (content.to_string(), 0);
        }
        let pieces = craft_text::find::resolve_group_names(
            craft_text::find::parse_replacement(replacement, options),
            &|name| pattern.group_index(name),
        );
        let chars: Vec<char> = content.chars().collect();
        let mut out = String::with_capacity(content.len());
        let mut at = 0usize;
        let mut done = 0usize;
        for (i, found) in matches.iter().enumerate() {
            out.extend(chars[at..found.start].iter());
            if only.is_none_or(|wanted| wanted == i) {
                let text: String = chars[found.start..found.end].iter().collect();
                let groups = pattern.groups(content, found.clone());
                out.push_str(&craft_text::find::expand_replacement(
                    &pieces,
                    &text,
                    &|n| {
                        groups
                            .get(n)
                            .cloned()
                            .flatten()
                            .map(|r| chars[r.start..r.end].iter().collect())
                    },
                    "",
                ));
                done += 1;
            } else {
                out.extend(chars[found.start..found.end].iter());
            }
            at = found.end;
        }
        out.extend(chars[at..].iter());
        (out, done)
    }

    /// Select a find hit in the editor; the editor scrolls to it on paint.
    pub(crate) fn select_find_match(&mut self, ctx: &egui::Context, sel: usize) {
        if let Some(&(s, e)) = self.find_matches.get(self.find_index) {
            self.select_editor_range(ctx, sel, s, e);
        }
    }

    /// Select a character range in one sheet's editor.
    pub(crate) fn select_editor_range(
        &mut self,
        ctx: &egui::Context,
        sel: usize,
        s: usize,
        e: usize,
    ) {
        let edit_id = self.editor_widget_id(sel);
        let mut state = egui::TextEdit::load_state(ctx, edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(s),
                egui::text::CCursor::new(e),
            )));
        egui::TextEdit::store_state(ctx, edit_id, state);
    }

    /// Open the global match at `find_global_index`: switch sheets when the
    /// match lives elsewhere, then select it.
    pub(crate) fn select_global_find_match(&mut self, ctx: &egui::Context) {
        let Some(&(sheet, start, end)) = self.find_global.get(self.find_global_index) else {
            return;
        };
        if sheet != self.selected_sheet {
            self.selection = SidebarSelection::Sheet(sheet);
            self.selected_sheet = sheet;
            self.selected_sheets = vec![sheet];
            self.save_library();
        }
        self.select_editor_range(ctx, sheet, start, end);
    }

    /// Replace matches in `content` at char range `(s, e)` with
    /// `replacement`, returning the merged content and the (clamped)
    /// index the next match slides into.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn apply_replace_at(
        content: &str,
        matches: &[(usize, usize)],
        idx: usize,
        replacement: &str,
    ) -> (String, usize) {
        let idx = idx.min(matches.len().saturating_sub(1));
        let (s, e) = matches[idx];
        let mut chars: Vec<char> = content.chars().collect();
        chars.splice(s..e, replacement.chars());
        // The next match slides into this slot (the caller re-matches
        // and clamps against the new list).
        (chars.into_iter().collect(), idx)
    }

    /// Replace the current find hit (`all` = every hit instead) and save.
    /// Records a one-step undo (applied with Cmd+Z while the bar is open).
    pub(crate) fn do_find_replace(&mut self, ctx: &egui::Context, sel: usize, all: bool) {
        let query = self.find_query.clone();
        let replacement = self.find_replace.clone();
        let options = self.find_options_now();
        let count = {
            let Some(sheet) = self.sheets.get_mut(sel) else {
                return;
            };
            let matches =
                Self::find_matches_with(&sheet.content, &query, &options).unwrap_or_default();
            if matches.is_empty() {
                return;
            }
            let before = sheet.content.clone();
            let only = if all {
                None
            } else {
                Some(self.find_index.min(matches.len() - 1))
            };
            let (count, next);
            let (merged, n) =
                Self::replace_matching(&sheet.content, &query, &replacement, &options, only);
            if n == 0 {
                return;
            }
            sheet.content = merged;
            count = n;
            // The next match slides into this slot; "replace all" starts over.
            next = if all {
                0
            } else {
                self.find_index.min(matches.len() - 1)
            };
            let after = sheet.content.clone();
            sheet.modified = SystemTime::now();
            self.find_undo = Some(FindUndo { sel, before, after });
            self.find_index = next;
            count
        };
        self.save_library();
        self.find_matches = self.find_matches_now(
            &self
                .sheets
                .get(sel)
                .map(|s| s.content.clone())
                .unwrap_or_default(),
        );
        if all {
            self.status = format!(
                "Replaced {count} match{}",
                if count == 1 { "" } else { "es" }
            );
        }
        self.select_find_match(ctx, sel);
        self.find_scroll = true;
    }

    /// Undo the last find-bar replacement, if the sheet is otherwise
    /// untouched since. Returns whether anything was restored.
    pub(crate) fn undo_find_replace(&mut self, ctx: &egui::Context, sel: usize) -> bool {
        let Some(undo) = self.find_undo.take() else {
            return false;
        };
        if undo.sel != sel {
            return false;
        }
        let current = self
            .sheets
            .get(sel)
            .map(|s| s.content.clone())
            .unwrap_or_default();
        if current != undo.after {
            // Something else changed the sheet since; leave it alone.
            return false;
        }
        if let Some(sheet) = self.sheets.get_mut(sel) {
            sheet.content = undo.before;
            sheet.modified = SystemTime::now();
        }
        self.save_library();
        self.find_matches = self.find_matches_now(
            &self
                .sheets
                .get(sel)
                .map(|s| s.content.clone())
                .unwrap_or_default(),
        );
        self.find_index = 0;
        self.select_find_match(ctx, sel);
        self.find_scroll = true;
        self.status = "Undid replacement".to_string();
        true
    }

    /// Close the find bar and hand focus back to the editor.
    pub(crate) fn close_find(&mut self, ctx: &egui::Context, sel: usize) {
        self.find_open = false;
        self.find_query.clear();
        self.find_replace.clear();
        self.find_matches.clear();
        self.find_undo = None;
        self.find_index = 0;
        self.find_scroll = false;
        self.find_all_sheets = false;
        self.find_replace_open = false;
        self.find_global.clear();
        self.find_global_index = 0;
        let edit_id = self.editor_widget_id(sel);
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    /// In-document find bar: scope, count and named switches on two rows,
    /// with the replace row opening on demand.
    pub(crate) fn show_find_bar(&mut self, ui: &mut egui::Ui) {
        let sel = self.selected_sheet;
        let content = self
            .sheets
            .get(sel)
            .map(|s| s.content.clone())
            .unwrap_or_default();
        let options = self.find_options_now();
        let (bad_pattern, matches) =
            match Self::find_matches_with(&content, &self.find_query, &options) {
                Ok(m) => (false, m),
                Err(_) => (true, Vec::new()),
            };
        self.find_matches = matches;
        // All-sheets scope: one flat list in reading order, capped.
        if self.find_all_sheets && !bad_pattern && !self.find_query.trim().is_empty() {
            let mut global = Vec::new();
            'sheets: for (i, sheet) in self.sheets.iter().enumerate() {
                if sheet.trashed {
                    continue;
                }
                if let Ok(found) =
                    Self::find_matches_with(&sheet.content, &self.find_query, &options)
                {
                    for (s, e) in found {
                        global.push((i, s, e));
                        if global.len() >= FIND_MATCH_LIMIT {
                            break 'sheets;
                        }
                    }
                }
            }
            self.find_global = global;
        } else {
            self.find_global.clear();
        }
        let all_scope = self.find_all_sheets;
        let n = self.find_matches.len();
        let total = if all_scope {
            self.find_global.len()
        } else {
            self.find_matches.len()
        };
        if total == 0 {
            self.find_index = 0;
            self.find_global_index = 0;
        } else {
            self.find_index = self
                .find_index
                .min(self.find_matches.len().saturating_sub(1));
            self.find_global_index = self.find_global_index.min(total - 1);
        }

        let field = egui::Id::unique("find_field");
        let replace_field = egui::Id::unique("find_replace_field");
        let focused = ui.ctx().memory(|m| m.focused());
        if focused != Some(field) && focused != Some(replace_field) {
            ui.memory_mut(|m| m.request_focus(field));
        }
        // Cmd+Z undoes the last replace while one is pending.
        let mut do_undo = false;
        ui.input(|i| {
            do_undo = i.raw.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Z,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.command && !modifiers.shift
                )
            }) && self.find_undo.as_ref().is_some_and(|u| {
                u.sel == sel && self.sheets.get(sel).is_some_and(|s| s.content == u.after)
            });
        });
        if do_undo {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        }

        let mut go_prev = false;
        let mut go_next = false;
        let mut do_replace = false;
        let mut do_replace_all = false;
        let mut close = false;
        let mut scope_changed = false;

        // Row 1: the query, where we are, and movement.
        ui.horizontal(|ui| {
            let query_width = (ui.available_width() - 190.0).clamp(140.0, 320.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.find_query)
                    .id(field)
                    .hint_text(if all_scope {
                        "Find in all sheets"
                    } else {
                        "Find in sheet"
                    })
                    .desired_width(query_width),
            );
            if resp.changed() {
                self.find_index = 0;
                self.find_global_index = 0;
                self.find_scroll = true;
            }
            let position = if self.find_query.trim().is_empty() {
                String::new()
            } else if bad_pattern {
                "Bad pattern".to_string()
            } else if total == 0 {
                "No matches".to_string()
            } else {
                let index = if all_scope {
                    self.find_global_index
                } else {
                    self.find_index
                };
                format!("{} of {total}", index + 1)
            };
            ui.label(RichText::new(position).small().color(if bad_pattern {
                self.theme.accent()
            } else {
                self.theme.text_dim()
            }));
            if ui
                .add_enabled(
                    total > 0,
                    egui::Button::new(RichText::new(icon::ARROW_UP).size(14.0)),
                )
                .on_hover_text("Previous match (Shift+Enter)")
                .clicked()
            {
                go_prev = true;
            }
            if ui
                .add_enabled(
                    total > 0,
                    egui::Button::new(RichText::new(icon::ARROW_DOWN).size(14.0)),
                )
                .on_hover_text("Next match (Enter)")
                .clicked()
            {
                go_next = true;
            }
            if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                close = true;
            }
        });

        // Row 2: scope, then each switch named.
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Search in")
                    .size(9.5)
                    .color(self.theme.text_faint()),
            );
            egui::Frame::new()
                .fill(self.theme.bg_sheets_header())
                .corner_radius(5.0)
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (label, all) in [("This sheet", false), ("All sheets", true)] {
                        let on = self.find_all_sheets == all;
                        let button =
                            egui::Button::new(RichText::new(label).size(9.5).color(if on {
                                self.theme.accent()
                            } else {
                                self.theme.text_dim()
                            }))
                            .frame(on)
                            .fill(if on {
                                self.theme.accent_soft()
                            } else {
                                Color32::TRANSPARENT
                            });
                        if ui
                            .add_sized([66.0, 22.0], button)
                            .on_hover_text(if all {
                                "Search every sheet"
                            } else {
                                "Search the open sheet"
                            })
                            .clicked()
                            && !on
                        {
                            self.find_all_sheets = all;
                            self.find_index = 0;
                            self.find_global_index = 0;
                            self.find_scroll = true;
                            scope_changed = true;
                        }
                    }
                });
            for (label, on, tip) in [
                ("Aa  Case", self.find_case, "Match case"),
                ("ab|  Word", self.find_whole_word, "Whole words only"),
                (
                    ".*  Regex",
                    self.find_regex,
                    "Regular expression (groups expand in Replace: $1)",
                ),
            ] {
                if ui
                    .selectable_label(on, RichText::new(label).size(9.5))
                    .on_hover_text(tip)
                    .clicked()
                {
                    if label.starts_with("Aa") {
                        self.find_case = !on;
                    } else if label.starts_with("ab|") {
                        self.find_whole_word = !on;
                    } else {
                        self.find_regex = !on;
                    }
                    self.find_index = 0;
                    self.find_global_index = 0;
                    self.find_scroll = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.find_replace_open, "Replace…")
                    .on_hover_text("Show the replace row")
                    .clicked()
                {
                    self.find_replace_open = !self.find_replace_open;
                }
            });
        });

        // Row 3 (on demand): replacement. It works in one sheet at a time.
        if self.find_replace_open {
            ui.horizontal(|ui| {
                let replace_width = (ui.available_width() - 200.0).clamp(140.0, 320.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.find_replace)
                        .id(replace_field)
                        .hint_text("Replace with")
                        .desired_width(replace_width),
                );
                let ready = !all_scope && total > 0;
                if ui
                    .add_enabled(ready, egui::Button::new("Replace"))
                    .on_hover_text(if all_scope {
                        "Replace works in one sheet; choose This sheet"
                    } else {
                        "Replace the current match and move to the next (⌘Z undoes)"
                    })
                    .clicked()
                {
                    do_replace = true;
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Replace all"))
                    .on_hover_text(if all_scope {
                        "Replace works in one sheet; choose This sheet"
                    } else {
                        "Replace every match in this sheet (⌘Z undoes)"
                    })
                    .clicked()
                {
                    do_replace_all = true;
                }
            });
        }

        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let shift = ui.input(|i| i.modifiers.shift);
        if enter && shift {
            go_prev = true;
        } else if enter {
            go_next = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }

        if (go_prev || go_next) && total > 0 {
            if all_scope {
                self.find_global_index = if go_prev {
                    self.find_global_index.checked_sub(1).unwrap_or(total - 1)
                } else {
                    (self.find_global_index + 1) % total
                };
                self.select_global_find_match(ui.ctx());
            } else if n > 0 {
                self.find_index = if go_prev {
                    self.find_index.checked_sub(1).unwrap_or(n - 1)
                } else {
                    (self.find_index + 1) % n
                };
                self.select_find_match(ui.ctx(), sel);
            }
            self.find_scroll = true;
        }
        if scope_changed && all_scope && total > 0 {
            self.select_global_find_match(ui.ctx());
        }
        if do_replace && !all_scope && n > 0 {
            self.do_find_replace(ui.ctx(), sel, false);
        }
        if do_replace_all && !all_scope && n > 0 {
            self.do_find_replace(ui.ctx(), sel, true);
        }
        if do_undo {
            self.undo_find_replace(ui.ctx(), sel);
        }
        if close {
            self.close_find(ui.ctx(), sel);
        }
    }
}
