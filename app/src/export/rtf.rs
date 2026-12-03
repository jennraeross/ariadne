//! RTF export: escapes, coloured spans, and embedded images.

use crate::{Block, ElStyle, ExportAlign, ExportTheme, ImageStore, Span, WritingApp};

impl WritingApp {
    pub(crate) fn spans_rtf(spans: &[Span], link_cf: Option<usize>) -> String {
        fn esc_chunk(s: &str) -> String {
            let mut out = String::new();
            for c in s.chars() {
                match c {
                    '{' => out.push_str("\\{"),
                    '}' => out.push_str("\\}"),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\line "),
                    c if (c as u32) > 127 => {
                        out.push_str(&format!("\\u{}?", c as u32));
                    }
                    c => out.push(c),
                }
            }
            out
        }
        let mut out = String::new();
        for s in spans {
            let mut t = esc_chunk(&s.text);
            if let Some(url) = &s.href {
                t = format!("{} ({})", t, esc_chunk(url));
                if let Some(cf) = link_cf {
                    t = format!("{{\\cf{cf} {t}}}");
                }
            }
            if s.code {
                t = format!("{{\\f1 {t}}}");
            }
            if s.bold {
                t = format!("{{\\b {t}}}");
            }
            if s.italic {
                t = format!("{{\\i {t}}}");
            }
            out.push_str(&t);
        }
        out
    }

