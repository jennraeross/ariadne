//! Reading a sheet's text: export blocks, slides, handout notes, outline and
//! table-of-contents entries, and inline spans.

use crate::{Block, OutlineEntry, Slide, WritingApp};

impl WritingApp {
    /// Blocks for export and the live preview: like [`parse_blocks`](Self::parse_blocks),
    /// but drops a leading level-1 heading when it merely repeats the
    /// inferred sheet title. Every exporter already emits an explicit title
    /// block, so keeping it would print the title twice.
    pub(crate) fn export_blocks(content: &str) -> Vec<Block> {
        let blocks = Self::parse_blocks(content);
        let title = Self::inferred_title(content);
        match blocks.first() {
            Some(Block::Heading(1, t)) if Self::heading_plain_text(t) == title => {
                blocks.into_iter().skip(1).collect()
            }
            _ => blocks,
        }
    }

    /// Plain text of a heading line, cleaned exactly like
    /// [`inferred_title`](Self::inferred_title) does (the `# ` prefix is
    /// already stripped by the parser). Only exact matches dedupe: a
    /// truncated title keeps its full heading rather than losing text.
    pub(crate) fn heading_plain_text(text: &str) -> String {
        text.replace("**", "")
            .replace("__", "")
            .replace('*', "")
            .trim()
            .to_string()
    }

    /// Split sheet content into slides (iA Presenter model): `#`/`##`
    /// headings start a new slide and become the slide title, `---` forces
    /// a split (untitled slide), images and list-like blocks are slide
    /// visuals, plain paragraphs are speaker notes shown only to the
    /// presenter. `###` and deeper headings stay inside the current slide
    /// as subheadings. Blocks before the first heading belong to an opening
    /// slide titled with the inferred sheet title.
    pub(crate) fn slides_from_content(content: &str) -> Vec<Slide> {
        let inferred = Self::inferred_title(content);
        let mut slides: Vec<Slide> = Vec::new();
        let mut current = Slide::default();
        // True until the first slide is flushed or titled: only the opening
        // slide may inherit the inferred sheet title.
        let mut first = true;
        let mut flush = |current: &mut Slide, slides: &mut Vec<Slide>, first: &mut bool| {
            let has_content = !current.visual.is_empty() || !current.notes.is_empty();
            if *first {
                if current.title.is_empty() && has_content {
                    current.title = inferred.clone();
                }
                *first = false;
            }
            if !current.is_empty() {
                slides.push(std::mem::take(current));
            }
        };
        for block in Self::parse_blocks(content) {
            match block {
                Block::Heading(level, text) if level <= 2 => {
                    let title = Self::heading_plain_text(&text);
                    if first
                        && current.title.is_empty()
                        && current.visual.is_empty()
                        && current.notes.is_empty()
                    {
                        // First heading: it IS the opening slide's title.
                        current.title = title;
                        first = false;
                    } else {
                        flush(&mut current, &mut slides, &mut first);
                        current.title = title;
                    }
                }
                Block::Hr => {
                    // Manual split, unless we're already on a fresh slide.
                    flush(&mut current, &mut slides, &mut first);
                }
                Block::Para(text) => current.notes.push(Block::Para(text)),
                Block::Heading(_, _) => current.visual.push(block),
                Block::Image { .. }
                | Block::Bullet(_)
                | Block::Numbered(_, _)
                | Block::Task(_, _)
                | Block::Quote(_)
                | Block::Code(_)
                | Block::Table { .. }
                | Block::Math { .. } => current.visual.push(block),
            }
        }
        flush(&mut current, &mut slides, &mut first);
        if slides.is_empty() {
            // Whitespace-only sheet: one blank slide so present mode still
            // opens instead of erroring.
            slides.push(Slide {
                title: inferred,
                ..Slide::default()
            });
        }
        slides
    }

    /// Handout article for the current export: every slide becomes an `h2`
    /// section (title plus slide number) with its visuals, followed by the
    /// speaker-note paragraphs as body text. `Hr` separators render as
    /// `---` rules in print formats, giving one slide per page region.
    pub(crate) fn handout_blocks(content: &str) -> Vec<Block> {
        let slides = Self::slides_from_content(content);
        let total = slides.len();
        let mut out = Vec::new();
        for (i, slide) in slides.iter().enumerate() {
            if i > 0 {
                out.push(Block::Hr);
            }
            let title = if slide.title.is_empty() {
                format!("Untitled (slide {} of {total})", i + 1)
            } else {
                format!("{} (slide {} of {total})", slide.title, i + 1)
            };
            out.push(Block::Heading(2, title));
            out.extend(slide.visual.iter().cloned());
            out.extend(slide.notes.iter().cloned());
        }
        out
    }

