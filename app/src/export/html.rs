//! HTML export: escaping, inline spans, and one fragment per block.

use crate::{Block, ExportAlign, ExportFormat, ExportTheme, ImageStore, Span, WritingApp};

impl WritingApp {
    pub(crate) fn escape_html(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                _ => out.push(c),
            }
        }
        out
    }

    pub(crate) fn escape_xml(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                _ => out.push(c),
            }
        }
        out
    }

    pub(crate) fn spans_html(spans: &[Span]) -> String {
        let mut out = String::new();
        for s in spans {
            let mut t = Self::escape_html(&s.text);
            if s.code {
                t = format!("<code>{t}</code>");
            }
            if s.bold {
                t = format!("<strong>{t}</strong>");
            }
            if s.italic {
                t = format!("<em>{t}</em>");
            }
            if let Some(url) = &s.href {
                t = format!("<a href=\"{}\">{t}</a>", Self::escape_html(url));
            }
            out.push_str(&t);
        }
        out
    }

    /// One sheet's blocks as an HTML fragment (shared by HTML and ePub).
    /// Images go through `images`: embedded as data URIs for plain HTML,
    /// or as linked files (collected for the manifest) when `embed_files`.
    pub(crate) fn blocks_html_fragment(
        &self,
        blocks: &[Block],
        images: &mut ImageStore,
        embed_files: bool,
    ) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < blocks.len() {
            match &blocks[i] {
                Block::Heading(n, t) => {
                    let n = (*n).min(3).max(1);
                    let plain = Self::spans_plain(&Self::parse_spans(t));
                    out.push_str(&format!(
                        "<a id=\"{}\"></a><h{n}>{}</h{n}>\n",
                        Self::escape_html(&Self::toc_slug(&plain)),
                        Self::spans_html(&Self::parse_spans(t))
                    ));
                    i += 1;
                }
                Block::Bullet(_) => {
                    out.push_str("<ul>\n");
                    while let Some(Block::Bullet(t)) = blocks.get(i) {
                        out.push_str(&format!(
                            "<li>{}</li>\n",
                            Self::spans_html(&Self::parse_spans(t))
                        ));
                        i += 1;
                    }
                    out.push_str("</ul>\n");
                }
                Block::Numbered(_, _) => {
                    out.push_str("<ol>\n");
                    while let Some(Block::Numbered(_, t)) = blocks.get(i) {
                        out.push_str(&format!(
                            "<li>{}</li>\n",
                            Self::spans_html(&Self::parse_spans(t))
                        ));
                        i += 1;
                    }
                    out.push_str("</ol>\n");
                }
                Block::Task(done, t) => {
                    let mark = if *done { "☑" } else { "☐" };
                    out.push_str(&format!(
                        "<p>{} {}</p>\n",
                        mark,
                        Self::spans_html(&Self::parse_spans(t))
                    ));
                    i += 1;
                }
                Block::Quote(t) => {
                    out.push_str(&format!(
                        "<blockquote>{}</blockquote>\n",
                        Self::spans_html(&Self::parse_spans(t))
                    ));
                    i += 1;
                }
                Block::Code(c) => {
                    out.push_str(&format!(
                        "<pre><code>{}</code></pre>\n",
                        Self::escape_html(c)
                    ));
                    i += 1;
                }
                Block::Hr => {
                    out.push_str("<hr>\n");
                    i += 1;
                }
                Block::Para(t) => {
                    out.push_str(&format!(
                        "<p>{}</p>\n",
                        Self::spans_html(&Self::parse_spans(t))
                    ));
                    i += 1;
                }
                Block::Table {
                    headers,
                    rows,
                    aligns,
                } => {
                    out.push_str("<table>\n<thead><tr>");
                    for (c, cell) in headers.iter().enumerate() {
                        let align = match aligns.get(c).copied().unwrap_or(ExportAlign::Left) {
                            ExportAlign::Center => "center",
                            ExportAlign::Right => "right",
                            _ => "left",
                        };
                        out.push_str(&format!(
                            "<th style=\"text-align:{align}\">{}</th>",
                            Self::spans_html(&Self::parse_spans(cell))
                        ));
                    }
                    out.push_str("</tr></thead>\n<tbody>\n");
                    for row in rows {
                        out.push_str("<tr>");
                        for c in 0..headers.len() {
                            let align = match aligns.get(c).copied().unwrap_or(ExportAlign::Left) {
                                ExportAlign::Center => "center",
                                ExportAlign::Right => "right",
                                _ => "left",
                            };
                            let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
                            out.push_str(&format!(
                                "<td style=\"text-align:{align}\">{}</td>",
                                Self::spans_html(&Self::parse_spans(cell))
                            ));
                        }
                        out.push_str("</tr>\n");
                    }
                    out.push_str("</tbody>\n</table>\n");
                    i += 1;
                }
                Block::Math { text, latex } => {
                    out.push_str("<p class=\"math\" style=\"text-align:center\">");
                    match latex {
                        // The sheet wrote LaTeX: emit MathML, which readers
                        // that support it (EPUB 3, browsers) can set properly.
                        Some(src) => {
                            let nodes = craft_wordmodel::math_latex::parse_latex(src);
                            out.push_str(&craft_math::mathml::to_mathml(&nodes, true, text));
                        }
                        None => out.push_str(&Self::escape_html(text)),
                    }
                    out.push_str("</p>\n");
                    i += 1;
                }
                Block::Image { alt, src } => {
                    let alt_esc = Self::escape_html(alt);
                    if src.starts_with("http://") || src.starts_with("https://") {
                        // Remote images stay remote in HTML so no download is
                        // needed; file-based exports use a placeholder instead.
                        if embed_files {
                            out.push_str(&format!("<p>[image: {alt_esc}]</p>\n"));
                        } else {
                            out.push_str(&format!(
                                "<p><img src=\"{}\" alt=\"{alt_esc}\" /></p>\n",
                                Self::escape_html(src)
                            ));
                        }
                    } else if let Some((bytes, kind)) = self.resolve_image_bytes(src) {
                        let idx = images.add(src, bytes, &kind);
                        if embed_files {
                            let name = images.items[idx].name.clone();
                            out.push_str(&format!(
                                "<p><img src=\"images/{name}\" alt=\"{alt_esc}\" /></p>\n"
                            ));
                        } else {
                            let uri = images.items[idx].data_uri.clone();
                            out.push_str(&format!(
                                "<p><img src=\"{uri}\" alt=\"{alt_esc}\" /></p>\n"
                            ));
                        }
                    } else {
                        out.push_str(&format!("<p>[image: {alt_esc}]</p>\n"));
                    }
                    i += 1;
                }
            }
        }
        out
    }

    pub(crate) fn export_html(&self, idxs: &[usize]) -> String {
        let theme = ExportTheme::from_css(&self.export_css);
        let mut images = ImageStore::default();
        let mut body = String::new();
        for (k, idx) in idxs.iter().enumerate() {
            if let Some(sheet) = self.sheets.get(*idx) {
                if k > 0 {
                    body.push_str("<hr class=\"sheet-gap\">\n");
                }
                let title = Self::inferred_title(&sheet.content);
                body.push_str(&format!(
                    "<h1 class=\"sheet-title\">{}</h1>\n",
                    Self::escape_html(&title)
                ));
                body.push_str(&self.blocks_html_fragment(
                    &self.export_blocks_quoted(&sheet.content),
                    &mut images,
                    false,
                ));
            }
        }
        // The user stylesheet comes last so it wins over the built-in base.
        format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\nbody {{ font-family: -apple-system, Georgia, serif; max-width: 42em; margin: 2em auto; padding: 0 1em; color: #222; line-height: 1.6; }}\npre {{ background: #f4f4f4; padding: 1em; overflow-x: auto; }}\nblockquote {{ border-left: 3px solid #ccc; margin-left: 0; padding-left: 1em; color: #555; }}\ntable {{ border-collapse: collapse; margin: 1em 0; width: 100%; }}\nth, td {{ border: 1px solid #bbb; padding: 0.35em 0.55em; vertical-align: top; }}\nth {{ background: #f4f4f4; text-align: left; }}\n.sheet-gap {{ margin: 3em 0; }}\nimg {{ max-width: 100%; }}\n{}\n</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        Self::escape_html(&Self::export_stem(&self.sheets, idxs)),
        theme.raw_css,
    )
    }
}
