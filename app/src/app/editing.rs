//! Editing the sheet body: list continuation and nesting, inline markup
//! commands, the editor widget itself, and titles/links from the text.

use egui::{Color32, FontId, RichText, Vec2};

use crate::icons as icon;

use crate::{grammar, screenshot_deterministic, GrammarAction, MarkupKind, SystemTime, WritingApp};

impl WritingApp {
    /// Handle Return inside a list: continue the item, or end the list when
    /// the current item is empty. Returns the new text plus the new cursor
    /// position as a char index. Returns `None` for non-list lines so the
    /// editor keeps its normal behaviour.
    pub(crate) fn handle_list_enter(text: &str, char_idx: usize) -> Option<(String, usize)> {
        let total_chars = text.chars().count();
        let char_idx = char_idx.min(total_chars);
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        let line_start = text[..byte_idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end_rel = text[byte_idx..]
            .find('\n')
            .map(|p| byte_idx + p)
            .unwrap_or(text.len());
        let line = &text[line_start..line_end_rel];
        let indent_len = line.len() - line.trim_start().len();
        let indent = &line[..indent_len];
        let after_indent = &line[indent_len..];

        // Detect the list marker and the marker to use for the next item.
        let mut marker_len = 0;
        let mut next_marker: Option<String> = None;
        for prefix in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
            if let Some(_rest) = after_indent.strip_prefix(prefix) {
                marker_len = prefix.len();
                next_marker = Some(if prefix == "- [x] " || prefix == "- [X] " {
                    "- [ ] ".to_string()
                } else {
                    prefix.to_string()
                });
                break;
            }
        }
        if marker_len == 0 {
            // Numbered item like `12. ` — continue with the next number.
            let mut digits = 0;
            for c in after_indent.chars() {
                if c.is_ascii_digit() {
                    digits += c.len_utf8();
                } else {
                    break;
                }
            }
            if digits > 0 && after_indent[digits..].starts_with(". ") {
                let n: usize = after_indent[..digits].parse().unwrap_or(0);
                marker_len = digits + 2;
                next_marker = Some(format!("{}. ", n.saturating_add(1)));
            }
        }
        let next_marker = next_marker?;
        let marker_end = indent_len + marker_len;
        let rest = &line[marker_end.min(line.len())..];

        let mut out = String::with_capacity(text.len() + next_marker.len() + 2);
        out.push_str(&text[..line_start]);
        let new_cursor: usize;
        if rest.trim().is_empty() {
            // Empty item: drop the marker, new line stays plain.
            out.push_str(indent);
            out.push('\n');
            out.push_str(indent);
            new_cursor = text[..line_start].chars().count() + indent.chars().count() * 2 + 1;
        } else {
            // Split the item at the cursor (clamped past the marker).
            let mut split = byte_idx.saturating_sub(line_start);
            if split < marker_end {
                split = marker_end;
            }
            if split > line.len() {
                split = line.len();
            }
            let left = &line[..split];
            let right = &line[split..];
            out.push_str(left);
            out.push('\n');
            out.push_str(indent);
            out.push_str(&next_marker);
            new_cursor = (text[..line_start].to_string() + left + "\n" + indent + &next_marker)
                .chars()
                .count();
            out.push_str(right);
        }
        out.push_str(&text[line_end_rel..]);
        Some((out, new_cursor))
    }