    /// Export blocks for one sheet's content: the handout article when the
    /// handout toggle is on, otherwise the plain export blocks.
    /// The blocks an export renders: `content_blocks`, with straight quotes
    /// turned into typographic ones when the setting says so. Markdown export
    /// bypasses this, so the sheet's source is never rewritten.
    pub(crate) fn export_blocks_quoted(&self, content: &str) -> Vec<Block> {
        let mut blocks = self.content_blocks(content);
        if !self.smart_quotes {
            return blocks;
        }
        let tag = if !self.export_language.trim().is_empty() {
            self.export_language.trim()
        } else if !self.grammar.language.trim().is_empty() {
            self.grammar.language.trim()
        } else {
            "en"
        };
        let style = craft_text::quotes::QuoteStyle::for_language(tag);
        for block in blocks.iter_mut() {
            let mut quote = |t: &mut String| *t = Self::smart_quote_text(t, style);
            match block {
                Block::Para(t)
                | Block::Heading(_, t)
                | Block::Quote(t)
                | Block::Bullet(t)
                | Block::Numbered(_, t)
                | Block::Task(_, t) => quote(t),
                Block::Table { headers, rows, .. } => {
                    for h in headers.iter_mut() {
                        quote(h);
                    }
                    for row in rows.iter_mut() {
                        for cell in row.iter_mut() {
                            quote(cell);
                        }
                    }
                }
                Block::Image { alt, .. } => quote(alt),
                Block::Code(_) | Block::Hr | Block::Math { .. } => {}
            }
        }
        blocks
    }

