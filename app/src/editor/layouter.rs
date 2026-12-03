//! The editor's markdown layouter: one galley with per-element styling, plus
//! the list-marker colours it uses.

use std::sync::Arc;

use egui::{Color32, FontId};

use crate::{ResolvedTheme, WritingApp};

impl WritingApp {
    pub(crate) fn markdown_layouter(
        ui: &egui::Ui,
        text: &str,
        wrap_width: f32,
        base_size: f32,
        theme: ResolvedTheme,
        editor: FontId,
        dim_outside: Option<(usize, usize)>,
    ) -> Arc<egui::Galley> {
        use egui::text::{LayoutJob, TextFormat};
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap_width;
        job.break_on_newline = true;

        let scale = base_size / 17.0;
        let base_color = theme.ed_text();
        let marker_color = theme.ed_marker();
        let heading_color = theme.text_bright();
        let code_color = theme.ed_code();
        let code_bg = theme.ed_code_bg();
        let quote_color = theme.ed_quote();
        let list_indent = 14.0 * scale;

        let base = TextFormat {
            font_id: editor.clone(),
            line_height: Some(base_size * 1.45),
            color: base_color,
            ..Default::default()
        };
        // `#` markers live in the left margin (negative x offset, unclipped)
        // so header text starts at the same x as body text.
        let marker_font = FontId::monospace(14.0 * scale);
        let (cw_hash, cw_space) = ui.fonts_mut(|f| {
            (
                f.glyph_width(&marker_font, '#'),
                f.glyph_width(&marker_font, ' '),
            )
        });

        fn append_inline(
            job: &mut LayoutJob,
            s: &str,
            base: &TextFormat,
            code_color: Color32,
            code_bg: Color32,
            theme: ResolvedTheme,
        ) {
            use egui::Stroke;
            let link_color = theme.accent();
            let link_url_color = theme.ed_link_url();
            let dim_bracket = TextFormat {
                font_id: base.font_id.clone(),
                color: theme.text_dim(),
                ..Default::default()
            };
            let dim_marker = TextFormat {
                font_id: base.font_id.clone(),
                color: theme.ed_dim2(),
                ..Default::default()
            };
            let bytes = s.as_bytes();
            let mut i = 0;
            let mut buf = String::new();
            let flush = |job: &mut LayoutJob, buf: &mut String, fmt: TextFormat| {
                if !buf.is_empty() {
                    job.append(std::mem::take(buf).as_str(), 0.0, fmt.clone());
                }
            };
            while i < s.len() {
                // Inline math: keep the source `$...$` characters in the
                // galley (offset mapping depends on it), but tint them like
                // math. Exports render the Unicode conversion.
                if bytes[i] == b'$' && !s[i..].starts_with("$$") {
                    if let Some(end) = s[i + 1..].find('$') {
                        let inner = &s[i + 1..i + 1 + end];
                        if inner.is_empty()
                            || inner.chars().next().is_some_and(|c| c.is_whitespace())
                            || inner.chars().last().is_some_and(|c| c.is_whitespace())
                        {
                            // Currency or prose, not math.
                            buf.push('$');
                            i += 1;
                            continue;
                        }
                        flush(job, &mut buf, base.clone());
                        job.append("$", 0.0, dim_marker.clone());
                        let mut fmt = base.clone();
                        fmt.italics = true;
                        fmt.color = theme.ed_italic();
                        job.append(inner, 0.0, fmt);
                        job.append("$", 0.0, dim_marker.clone());
                        i += end + 2;
                        continue;
                    }
                }
                // markdown link [text](url)
                if bytes[i] == b'[' {
                    let rest = &s[i..];
                    if let Some(close_b) = rest.find(']') {
                        if rest[close_b..].starts_with("](") {
                            if let Some(close_p_rel) = rest[close_b + 2..].find(')') {
                                let link_text = &rest[1..close_b];
                                let url = &rest[close_b + 2..close_b + 2 + close_p_rel];
                                flush(job, &mut buf, base.clone());
                                job.append("[", 0.0, dim_bracket.clone());
                                job.append(
                                    link_text,
                                    0.0,
                                    TextFormat {
                                        font_id: base.font_id.clone(),
                                        color: link_color,
                                        underline: Stroke::new(1.0, link_color),
                                        ..Default::default()
                                    },
                                );
                                job.append("](", 0.0, dim_bracket.clone());
                                job.append(
                                    url,
                                    0.0,
                                    TextFormat {
                                        font_id: base.font_id.clone(),
                                        color: link_url_color,
                                        underline: Stroke::new(1.0, link_url_color),
                                        ..Default::default()
                                    },
                                );
                                job.append(")", 0.0, dim_bracket.clone());
                                i += close_b + 2 + close_p_rel + 1;
                                continue;
                            }
                        }
                    }
                }
                // bare URL http(s)://... or www....
                let rest = &s[i..];
                let mut url_len = 0;
                for prefix in ["https://", "http://", "www."] {
                    if rest.starts_with(prefix) {
                        let mut len = prefix.len();
                        for c in rest[prefix.len()..].chars() {
                            if c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '<' | '>')
                            {
                                break;
                            }
                            len += c.len_utf8();
                        }
                        if len > prefix.len() + 1 {
                            url_len = len;
                        }
                        break;
                    }
                }
                if url_len > 0 {
                    flush(job, &mut buf, base.clone());
                    job.append(
                        &rest[..url_len],
                        0.0,
                        TextFormat {
                            font_id: base.font_id.clone(),
                            color: link_color,
                            underline: Stroke::new(1.0, link_color),
                            ..Default::default()
                        },
                    );
                    i += url_len;
                    continue;
                }
                // inline code `...` — muted backticks, monospace code fill
                if bytes[i] == b'`' {
                    if let Some(end) = s[i + 1..].find('`') {
                        flush(job, &mut buf, base.clone());
                        let inner = &s[i + 1..i + 1 + end];
                        job.append("`", 0.0, dim_marker.clone());
                        let mut fmt = base.clone();
                        fmt.font_id = FontId::monospace(base.font_id.size);
                        fmt.color = code_color;
                        fmt.background = code_bg;
                        fmt.underline = Stroke::new(1.0_f32, theme.ed_code_underline());
                        job.append(inner, 0.0, fmt);
                        job.append("`", 0.0, dim_marker.clone());
                        i += end + 2;
                        continue;
                    }
                }
                // bold **...** or __...__
                let mut bold_match: Option<(usize, usize)> = None;
                if s[i..].starts_with("**") {
                    if let Some(end) = s[i + 2..].find("**") {
                        bold_match = Some((2, end));
                    }
                } else if s[i..].starts_with("__") {
                    if let Some(end) = s[i + 2..].find("__") {
                        bold_match = Some((2, end));
                    }
                }
                if let Some((open_len, inner_len)) = bold_match {
                    flush(job, &mut buf, base.clone());
                    let open = &s[i..i + open_len];
                    let inner = &s[i + open_len..i + open_len + inner_len];
                    let close = &s[i + open_len + inner_len..i + open_len * 2 + inner_len];
                    job.append(open, 0.0, dim_marker.clone());
                    let mut fmt = base.clone();
                    fmt.color = theme.ed_bold();
                    job.append(inner, 0.0, fmt);
                    job.append(close, 0.0, dim_marker.clone());
                    i += inner_len + open_len * 2;
                    continue;
                }
                // strikethrough ~~...~~
                if s[i..].starts_with("~~") {
                    if let Some(end) = s[i + 2..].find("~~") {
                        flush(job, &mut buf, base.clone());
                        let inner = &s[i + 2..i + 2 + end];
                        let mut fmt = base.clone();
                        fmt.color = theme.ed_strike();
                        fmt.strikethrough = Stroke::new(1.0, theme.ed_strike());
                        // The `~~` markers stay in the job (dimmed, like
                        // bold/italic): dropping them would shift every
                        // galley char offset after them and misalign the
                        // spelling squiggles on that line.
                        job.append("~~", 0.0, dim_marker.clone());
                        job.append(inner, 0.0, fmt);
                        job.append("~~", 0.0, dim_marker.clone());
                        i += end + 4;
                        continue;
                    }
                }
                // italic *...* or _..._ (single)
                let mut italic_match: Option<(usize, usize)> = None;
                if bytes[i] == b'*' {
                    if !s[i..].starts_with("**") {
                        if let Some(end) = s[i + 1..].find('*') {
                            if !s[i + 1..].starts_with('*') {
                                italic_match = Some((1, end));
                            }
                        }
                    }
                } else if bytes[i] == b'_' {
                    if !s[i..].starts_with("__") {
                        if let Some(end) = s[i + 1..].find('_') {
                            if !s[i + 1..].starts_with('_') {
                                italic_match = Some((1, end));
                            }
                        }
                    }
                }
                if let Some((open_len, inner_len)) = italic_match {
                    flush(job, &mut buf, base.clone());
                    let open = &s[i..i + open_len];
                    let inner = &s[i + open_len..i + open_len + inner_len];
                    let close = &s[i + open_len + inner_len..i + open_len * 2 + inner_len];
                    job.append(open, 0.0, dim_marker.clone());
                    let mut fmt = base.clone();
                    fmt.italics = true;
                    fmt.color = base.color;
                    job.append(inner, 0.0, fmt);
                    job.append(close, 0.0, dim_marker.clone());
                    i += inner_len + open_len * 2;
                    continue;
                }
                buf.push(s[i..].chars().next().unwrap());
                i += s[i..].chars().next().unwrap().len_utf8();
            }
            flush(job, &mut buf, base.clone());
        }