    /// Tab / Shift-Tab on a list item: nest (two spaces) or unnest it.
    /// Shift-Tab also works on any indented line. Returns the new text plus
    /// the new caret (char) index, or `None` to let egui handle the key.
    pub(crate) fn handle_list_tab(
        text: &str,
        char_idx: usize,
        outdent: bool,
    ) -> Option<(String, usize)> {
        let total_chars = text.chars().count();
        let char_idx = char_idx.min(total_chars);
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        let line_start = text[..byte_idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end_rel = text[byte_idx..]
            .find('\n')
            .map(|p| byte_idx + p)
            .unwrap_or(text.len());
        let line = &text[line_start..line_end_rel];
        let indent_len = line.len() - line.trim_start().len();
        let after_indent = &line[indent_len..];
        let line_chars_before = text[..line_start].chars().count();
        if outdent {
            // One level is a tab or up to two spaces (our nest unit).
            let remove: usize = if line.starts_with('\t') {
                1
            } else {
                let spaces = line.chars().take_while(|c| *c == ' ').count().min(2);
                if spaces == 0 {
                    return None;
                }
                spaces
            };
            let remove_bytes: usize = line.chars().take(remove).map(|c| c.len_utf8()).sum();
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..line_start]);
            out.push_str(&line[remove_bytes..]);
            out.push_str(&text[line_end_rel..]);
            let caret_in_line = char_idx - line_chars_before;
            let new_caret = line_chars_before + caret_in_line.saturating_sub(remove);
            Some((out, new_caret))
        } else {
            let is_list = ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "]
                .iter()
                .any(|p| after_indent.starts_with(p))
                || Self::numbered_marker(after_indent).is_some();
            if !is_list {
                return None;
            }
            let mut out = String::with_capacity(text.len() + 2);
            out.push_str(&text[..line_start]);
            out.push_str("  ");
            out.push_str(&text[line_start..]);
            Some((out, char_idx + 2))
        }
    }

    pub(crate) fn inferred_title(content: &str) -> String {
        for line in content.lines() {
            let mut t = line.trim();
            if t.is_empty() {
                continue;
            }
            // Image lines never become the title.
            if Self::is_image_line(t) {
                continue;
            }
            for prefix in [
                "# ", "## ", "### ", "> ", "- [ ] ", "- [x] ", "- [X] ", "- ", "* ",
            ] {
                if let Some(rest) = t.strip_prefix(prefix) {
                    t = rest.trim_start();
                    break;
                }
            }
            let clean = t
                .replace("**", "")
                .replace("__", "")
                .replace('*', "")
                .trim()
                .to_string();
            if clean.is_empty() {
                continue;
            }
            if clean.chars().count() > 60 {
                let trunc: String = clean.chars().take(57).collect();
                if let Some(pos) = trunc.rfind(' ') {
                    return format!("{}…", &trunc[..pos]);
                }
                return format!("{trunc}…");
            }
            return clean;
        }
        "Untitled".to_string()
    }

    pub(crate) fn url_at_char(text: &str, char_idx: usize) -> Option<String> {
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        // markdown links [text](url)
        let mut search = 0;
        while search < text.len() {
            let Some(open_rel) = text[search..].find('[') else {
                break;
            };
            let open = search + open_rel;
            let Some(close_b_rel) = text[open..].find(']') else {
                break;
            };
            let close_b = open + close_b_rel;
            if text[close_b..].starts_with("](") {
                if let Some(close_p_rel) = text[close_b + 2..].find(')') {
                    let close_p = close_b + 2 + close_p_rel;
                    if byte_idx >= open && byte_idx <= close_p + 1 {
                        let url = &text[close_b + 2..close_p];
                        if url.is_empty() {
                            return None;
                        }
                        if url.starts_with("http://") || url.starts_with("https://") {
                            return Some(url.to_string());
                        }
                        if url.starts_with("www.") {
                            return Some(format!("https://{url}"));
                        }
                        return Some(url.to_string());
                    }
                    search = close_p + 1;
                    continue;
                }
            }
            search = open + 1;
        }
        // bare urls
        for prefix in ["https://", "http://", "www."] {
            let mut from = 0;
            while let Some(rel) = text[from..].find(prefix) {
                let start = from + rel;
                let mut end = start + prefix.len();
                for c in text[start + prefix.len()..].chars() {
                    if c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '<' | '>') {
                        break;
                    }
                    end += c.len_utf8();
                }
                if end > start + prefix.len() + 1 && byte_idx >= start && byte_idx <= end {
                    let url = &text[start..end];
                    if url.starts_with("www.") {
                        return Some(format!("https://{url}"));
                    }
                    return Some(url.to_string());
                }
                from = end.max(start + 1);
                if from >= text.len() {
                    break;
                }
            }
        }
        None
    }

    /// Apply one markup action to a character range. Returns the new text
    /// and the selection to restore afterwards. Inline actions keep the
    /// selected words selected; links select the placeholder URL; line
    /// actions (heading, quote) keep the touched lines selected.
    pub(crate) fn apply_markup(
        content: &str,
        start: usize,
        end: usize,
        kind: MarkupKind,
    ) -> (String, usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let n = chars.len();
        let a = start.min(end).min(n);
        let b = start.max(end).min(n);
        if a == b {
            return (content.to_string(), a, b);
        }
        let byte_at = |ci: usize| {
            if ci >= n {
                content.len()
            } else {
                content
                    .char_indices()
                    .nth(ci)
                    .map(|(byte, _)| byte)
                    .unwrap_or(content.len())
            }
        };
        let bs = byte_at(a);
        let be = byte_at(b);
        let before = &content[..bs];
        let after = &content[be..];
        let selected = &content[bs..be];

        match kind {
            MarkupKind::Bold => {
                if before.ends_with("**") && after.starts_with("**") {
                    (
                        format!("{}{}{}", &content[..bs - 2], selected, &content[be + 2..]),
                        a.saturating_sub(2),
                        b.saturating_sub(2),
                    )
                } else {
                    (format!("{before}**{selected}**{after}"), a + 2, b + 2)
                }
            }
            MarkupKind::Italic => {
                if before.ends_with('*')
                    && !before.ends_with("**")
                    && after.starts_with('*')
                    && !after.starts_with("**")
                {
                    (
                        format!("{}{}{}", &content[..bs - 1], selected, &content[be + 1..]),
                        a.saturating_sub(1),
                        b.saturating_sub(1),
                    )
                } else {
                    (format!("{before}*{selected}*{after}"), a + 1, b + 1)
                }
            }
            MarkupKind::Code => {
                if before.ends_with('`') && after.starts_with('`') {
                    (
                        format!("{}{}{}", &content[..bs - 1], selected, &content[be + 1..]),
                        a.saturating_sub(1),
                        b.saturating_sub(1),
                    )
                } else if selected.contains('\n') {
                    (format!("{before}```\n{selected}\n```{after}"), a + 4, b + 4)
                } else {
                    (format!("{before}`{selected}`{after}"), a + 1, b + 1)
                }
            }
            MarkupKind::Link => {
                let prefix = "[";
                let middle = "](";
                let url = "https://";
                let inserted = format!("{prefix}{selected}{middle}{url})");
                let url_start =
                    a + prefix.chars().count() + selected.chars().count() + middle.chars().count();
                (
                    format!("{before}{inserted}{after}"),
                    url_start,
                    url_start + url.chars().count(),
                )
            }
            MarkupKind::Heading | MarkupKind::Quote => {
                let marker = if matches!(kind, MarkupKind::Heading) {
                    "# "
                } else {
                    "> "
                };
                let marker_char = marker.trim();
                let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
                let line_end = after.find('\n').map(|i| be + i).unwrap_or(content.len());
                let block = &content[line_start..line_end];
                let mut lines: Vec<String> = block.split('\n').map(str::to_string).collect();
                let all_marked = lines
                    .iter()
                    .filter(|line| !line.trim().is_empty())
                    .all(|line| line.trim_start().starts_with(marker_char));
                for line in &mut lines {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let indent_len = line.len() - line.trim_start().len();
                    let indent = line[..indent_len].to_string();
                    let rest = line[indent_len..].to_string();
                    if all_marked {
                        if let Some(stripped) = rest.strip_prefix(marker_char) {
                            *line = format!("{indent}{}", stripped.trim_start());
                        }
                    } else if !rest.starts_with(marker_char) {
                        *line = format!("{indent}{marker}{rest}");
                    }
                }
                let new_block = lines.join("\n");
                let start_char = content[..line_start].chars().count();
                (
                    format!(
                        "{}{}{}",
                        &content[..line_start],
                        new_block,
                        &content[line_end..]
                    ),
                    start_char,
                    start_char + new_block.chars().count(),
                )
            }
        }
    }

    /// Editor (with margin `#` markers and the custom caret overlay)
    /// for a single sheet. `fill` stretches it to the available size in
    /// single-sheet mode; in the multi-sheet view each editor keeps its
    /// natural height so all selected sheets share one scroll view.
    pub(crate) fn edit_sheet_body(&mut self, ui: &mut egui::Ui, sel: usize, fill: bool) {
        let mut pending_url: Option<String> = None;
        let mut pending_grammar: Option<GrammarAction> = None;
        let mut markup_action: Option<MarkupKind> = None;
        let mut markup_selection: Option<(usize, usize)> = None;
        let mut open_table_editor = false;
        let mut edited = false;
        // Lint before interacting: hash-gated, so unchanged text costs
        // nothing and squiggles are ready for the overlay below.
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let base_size = self.editor_font_size;
        let theme = self.theme;
        let editor = self.editor_font(ui.ctx(), base_size);
        // Image paste: Cmd+V with the editor focused tries the system
        // clipboard first; plain text falls through to egui untouched.
        // Resolve the UUID-based id before borrowing the sheet mutably.
        let edit_id = self.editor_widget_id(sel);
        let paste_id = edit_id;
        let paste_pressed = ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::V))
            && ui.ctx().memory(|m| m.has_focus(paste_id));
        if let Some(sheet) = self.sheets.get_mut(sel) {
            // List behaviour: Return continues the item, and
            // Return on an empty item ends the list.
            let enter_plain =
                ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Enter));
            if enter_plain && ui.ctx().memory(|m| m.has_focus(edit_id)) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        if range.primary.index == range.secondary.index {
                            if let Some((next, cursor)) =
                                Self::handle_list_enter(&sheet.content, range.primary.index.0)
                            {
                                ui.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                                });
                                sheet.content = next;
                                let mut c = range.primary;
                                c.index = cursor.into();
                                c.prefer_next_row = true;
                                let mut state = state;
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                            }
                        }
                    }
                }
            }
            // List behaviour: Tab nests the item, Shift-Tab unnests it.
            // Anything unhandled falls through to egui (tab char / outdent).
            let tab_plain = ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Tab));
            let shift_tab = ui
                .input(|i| i.modifiers == egui::Modifiers::SHIFT && i.key_pressed(egui::Key::Tab));
            if (tab_plain || shift_tab) && ui.ctx().memory(|m| m.has_focus(edit_id)) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        if range.primary.index == range.secondary.index {
                            if let Some((next, cursor)) = Self::handle_list_tab(
                                &sheet.content,
                                range.primary.index.0,
                                shift_tab,
                            ) {
                                ui.input_mut(|i| {
                                    i.consume_key(
                                        if shift_tab {
                                            egui::Modifiers::SHIFT
                                        } else {
                                            egui::Modifiers::NONE
                                        },
                                        egui::Key::Tab,
                                    );
                                });
                                sheet.content = next;
                                let mut c = range.primary;
                                c.index = cursor.into();
                                c.prefer_next_row = true;
                                let mut state = state;
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                            }
                        }
                    }
                }
            }
            // Focus mode: dim everything outside the caret's paragraph.
            // Computed eagerly: the TextEdit below borrows the sheet
            // mutably, which the layouter closure cannot do.
            // No cursor yet (fresh open, never clicked): fall back to
            // the top so focus mode still has an active paragraph.
            let focus_range = if self.focus_mode {
                let at = egui::TextEdit::load_state(ui.ctx(), edit_id)
                    .and_then(|st| st.cursor.char_range())
                    .map(|r| r.primary.index.0)
                    .unwrap_or(0);
                Some(Self::focus_scope_range(
                    &sheet.content,
                    at,
                    self.focus_scope,
                ))
            } else {
                None
            };
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                Self::markdown_layouter(
                    ui,
                    text.as_str(),
                    wrap_width,
                    base_size,
                    theme,
                    editor.clone(),
                    focus_range,
                )
            };
            let avail = ui.available_size();
            let edit = egui::TextEdit::multiline(&mut sheet.content)
            .font(editor.clone())
            .desired_rows(24)
            .frame(egui::Frame::NONE)
            .clip_text(false)
            .desired_width(f32::INFINITY)
            .layouter(&mut layouter)
            .id(edit_id)
            .hint_text("Write in Markdown... The first line becomes the title. Ctrl+click a link to open it.");
            // `min_size` keeps the single-sheet editor filling the viewport
            // while still letting it grow with long content (unlike
            // `add_sized`, which would pin it to exactly the viewport size).
            let edit = if fill { edit.min_size(avail) } else { edit };
            // Use the real `TextEdit` output galley for every overlay below.
            // Re-laying out here with a re-measured width produced a subtly
            // different galley (different wrap points), so the caret drifted
            // further the longer the paragraph got.
            let output = edit.show(ui);
            let resp = &output.response;
            let galley = output.galley.clone();
            let galley_pos = output.galley_pos;
            // Selection markup bar, pinned to the bottom of the editor
            // viewport (Ulysses-style). The last selection is retained for
            // the click frame, because clicking a button gives the bar
            // keyboard focus before the button itself is handled.
            let sel_state_id = egui::Id::new(("markup-selection", sel));
            let bar_rect_id = egui::Id::new(("markup-bar-rect", sel));
            let stored_rect = ui.data_mut(|d| d.get_temp::<egui::Rect>(bar_rect_id));
            let stored_selection = ui.data_mut(|d| d.get_temp::<(usize, usize)>(sel_state_id));
            let pointer_over_bar = ui
                .ctx()
                .pointer_latest_pos()
                .is_some_and(|p| stored_rect.is_some_and(|r| r.expand(4.0).contains(p)));
            let editor_focused =
                ui.ctx().memory(|m| m.has_focus(edit_id)) && ui.ctx().input(|i| i.focused);
            let current_selection = output.cursor_range.and_then(|range| {
                let selected = range.as_sorted_char_range();
                (selected.start != selected.end).then_some((selected.start.0, selected.end.0))
            });
            let show_selection = if editor_focused {
                if let Some(range) = current_selection {
                    ui.data_mut(|d| d.insert_temp(sel_state_id, range));
                    Some(range)
                } else {
                    ui.data_mut(|d| {
                        d.remove::<egui::Rect>(bar_rect_id);
                        d.remove::<(usize, usize)>(sel_state_id);
                    });
                    None
                }
            } else if pointer_over_bar {
                stored_selection
            } else {
                ui.data_mut(|d| {
                    d.remove::<egui::Rect>(bar_rect_id);
                    d.remove::<(usize, usize)>(sel_state_id);
                });
                None
            };
            if let Some(selection) = show_selection {
                markup_selection = Some(selection);
                let viewport = ui.clip_rect();
                let pos = egui::Pos2::new(viewport.center().x, viewport.bottom() - 14.0);
                let bar = egui::Area::new(egui::Id::new(("markup-bar", sel)))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos)
                    .pivot(egui::Align2::CENTER_BOTTOM)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(theme.card_selected())
                            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                            .corner_radius(18.0)
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 3],
                                blur: 10,
                                spread: 0,
                                color: Color32::from_black_alpha(24),
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (glyph, kind) in [
                                        (icon::TEXT_B, MarkupKind::Bold),
                                        (icon::TEXT_ITALIC, MarkupKind::Italic),
                                        (icon::TEXT_H_ONE, MarkupKind::Heading),
                                        (icon::LINK, MarkupKind::Link),
                                        (icon::QUOTES, MarkupKind::Quote),
                                        (icon::CODE, MarkupKind::Code),
                                    ] {
                                        let button = egui::Button::new(
                                            RichText::new(glyph)
                                                .size(15.0)
                                                .color(theme.text_main()),
                                        )
                                        .frame(false);
                                        if ui
                                            .add_sized([26.0, 24.0], button)
                                            .on_hover_text(match kind {
                                                MarkupKind::Bold => "Bold",
                                                MarkupKind::Italic => "Italic",
                                                MarkupKind::Heading => "Heading",
                                                MarkupKind::Link => "Link",
                                                MarkupKind::Quote => "Quote",
                                                MarkupKind::Code => "Code",
                                            })
                                            .clicked()
                                        {
                                            markup_action = Some(kind);
                                        }
                                    }
                                    let table_button = egui::Button::new(
                                        RichText::new(icon::TABLE)
                                            .size(15.0)
                                            .color(theme.text_main()),
                                    )
                                    .frame(false);
                                    if ui
                                        .add_sized([26.0, 24.0], table_button)
                                        .on_hover_text("Table editor")
                                        .clicked()
                                    {
                                        open_table_editor = true;
                                    }
                                });
                            });
                    });
                ui.data_mut(|d| d.insert_temp(bar_rect_id, bar.response.rect));
            }
            if resp.changed() {
                sheet.modified = SystemTime::now();
                edited = true;
            }
            // Overlay pass: margin `#` markers plus a custom
            // fixed-height caret. The native caret is hidden
            // above because egui stretches it to the full row
            // height, which looks absurd on tall gap rows.
            {
                let marker_font = FontId::monospace(14.0 * base_size / 17.0);
                let marker_color = theme.ed_margin_mark();
                // First galley row of each `#`/`##`/`###` heading, plus the
                // margin markers of top-level lists and quotes (their layout
                // markers sit outside the text clip rect, so they are redrawn
                // here like the `#` markers). Found by walking the real
                // galley rows in lockstep with logical lines (wrapped rows
                // are consumed via `ends_with_newline`).
                let mut headings: Vec<(usize, usize)> = Vec::new();
                let mut margin_marks: Vec<(usize, String, Color32)> = Vec::new();
                {
                    let mut row_idx = 0usize;
                    let mut in_code = false;
                    for line in sheet.content.split_inclusive('\n') {
                        let start_row = row_idx;
                        while row_idx < galley.rows.len() {
                            let ends = galley.rows[row_idx].ends_with_newline;
                            row_idx += 1;
                            if ends {
                                break;
                            }
                            if !line.ends_with('\n') {
                                break;
                            }
                        }
                        let body = if line.ends_with('\n') {
                            &line[..line.len() - 1]
                        } else {
                            line
                        };
                        let trimmed = body.trim_start();
                        if trimmed.starts_with("```") {
                            in_code = !in_code;
                        } else if !in_code {
                            let mut level = 0;
                            for prefix in ["### ", "## ", "# "] {
                                if trimmed.starts_with(prefix) {
                                    level = prefix.trim().len();
                                    break;
                                }
                            }
                            let indented = body.len() != trimmed.len();
                            if level > 0 && !indented {
                                headings.push((start_row, level));
                            } else if !indented {
                                // Same order as the layouter: quote first,
                                // then bullets/tasks, then numbered.
                                if trimmed.strip_prefix("> ").is_some() {
                                    margin_marks.push((start_row, "> ".to_string(), marker_color));
                                } else {
                                    let mut found: Option<(&str, Color32)> = None;
                                    for prefix in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
                                        if trimmed.starts_with(prefix) {
                                            found = Some((
                                                prefix,
                                                Self::list_marker_color(prefix, theme),
                                            ));
                                            break;
                                        }
                                    }
                                    if found.is_none() {
                                        if let Some(m) = Self::numbered_marker(trimmed) {
                                            found = Some((m, Self::list_marker_color(m, theme)));
                                        }
                                    }
                                    if let Some((m, color)) = found {
                                        margin_marks.push((start_row, m.to_string(), color));
                                    }
                                }
                            }
                        }
                    }
                }
                for (r, level) in &headings {
                    if *r < galley.rows.len() {
                        let row = &galley.rows[*r].rect();
                        let y = galley_pos.y + (row.min.y + row.max.y) * 0.5;
                        let marks = "#".repeat(*level);
                        let x = galley_pos.x - 6.0;
                        ui.painter().text(
                            egui::Pos2::new(x, y),
                            egui::Align2::RIGHT_CENTER,
                            marks,
                            marker_font.clone(),
                            marker_color,
                        );
                    }
                }
                for (r, mark, color) in &margin_marks {
                    if let Some(row) = galley.rows.get(*r) {
                        let y = galley_pos.y + (row.rect().min.y + row.rect().max.y) * 0.5;
                        ui.painter().text(
                            egui::Pos2::new(galley_pos.x - 6.0, y),
                            egui::Align2::RIGHT_CENTER,
                            mark,
                            editor.clone(),
                            *color,
                        );
                    }
                }
                // Fixed-height caret at the text cursor. Position comes
                // from egui's own `pos_from_cursor` on the real galley, so
                // it always matches the true insertion point; only the
                // height is customised (native caret would stretch to the
                // full row height, absurd on tall gap rows).
                let editor_focused =
                    ui.ctx().memory(|m| m.has_focus(edit_id)) && ui.ctx().input(|i| i.focused);
                if editor_focused {
                    if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                        if let Some(cursor_range) = state.cursor.range(&galley) {
                            let caret_galley_rect = galley.pos_from_cursor(cursor_range.primary);
                            let screen_rect = caret_galley_rect.translate(galley_pos.to_vec2());
                            // Caret height follows the actual row fonts
                            // (taller on headings, normal elsewhere); blank
                            // gap rows have no glyphs, so fall back to base.
                            let row_nr = galley.layout_from_cursor(cursor_range.primary).row;
                            // The row already knows its height, including the
                            // section fonts that make heading rows taller.
                            let h = galley
                                .rows
                                .get(row_nr)
                                .map_or(base_size, |row| row.height());
                            let center = screen_rect.center();
                            let now: f64 = ui.ctx().input(|i| i.time);
                            let key = (sheet.content.len(), cursor_range.primary.index.0);
                            if key != self.caret_key {
                                self.caret_key = key;
                                self.caret_blink_start = now;
                            }
                            let phase = if screenshot_deterministic() {
                                0.0
                            } else {
                                (now - self.caret_blink_start) % 1.0
                            };
                            let visible = phase < 0.55;
                            if visible {
                                let rect = egui::Rect::from_center_size(center, Vec2::new(2.0, h));
                                ui.painter().rect_filled(rect, 0.0, theme.ed_caret());
                            }
                            ui.ctx().request_repaint_after_secs(if visible {
                                (0.55 - phase) as f32
                            } else {
                                (1.0 - phase) as f32
                            });
                        }
                    }
                }
                // Typewriter scrolling keeps the caret line centered.
                // Mouse-wheel scrolling is left alone until the caret
                // moves again.
                if !self.typewriter {
                    self.typewriter_last = None;
                } else if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    let at = state
                        .cursor
                        .char_range()
                        .map(|r| r.primary.index.0)
                        .unwrap_or(0);
                    use egui::text::CCursor;
                    let row = galley.layout_from_cursor(CCursor::new(at)).row;
                    let key = (sel, row);
                    if self.typewriter_last != Some(key) {
                        self.typewriter_last = Some(key);
                        if let Some(r) = galley.rows.get(row) {
                            ui.scroll_to_rect(
                                egui::Rect::from_min_max(
                                    galley_pos + r.rect().min.to_vec2(),
                                    galley_pos + r.rect().max.to_vec2(),
                                ),
                                Some(egui::Align::Center),
                            );
                        }
                    }
                }
                // In-document find highlights: wash every hit, stronger
                // current match. Painted under the grammar squiggles.
                if self.find_open && sel == self.selected_sheet && !self.find_matches.is_empty() {
                    let n = self.find_matches.len();
                    let cur = self.find_index.min(n - 1);
                    for (i, &(s, e)) in self.find_matches.iter().enumerate() {
                        let fill = if i == cur {
                            theme.accent().linear_multiply(0.35)
                        } else {
                            theme.accent_soft()
                        };
                        for r in Self::find_highlight_rects(&galley, galley_pos, s, e) {
                            ui.painter().rect_filled(r, 2.0, fill);
                        }
                    }
                    if self.find_scroll {
                        if let Some(&(s, e)) = self.find_matches.get(cur) {
                            let rects = Self::find_highlight_rects(&galley, galley_pos, s, e);
                            if let Some(r) = rects.first() {
                                ui.scroll_to_rect(*r, Some(egui::Align::Center));
                            }
                        }
                        self.find_scroll = false;
                    }
                }
                // Grammar squiggles plus the fix popup. Issues are cached
                // per sheet (hash-gated in `refresh_grammar_for_sheets`), so
                // this pass is pure painting plus one caret lookup.
                let mut grammar_action: Option<GrammarAction> = None;
                if self.grammar.enabled {
                    let issues = Self::grammar_inline_issues(&self.grammar, sel);
                    for issue in &issues {
                        let color = match issue.kind {
                            grammar::IssueKind::Spelling => theme.grammar_spelling(),
                            _ => theme.grammar_issue(),
                        };
                        for (a, b) in
                            Self::grammar_underline(&galley, galley_pos, issue.start, issue.end)
                        {
                            let mut pts = vec![a];
                            let mut x = a.x + 3.0;
                            let mut up = false;
                            while x < b.x {
                                pts.push(egui::pos2(x, a.y + if up { 0.0 } else { 1.5 }));
                                x += 3.0;
                                up = !up;
                            }
                            pts.push(egui::pos2(b.x, a.y));
                            ui.painter().line(pts, egui::Stroke::new(1.0, color));
                        }
                    }
                    // Fix popup when the caret sits inside a flagged span.
                    if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                        if let Some(range) = state.cursor.char_range() {
                            if range.primary.index == range.secondary.index {
                                let at = range.primary.index;
                                if let Some(hit) = issues
                                    .iter()
                                    .find(|i| i.start <= at.0 && at.0 <= i.end)
                                    .cloned()
                                {
                                    let caret_rect =
                                        galley.pos_from_cursor(egui::text::CCursor::new(at));
                                    let anchor = egui::pos2(
                                        galley_pos.x + caret_rect.center().x + 8.0,
                                        galley_pos.y + caret_rect.max.y + 4.0,
                                    );
                                    egui::Area::new(egui::Id::new(("grammar-popup", sel)))
                                        .order(egui::Order::Tooltip)
                                        .fixed_pos(anchor)
                                        .show(ui.ctx(), |ui| {
                                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                                ui.set_max_width(300.0);
                                                ui.label(
                                                    RichText::new(hit.message.clone()).small(),
                                                );
                                                for s in &hit.suggestions {
                                                    let label = match s {
                                                        grammar::AppliedSuggestion::Replace(t) => {
                                                            format!(
                                                                "→ {}",
                                                                Self::truncate_suggestion(t)
                                                            )
                                                        }
                                                        grammar::AppliedSuggestion::InsertAfter(
                                                            t,
                                                        ) => {
                                                            format!(
                                                                "+ {}",
                                                                Self::truncate_suggestion(t)
                                                            )
                                                        }
                                                        grammar::AppliedSuggestion::Remove => {
                                                            "Remove".to_string()
                                                        }
                                                    };
                                                    if ui.button(label).clicked() {
                                                        grammar_action =
                                                            Some(GrammarAction::Apply {
                                                                sheet: sel,
                                                                start: hit.start,
                                                                end: hit.end,
                                                                suggestion: s.clone(),
                                                            });
                                                    }
                                                }
                                                ui.horizontal(|ui| {
                                                    if ui.small_button("Ignore").clicked() {
                                                        grammar_action =
                                                            Some(GrammarAction::Ignore {
                                                                message: hit.message.clone(),
                                                                covered: hit.covered.clone(),
                                                            });
                                                    }
                                                    if hit.kind == grammar::IssueKind::Spelling
                                                        && Self::is_single_word(&hit.covered)
                                                    {
                                                        if ui
                                                            .small_button("Add to dictionary")
                                                            .clicked()
                                                        {
                                                            grammar_action =
                                                                Some(GrammarAction::LearnWord(
                                                                    hit.covered.clone(),
                                                                ));
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                }
                            }
                        }
                    }
                }
                if let Some(action) = grammar_action {
                    pending_grammar = Some(action);
                }
            }
            if resp.clicked() && ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        pending_url = Self::url_at_char(&sheet.content, range.primary.index.0);
                    }
                }
            }
            if let (Some(kind), Some((a, b))) = (markup_action, markup_selection) {
                let (next, new_start, new_end) = Self::apply_markup(&sheet.content, a, b, kind);
                if next != sheet.content {
                    sheet.content = next;
                    sheet.modified = SystemTime::now();
                    edited = true;
                }
                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(new_start),
                        egui::text::CCursor::new(new_end),
                    )));
                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                ui.ctx().memory_mut(|m| m.request_focus(edit_id));
            }
        }
        if open_table_editor {
            self.open_table_editor(ui.ctx());
        }
        if edited {
            // Typing is the hot path: coalesce keystrokes instead of
            // rewriting the whole library on every frame.
            self.schedule_save();
        }
        if paste_pressed && self.paste_clipboard_image(ui.ctx()) {
            let mods = ui.input(|i| i.modifiers);
            ui.input_mut(|i| {
                i.consume_key(mods, egui::Key::V);
            });
        }
        if let Some(url) = pending_url {
            if !self.follow_internal_link(ui.ctx(), sel, &url) {
                // Only web/mail links are handed to the OS; `file:`,
                // `javascript:` and custom URI schemes are refused.
                let safe = url::Url::parse(&url)
                    .map(|u| matches!(u.scheme(), "http" | "https" | "mailto"))
                    .unwrap_or(false);
                if safe {
                    ui.ctx().open_url(egui::OpenUrl::same_tab(url.clone()));
                    self.status = format!("Opened link {url}");
                } else {
                    self.status = "Only web links can be opened".to_string();
                }
            }
        }
        if let Some(action) = pending_grammar {
            match action {
                GrammarAction::Apply {
                    sheet,
                    start,
                    end,
                    suggestion,
                } => {
                    self.apply_grammar_suggestion(ui.ctx(), sheet, start, end, &suggestion);
                }
                GrammarAction::Ignore { message, covered } => {
                    self.grammar.ignored.insert((message, covered));
                    // Drop the cached pass so the flag vanishes now.
                    self.grammar.cache.remove(&sel);
                    self.grammar.generation += 1;
                }
                GrammarAction::LearnWord(word) => {
                    self.grammar.dict_removes.remove(&word);
                    self.grammar.dict_adds.insert(word);
                    self.grammar.cache.remove(&sel);
                    self.grammar.generation += 1;
                    self.save_library();
                    self.status = "Added to dictionary".to_string();
                }
            }
        }
    }

    // ---------------- history ----------------
}