    /// Straight quotes to typographic marks, leaving inline code and link
    /// destinations alone. Sentinels hold those regions through the
    /// converter, which reads quote context across the paragraph.
    pub(crate) fn smart_quote_text(text: &str, style: craft_text::quotes::QuoteStyle) -> String {
        const DQ: char = '\u{E000}';
        const SQ: char = '\u{E001}';
        let chars: Vec<char> = text.chars().collect();
        let mut masked = chars.clone();
        let mut ticks = 0usize;
        let mut i = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if c == '`' {
                let mut n = 1;
                while i + n < chars.len() && chars[i + n] == '`' {
                    n += 1;
                }
                if ticks == 0 {
                    ticks = n;
                } else if n == ticks {
                    ticks = 0;
                }
                i += n;
                continue;
            }
            // A link destination: `](` up to its closing `)`.
            if ticks == 0 && c == ']' && i + 1 < chars.len() && chars[i + 1] == '(' {
                let mut j = i + 2;
                while j < chars.len() && chars[j] != ')' {
                    j += 1;
                }
                for m in masked.iter_mut().take((j + 1).min(chars.len())).skip(i) {
                    if *m == '"' {
                        *m = DQ;
                    } else if *m == '\'' {
                        *m = SQ;
                    }
                }
                i = j + 1;
                continue;
            }
            if ticks > 0 {
                if c == '"' {
                    masked[i] = DQ;
                } else if c == '\'' {
                    masked[i] = SQ;
                }
            }
            i += 1;
        }
        let masked: String = masked.into_iter().collect();
        craft_text::quotes::smart_quotes(&masked, None, style)
            .replace(DQ, "\"")
            .replace(SQ, "'")
    }

    pub(crate) fn content_blocks(&self, content: &str) -> Vec<Block> {
        if self.handout_notes {
            Self::handout_blocks(content)
        } else {
            Self::export_blocks(content)
        }
    }

    /// Headings of a sheet in document order, skipping fenced code blocks
    /// exactly like the block parser does.
    pub(crate) fn outline_entries(content: &str) -> Vec<OutlineEntry> {
        let mut out = Vec::new();
        let mut in_code = false;
        let mut byte_idx = 0;
        for line in content.split_inclusive('\n') {
            let line_len = line.len();
            let trimmed = line.trim_end();
            let lst = trimmed.trim_start();
            if lst.starts_with("```") {
                in_code = !in_code;
            } else if !in_code {
                let mut level = 0u8;
                for prefix in ["### ", "## ", "# "] {
                    if lst.starts_with(prefix) {
                        level = prefix.trim().len() as u8;
                        break;
                    }
                }
                if level > 0 {
                    let raw = &lst[(level as usize) + 1..];
                    let title = Self::spans_plain(&Self::parse_spans(raw))
                        .trim()
                        .to_string();
                    if !title.is_empty() {
                        let offset = content[..byte_idx].chars().count();
                        out.push(OutlineEntry {
                            level,
                            title,
                            offset,
                        });
                    }
                }
            }
            byte_idx += line_len;
        }
        out
    }

    /// Headings for a `(toc)` marker: everything in the outline except a
    /// leading level-1 heading that merely repeats the sheet title (the
    /// export pipeline already emits that title separately).
    pub(crate) fn toc_entries(content: &str) -> Vec<(u8, String)> {
        let mut entries: Vec<(u8, String)> = Self::outline_entries(content)
            .into_iter()
            .map(|e| (e.level, e.title))
            .collect();
        if let Some((level, title)) = entries.first() {
            if *level == 1 && *title == Self::inferred_title(content) {
                entries.remove(0);
            }
        }
        entries
    }

    /// URL anchor for a table-of-contents entry. Matches the ids emitted
    /// before HTML/ePub headings, so links jump to the right place.
    pub(crate) fn toc_slug(title: &str) -> String {
        let mut out = String::new();
        let mut dash = false;
        for c in title.chars().flat_map(|c| c.to_lowercase()) {
            if c.is_ascii_alphanumeric() {
                out.push(c);
                dash = false;
            } else if !out.is_empty() && !dash {
                out.push('-');
                dash = true;
            }
        }
        while out.ends_with('-') {
            out.pop();
        }
        if out.is_empty() {
            "section".to_string()
        } else {
            out
        }
    }

    /// Markdown replacement for a `(toc)` line: a `Contents` heading and a
    /// linked bullet per heading. Used by Markdown export (the block
    /// exporters get the equivalent nested blocks from `parse_blocks`).
    pub(crate) fn toc_markdown(content: &str) -> String {
        let mut out = String::from("## Contents\n\n");
        for (_, title) in Self::toc_entries(content) {
            out.push_str(&format!("- [{}](#{})\n", title, Self::toc_slug(&title)));
        }
        out
    }

    /// Expand `(toc)` markers for Markdown export without touching fenced
    /// code blocks (where the marker is literal text).
    pub(crate) fn expand_toc_markdown(content: &str) -> String {
        if !content
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("(toc)"))
        {
            return content.to_string();
        }
        let toc = Self::toc_markdown(content);
        let mut in_code = false;
        let mut out = String::new();
        for line in content.split_inclusive('\n') {
            let has_nl = line.ends_with('\n');
            let body = line.trim_end_matches('\n');
            if body.trim_start().starts_with("```") {
                in_code = !in_code;
                out.push_str(line);
            } else if !in_code && body.trim().eq_ignore_ascii_case("(toc)") {
                out.push_str(&toc);
                if has_nl {
                    out.push('\n');
                }
            } else {
                out.push_str(line);
            }
        }
        out
    }

    /// Inline markup (`**bold**`, `*italic*`, `` `code` ``, `[t](u)`) into spans.
    pub(crate) fn parse_spans(s: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut buf = String::new();
        let mut bold = false;
        let mut italic = false;
        let mut code = false;
        let flush = |buf: &mut String, spans: &mut Vec<Span>, bold, italic, code| {
            if !buf.is_empty() {
                spans.push(Span {
                    text: std::mem::take(buf),
                    bold,
                    italic,
                    code,
                    href: None,
                });
            }
        };
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < s.len() {
            // Inline math `$...$`: render to Unicode in exports. Display
            // math is parsed into its own block before this point.
            if !code && bytes[i] == b'$' && !s[i..].starts_with("$$") {
                if let Some(end) = s[i + 1..].find('$') {
                    let inner = &s[i + 1..i + 1 + end];
                    if !inner.trim().is_empty()
                        && inner.chars().next().is_some_and(|c| !c.is_whitespace())
                        && inner.chars().last().is_some_and(|c| !c.is_whitespace())
                    {
                        flush(&mut buf, &mut spans, bold, italic, code);
                        spans.push(Span {
                            text: Self::latex_to_unicode(inner),
                            bold,
                            italic: true,
                            code: false,
                            href: None,
                        });
                        i += end + 2;
                        continue;
                    }
                }
            }
            if !code && s[i..].starts_with('[') {
                if let Some(close) = s[i..].find("](") {
                    if let Some(end) = s[i + close + 2..].find(')') {
                        let text = &s[i + 1..i + close];
                        let url = &s[i + close + 2..i + close + 2 + end];
                        flush(&mut buf, &mut spans, bold, italic, code);
                        spans.push(Span {
                            text: text.to_string(),
                            bold,
                            italic,
                            code,
                            href: Some(url.to_string()),
                        });
                        i += close + 3 + end;
                        continue;
                    }
                }
                buf.push('[');
                i += 1;
                continue;
            }
            if s[i..].starts_with("**") {
                flush(&mut buf, &mut spans, bold, italic, code);
                bold = !bold;
                i += 2;
                continue;
            }
            if s[i..].starts_with("__") && !code {
                flush(&mut buf, &mut spans, bold, italic, code);
                bold = !bold;
                i += 2;
                continue;
            }
            if bytes[i] == b'`' {
                flush(&mut buf, &mut spans, bold, italic, code);
                code = !code;
                i += 1;
                continue;
            }
            if bytes[i] == b'*' && !code {
                flush(&mut buf, &mut spans, bold, italic, code);
                italic = !italic;
                i += 1;
                continue;
            }
            let c = s[i..].chars().next().unwrap();
            buf.push(c);
            i += c.len_utf8();
        }
        flush(&mut buf, &mut spans, bold, italic, code);
        spans
    }

    pub(crate) fn spans_plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }
}

pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) code: bool,
    pub(crate) href: Option<String>,
}