        let mut in_code_block = false;
        let mut in_math_block = false;
        // split_inclusive keeps newlines so cursor mapping stays correct
        for line in text.split_inclusive('\n') {
            let has_nl = line.ends_with('\n');
            let body = if has_nl {
                &line[..line.len() - 1]
            } else {
                line
            };
            let trimmed_start = body.trim_start();
            let indent_len = body.len() - trimmed_start.len();
            let indent = &body[..indent_len];

            if trimmed_start.starts_with("```") {
                in_code_block = !in_code_block;
                // Fences stay plain muted markers — the box comes from the content block.
                let mut fmt = base.clone();
                fmt.color = marker_color;
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                }
                job.append(trimmed_start, 0.0, fmt);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }
            if in_code_block {
                // Monospace code on tinted background; stroked outline removed for now.
                let mut fmt = base.clone();
                fmt.font_id = FontId::monospace(base_size);
                fmt.color = code_color;
                fmt.background = code_bg;
                job.append(body, 0.0, fmt);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }
            // Display math (`$$ ... $$`): tint as math but keep every source
            // character so caret and squiggle offsets stay aligned.
            if trimmed_start.starts_with("$$") {
                let rest = &trimmed_start[2..];
                let single_line = rest.contains("$$");
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                }
                let mut fmt = base.clone();
                fmt.italics = true;
                fmt.color = theme.ed_italic();
                job.append(trimmed_start, 0.0, fmt);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                if !single_line {
                    in_math_block = !in_math_block;
                }
                continue;
            }
            if in_math_block {
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                }
                let mut fmt = base.clone();
                fmt.italics = true;
                fmt.color = theme.ed_italic();
                job.append(trimmed_start, 0.0, fmt);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }

            // headings
            let mut heading_level = 0;
            for prefix in ["### ", "## ", "# "] {
                if trimmed_start.starts_with(prefix) {
                    heading_level = prefix.trim().len();
                    break;
                }
            }
            if heading_level > 0 {
                let size = match heading_level {
                    1 => 27.0 * scale,
                    2 => 23.0 * scale,
                    _ => 20.0 * scale,
                };
                let marker_len = heading_level + 1; // includes trailing space
                let marker = &trimmed_start[..marker_len.min(trimmed_start.len())];
                let rest = &trimmed_start[marker_len.min(trimmed_start.len())..];
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                }
                // Marker width in its own (monospace) font; draw it left of
                // the text origin so header text aligns with body text.
                let mw = heading_level as f32 * cw_hash + cw_space;
                let marker_x = if indent.is_empty() { -mw } else { 0.0 };
                job.append(
                    marker,
                    marker_x,
                    TextFormat {
                        font_id: marker_font.clone(),
                        color: marker_color,
                        ..Default::default()
                    },
                );
                let hfmt = TextFormat {
                    font_id: FontId::new(size, editor.family.clone()),
                    color: heading_color,
                    ..Default::default()
                };
                append_inline(&mut job, rest, &hfmt, code_color, code_bg, theme);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }

            // quote
            if let Some(rest) = trimmed_start.strip_prefix("> ") {
                let quote_marker_fmt = TextFormat {
                    font_id: base.font_id.clone(),
                    color: marker_color,
                    ..Default::default()
                };
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                    job.append("> ", 0.0, quote_marker_fmt);
                } else {
                    // Hang the marker in the left margin (negative x offset)
                    // so the body starts at x = 0, exactly where wrapped
                    // continuation rows start. Clipped there, so the overlay
                    // redraws it (see `edit_sheet_body`).
                    let mw: f32 = ui
                        .fonts_mut(|f| "> ".chars().map(|c| f.glyph_width(&base.font_id, c)).sum());
                    job.append("> ", -mw, quote_marker_fmt);
                }
                let mut qfmt = base.clone();
                qfmt.color = quote_color;
                qfmt.italics = true;
                append_inline(&mut job, rest, &qfmt, code_color, code_bg, theme);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }

            // task / list
            let mut list_marker: Option<&str> = None;
            let mut list_rest = trimmed_start;
            for prefix in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
                if let Some(rest) = trimmed_start.strip_prefix(prefix) {
                    list_marker = Some(prefix);
                    list_rest = rest;
                    break;
                }
            }
            if let Some(marker) = list_marker {
                let marker_fmt = TextFormat {
                    font_id: base.font_id.clone(),
                    color: Self::list_marker_color(marker, theme),
                    ..Default::default()
                };
                if !indent.is_empty() {
                    job.append(indent, list_indent, base.clone());
                    job.append(marker, 0.0, marker_fmt);
                } else {
                    // Hang the marker in the left margin (negative x offset)
                    // so every item body — and every wrapped continuation
                    // row — starts at the same x = 0, whatever the marker.
                    // The margin is outside the text clip rect, so the
                    // layout marker itself is clipped away; the overlay in
                    // `edit_sheet_body` redraws it (like the `#` markers).
                    let mw: f32 = ui.fonts_mut(|f| {
                        marker
                            .chars()
                            .map(|c| f.glyph_width(&marker_fmt.font_id, c))
                            .sum()
                    });
                    job.append(marker, -mw, marker_fmt);
                }
                append_inline(&mut job, list_rest, &base, code_color, code_bg, theme);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }

            // numbered list "1. "
            let numbered = Self::numbered_marker(trimmed_start);
            if let Some(marker) = numbered {
                let rest = &trimmed_start[marker.len()..];
                let marker_fmt = TextFormat {
                    font_id: base.font_id.clone(),
                    color: Self::list_marker_color(marker, theme),
                    ..Default::default()
                };
                if !indent.is_empty() {
                    job.append(indent, list_indent, base.clone());
                    job.append(marker, 0.0, marker_fmt);
                } else {
                    // Hang the marker in the left margin (negative x offset)
                    // so every item body — and every wrapped continuation
                    // row — starts at the same x = 0, whatever the number.
                    // Clipped there, so the overlay redraws it (see below).
                    let mw: f32 = ui.fonts_mut(|f| {
                        marker
                            .chars()
                            .map(|c| f.glyph_width(&marker_fmt.font_id, c))
                            .sum()
                    });
                    job.append(marker, -mw, marker_fmt);
                }
                append_inline(&mut job, rest, &base, code_color, code_bg, theme);
                if has_nl {
                    job.append("\n", 0.0, base.clone());
                }
                continue;
            }

            // normal line with inline styles
            if trimmed_start.is_empty() {
                // Blank separator row: total height ≈ 1.75 lines, i.e. about
                // an extra 3/4 line of air between paragraphs. The caret is
                // custom-drawn at a fixed height (see below), so it does not
                // stretch to fill these tall rows.
                if !indent.is_empty() {
                    job.append(indent, 0.0, base.clone());
                }
                let mut gap = base.clone();
                gap.line_height = Some(base_size * 2.35);
                job.append("\n", 0.0, gap);
                continue;
            }
            if !indent.is_empty() {
                job.append(indent, 0.0, base.clone());
            }
            append_inline(&mut job, trimmed_start, &base, code_color, code_bg, theme);
            if has_nl {
                job.append("\n", 0.0, base.clone());
            }
        }

        // Focus mode: fade every glyph outside the caret paragraph.
        // Sections concatenate back to the source text, so byte ranges
        // map onto source char indices for the overlap test.
        if let Some((keep_s, keep_e)) = dim_outside {
            let bg = theme.bg_app();
            let mut starts: Vec<usize> = job.text.char_indices().map(|(i, _)| i).collect();
            starts.push(job.text.len());
            let to_char = |b: usize| match starts.binary_search(&b) {
                Ok(i) => i,
                Err(i) => i.min(starts.len().saturating_sub(1)),
            };
            for section in &mut job.sections {
                let (s, e) = (
                    to_char(section.byte_range.start.0),
                    to_char(section.byte_range.end.0),
                );
                if s < keep_e && keep_s < e {
                    continue;
                }
                let fmt = &mut section.format;
                fmt.color = Self::fade_toward(fmt.color, bg);
                fmt.background = Self::fade_toward(fmt.background, bg);
                fmt.underline.color = Self::fade_toward(fmt.underline.color, bg);
                fmt.strikethrough.color = Self::fade_toward(fmt.strikethrough.color, bg);
            }
        }

        ui.fonts_mut(|f| f.layout_job(job))
    }

    /// Marker color for list items: green checked boxes, blue open boxes,
    /// pale blue bullets and numbers. Shared by the layouter and the
    /// margin-marker overlay so the two always agree.
    pub(crate) fn list_marker_color(marker: &str, theme: ResolvedTheme) -> Color32 {
        if marker.contains("[x]") || marker.contains("[X]") {
            theme.ed_code()
        } else if marker.contains("[ ]") {
            theme.accent()
        } else {
            theme.ed_marker()
        }
    }

    /// Split a "12. rest" numbered-list marker, if the trimmed line is one.
    /// Shared by the layouter and the margin-marker overlay.
    pub(crate) fn numbered_marker(trimmed: &str) -> Option<&str> {
        let mut chars = trimmed.chars();
        let mut digits = 0;
        while let Some(c) = chars.clone().next() {
            if c.is_ascii_digit() {
                digits += 1;
                chars.next();
            } else {
                break;
            }
        }
        if digits > 0 && chars.clone().next() == Some('.') && chars.nth(1) == Some(' ') {
            let dot = trimmed.find('.').unwrap();
            Some(&trimmed[..dot + 2])
        } else {
            None
        }
    }

    /// Fade a color toward the background for focus mode. Transparent
    /// colors pass through untouched.
    pub(crate) fn fade_toward(c: egui::Color32, bg: egui::Color32) -> egui::Color32 {
        if c.a() == 0 {
            return c;
        }
        // Sweet spot: clearly dimmed, still legible.
        const T: f32 = 0.68;
        let blend = |f: u8, b: u8| {
            (f as f32 + (b as f32 - f as f32) * T)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        egui::Color32::from_rgba_unmultiplied(
            blend(c.r(), bg.r()),
            blend(c.g(), bg.g()),
            blend(c.b(), bg.b()),
            c.a(),
        )
    }
}