    pub(crate) fn rtf_align_word(align: ExportAlign) -> &'static str {
        match align {
            ExportAlign::Left => "",
            ExportAlign::Center => "\\qc ",
            ExportAlign::Right => "\\qr ",
            ExportAlign::Justify => "\\qj ",
        }
    }

    pub(crate) fn rtf_colored(text: String, cf: Option<usize>) -> String {
        match cf {
            Some(n) => format!("{{\\cf{n} {text}}}"),
            None => text,
        }
    }

    pub(crate) fn export_rtf(&self, idxs: &[usize]) -> String {
        let theme = ExportTheme::from_css(&self.export_css);
        // Palette in first-use order; RTF color index 0 means "auto".
        let mut palette: Vec<(u8, u8, u8)> = Vec::new();
        for c in [
            theme.body.color,
            theme.title.color,
            theme.h1.color,
            theme.h2.color,
            theme.h3.color,
            theme.quote.color,
            theme.code.color,
            theme.link_color,
        ]
        .into_iter()
        .flatten()
        {
            if !palette.contains(&c) {
                palette.push(c);
            }
        }
        let cf = |c: Option<(u8, u8, u8)>| -> Option<usize> {
            c.and_then(|cc| palette.iter().position(|p| *p == cc).map(|i| i + 1))
        };
        let link_cf = cf(theme.link_color);
        let fs = |size_pt: f32| (size_pt * 2.0).round() as u32;
        // Font table: f0/f1 stay Helvetica/Courier so unstyled output is
        // unchanged; user families are appended as f2 and up.
        let mut fonts: Vec<String> = vec!["Helvetica".to_string(), "Courier New".to_string()];
        for fam in [
            theme.body.family.clone(),
            theme.title.family.clone(),
            theme.h1.family.clone(),
            theme.h2.family.clone(),
            theme.h3.family.clone(),
            theme.quote.family.clone(),
            theme.code.family.clone(),
        ]
        .into_iter()
        .flatten()
        {
            if !fonts.contains(&fam) {
                fonts.push(fam);
            }
        }
        let rf = |fam: Option<&str>| -> Option<usize> {
            fam.and_then(|f| fonts.iter().position(|x| x == f))
        };
        // One paragraph in a style: color + italic come from the style,
        // `force_bold` covers titles/headings, `font` the \fN family slot,
        // `page_break` emits \pagebb (page break before).
        let block = |style: &ElStyle,
                     body: String,
                     force_bold: bool,
                     font: Option<usize>,
                     page_break: bool,
                     tail: &str|
         -> String {
            let mut body = body;
            if style.italic {
                body = format!("{{\\i {body}}}");
            }
            body = Self::rtf_colored(body, cf(style.color));
            // \saN = space after the paragraph, in twips (1/20 pt).
            let after = style
                .space_after_pt
                .map(|pt| format!("\\sa{} ", (pt * 20.0) as u32))
                .unwrap_or_default();
            // Block and first-line indents, also in twips.
            let mut indent = String::new();
            if let Some(l) = style.margin_left {
                indent.push_str(&format!("\\li{} ", (l * 20.0) as i32));
            }
            if let Some(r) = style.margin_right {
                indent.push_str(&format!("\\ri{} ", (r * 20.0) as i32));
            }
            if let Some(f) = style.text_indent {
                indent.push_str(&format!("\\fi{} ", (f * 20.0) as i32));
            }
            format!(
                "{{{pb}{ind}{a}{after}\\fs{s}{}{} {body}}}{tail}",
                match font {
                    Some(f) => format!("\\f{f} "),
                    None => String::new(),
                },
                if force_bold || style.bold { "\\b " } else { "" },
                pb = if page_break { "\\pagebb " } else { "" },
                ind = indent,
                a = Self::rtf_align_word(style.align),
                s = fs(style.size_pt),
            )
        };
        let mut out =
            String::from("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Helvetica;}{\\f1 Courier New;}");
        for (i, name) in fonts.iter().enumerate().skip(2) {
            out.push_str(&format!("{{\\f{i} {name};}}"));
        }
        out.push_str("}");
        if !palette.is_empty() {
            out.push_str("{\\colortbl;");
            for (r, g, b) in &palette {
                out.push_str(&format!("\\red{r}\\green{g}\\blue{b};"));
            }
            out.push('}');
        }
        // Page geometry only when @page sets it; otherwise the reader default
        // applies and unstyled output is unchanged. (Twips: 1/20 pt.)
        if let Some(page) = theme.page.as_ref() {
            if let Some((w, h)) = page.size {
                out.push_str(&format!(
                    "\\paperw{} \\paperh{}",
                    (w * 20.0) as u32,
                    (h * 20.0) as u32
                ));
            }
            let sides = [
                ("\\margt", 0),
                ("\\margr", 1),
                ("\\margb", 2),
                ("\\margl", 3),
            ];
            for (word, side) in sides {
                if let Some(Some(pt)) = page.margin.get(side) {
                    out.push_str(&format!("{}{} ", word, (*pt * 20.0) as u32));
                }
            }
        }
        out.push_str("\\f0\\fs22\n");
        let mut pending_break = false;
        let mut first_para = true;
        for (k, idx) in idxs.iter().enumerate() {
            let Some(sheet) = self.sheets.get(*idx) else {
                continue;
            };
            if k > 0 {
                let bb = Self::take_page_break(&theme.body, &mut pending_break, &mut first_para);
                out.push_str(&format!(
                    "\\par\\par{{{}fs14 ---}}\\par\\par\n",
                    if bb { "\\pagebb" } else { "" }
                ));
            }
            let title = Self::inferred_title(&sheet.content);
            let bb = Self::take_page_break(&theme.title, &mut pending_break, &mut first_para);
            out.push_str(&block(
                &theme.title,
                Self::spans_rtf(&Self::parse_spans(&title), link_cf),
                true,
                rf(theme.title.family.as_deref()),
                bb,
                "\\par\\par\n",
            ));
            for b in self.export_blocks_quoted(&sheet.content) {
                match b {
                    Block::Heading(n, t) => {
                        let style = if n <= 1 {
                            &theme.h1
                        } else if n == 2 {
                            &theme.h2
                        } else {
                            &theme.h3
                        };
                        let bb = Self::take_page_break(style, &mut pending_break, &mut first_para);
                        out.push_str(&block(
                            style,
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf),
                            true,
                            rf(style.family.as_deref()),
                            bb,
                            "\\par\\par\n",
                        ));
                    }
                    Block::Bullet(t) => {
                        let text = format!(
                            "\\u8226?  {}",
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf)
                        );
                        out.push_str(&block(
                            &theme.body,
                            text,
                            false,
                            rf(theme.body.family.as_deref()),
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para),
                            "\\par\n",
                        ));
                    }
                    Block::Numbered(n, t) => {
                        let text =
                            format!("{n}.  {}", Self::spans_rtf(&Self::parse_spans(&t), link_cf));
                        out.push_str(&block(
                            &theme.body,
                            text,
                            false,
                            rf(theme.body.family.as_deref()),
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para),
                            "\\par\n",
                        ));
                    }
                    Block::Task(done, t) => {
                        let mark = if done { "\\u9745?" } else { "\\u9744?" };
                        let text = format!(
                            "{mark}  {}",
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf)
                        );
                        out.push_str(&block(
                            &theme.body,
                            text,
                            false,
                            rf(theme.body.family.as_deref()),
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para),
                            "\\par\n",
                        ));
                    }
                    Block::Quote(t) => {
                        let bb = Self::take_page_break(
                            &theme.quote,
                            &mut pending_break,
                            &mut first_para,
                        );
                        out.push_str(&block(
                            &theme.quote,
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf),
                            false,
                            rf(theme.quote.family.as_deref()),
                            bb,
                            "\\par\\par\n",
                        ));
                    }
                    Block::Code(c) => {
                        let mut bb =
                            Self::take_page_break(&theme.code, &mut pending_break, &mut first_para);
                        for line in c.lines() {
                            out.push_str(&block(
                                &theme.code,
                                Self::spans_rtf(&Self::parse_spans(line), link_cf),
                                false,
                                rf(theme.code.family.as_deref()),
                                bb,
                                "\\par\n",
                            ));
                            bb = false;
                        }
                        out.push_str("\\par\n");
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        let mut bb =
                            Self::take_page_break(&theme.code, &mut pending_break, &mut first_para);
                        for line in Self::table_text_rows(&headers, &rows, &aligns) {
                            out.push_str(&block(
                                &theme.code,
                                Self::spans_rtf(&Self::parse_spans(&line), link_cf),
                                false,
                                rf(theme.code.family.as_deref()),
                                bb,
                                "\\par\n",
                            ));
                            bb = false;
                        }
                        out.push_str("\\par\n");
                    }
                    Block::Math { text: t, .. } => {
                        let bb =
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para);
                        out.push_str(&block(
                            &theme.body,
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf),
                            false,
                            rf(theme.body.family.as_deref()),
                            bb,
                            "\\par\\par\n",
                        ));
                    }
                    Block::Hr => {
                        let bb =
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para);
                        out.push_str(&format!(
                            "\\par{{{}\\fs14 ---}}\\par\\par\n",
                            if bb { "\\pagebb" } else { "" }
                        ));
                    }
                    Block::Para(t) => {
                        let bb =
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para);
                        out.push_str(&block(
                            &theme.body,
                            Self::spans_rtf(&Self::parse_spans(&t), link_cf),
                            false,
                            rf(theme.body.family.as_deref()),
                            bb,
                            "\\par\\par\n",
                        ));
                    }
                    Block::Image { alt, src } => {
                        let bb =
                            Self::take_page_break(&theme.body, &mut pending_break, &mut first_para);
                        out.push_str(&Self::rtf_image(
                            &self.resolve_image_bytes(&src),
                            &alt,
                            &theme,
                            bb,
                        ));
                    }
                }
            }
        }
        // Close the RTF document.
        out.push('}');
        out
    }

    /// One image as an RTF `{\pict…}` group, or a placeholder line when the
    /// bytes do not resolve. GIFs are transcoded to PNG, which RTF readers
    /// handle better than `gifblip`.
    pub(crate) fn rtf_image(
        resolved: &Option<(Vec<u8>, String)>,
        alt: &str,
        theme: &ExportTheme,
        page_break: bool,
    ) -> String {
        let Some((bytes, kind)) = resolved else {
            return format!(
                "{{\\i [image: {}]}}\\par\\par\n",
                Self::escape_rtf_text(alt)
            );
        };
        let (bytes, kind) = if kind == "gif" {
            match image::load_from_memory(bytes) {
                Ok(img) => {
                    let mut buf = std::io::Cursor::new(Vec::new());
                    use image::ImageFormat;
                    match img.write_to(&mut buf, ImageFormat::Png) {
                        Ok(()) => (buf.into_inner(), "png".to_string()),
                        Err(_) => return Self::rtf_image_missing(alt),
                    }
                }
                Err(_) => return Self::rtf_image_missing(alt),
            }
        } else {
            (bytes.clone(), kind.clone())
        };
        let (w, h) = Self::image_dimensions(&bytes).unwrap_or((600, 400));
        // Display width capped to the content width (twips), preserving aspect.
        let (page_w, _) = theme.page_dims();
        let ml = theme.page_margin(3).unwrap_or(56.0);
        let mr = theme.page_margin(1).unwrap_or(56.0);
        let max_tw = ((page_w - ml - mr).max(50.0) * 20.0) as u32;
        let mut goal_w = w.saturating_mul(15);
        let mut goal_h = h.saturating_mul(15);
        if goal_w > max_tw {
            goal_h = ((goal_h as u64 * max_tw as u64) / goal_w.max(1) as u64) as u32;
            goal_w = max_tw;
        }
        let blip = if kind == "jpg" { "jpegblip" } else { "pngblip" };
        // Hex is wrapped: very long lines trip up some readers.
        let mut hex = String::with_capacity(bytes.len() * 2 + bytes.len() / 32);
        for (i, byte) in bytes.iter().enumerate() {
            if i > 0 && i % 32 == 0 {
                hex.push('\n');
            }
            hex.push_str(&format!("{byte:02X}"));
        }
        let pb = if page_break { "\\pagebb" } else { "" };
        format!(
            "{{{pb}\\pict\\{blip}\\picw{w}\\pich{h}\\picwgoal{goal_w}\\pichgoal{goal_h} {hex}}}\n"
        )
    }

    pub(crate) fn rtf_image_missing(alt: &str) -> String {
        format!(
            "{{\\i [image: {}]}}\\par\\par\n",
            Self::escape_rtf_text(alt)
        )
    }

    pub(crate) fn escape_rtf_text(s: &str) -> String {
        let mut out = String::new();
        for c in s.chars() {
            match c {
                '{' => out.push_str("\\{"),
                '}' => out.push_str("\\}"),
                '\\' => out.push_str("\\\\"),
                c if (c as u32) > 127 => {
                    out.push_str(&format!("\\u{}?", c as u32));
                }
                c => out.push(c),
            }
        }
        out
    }
}