impl WritingApp {
    /// Widget id of the main editor for `sel` (matches `edit_sheet_body`).
    /// Stable editor widget id for a sheet UUID. Keying by UUID (not the
    /// list index) keeps egui's cursor, scroll and undo state attached to
    /// the same sheet after a permanent delete or drag-reorder shifts the
    /// indices; otherwise Ctrl+Z could restore another sheet's text.
    pub(crate) fn editor_widget_id_for(sheet_id: &str) -> egui::Id {
        egui::Id::new(("central_markdown_editor", sheet_id))
    }

    /// Editor widget id for the sheet at `sel`.
    pub(crate) fn editor_widget_id(&self, sel: usize) -> egui::Id {
        match self.sheets.get(sel) {
            Some(sheet) => Self::editor_widget_id_for(&sheet.id),
            None => egui::Id::new(("central_markdown_editor", format!("missing-{sel}"))),
        }
    }

    /// Half a viewport of breathing room so the typewriter caret can
    /// actually reach the vertical center on the first and last lines.
    /// Must be called inside scroll content, where the clip rect is the
    /// visible viewport.
    pub(crate) fn typewriter_pad(ui: &mut egui::Ui) {
        ui.add_space((ui.clip_rect().height() / 2.0).max(0.0));
    }

    /// Content in a readable-measure column, centred in whatever space the pane
    /// has. Must be used where vertical space is already bounded (e.g. inside a
    /// scroll area); wrapping a bare panel collapses the content height.
    ///
    /// Narrower than the measure, the column fills the pane; wider, the spare
    /// space splits either side so the text keeps its place on the page instead
    /// of hugging the sheet list.
    pub(crate) fn measure_column(
        ui: &mut egui::Ui,
        max_w: f32,
        content: impl FnOnce(&mut egui::Ui),
    ) {
        let available = ui.available_width();
        let w = available.min(max_w);
        let pad = ((available - w) / 2.0).max(0.0);
        let rect = ui.available_rect_before_wrap();
        let inner = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad, rect.top()),
            egui::vec2(w, rect.height()),
        );
        // A bounded child rect, not a nested horizontal: the editor wraps to the
        // column, and a horizontal row would hand it the pane's width instead.
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_width(w);
            content(ui);
        });
    }
}
