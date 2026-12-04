//! Word, OpenDocument, LaTeX and ePub export: one craft-wordmodel document
//! built from the sheets, then handed to the writer for each format.

use crate::{
    format_utc_timestamp, Block, ElStyle, ExportAlign, ExportTheme, ImageStore, SystemTime,
    WritingApp,
};

impl WritingApp {
    pub(crate) fn craft_stylesheet(theme: &ExportTheme) -> craft_wordmodel::StyleSheet {
        use craft_wordmodel::props::LineSpacing;
        use craft_wordmodel::{Align, CharProps, ParaProps, Style, StyleKind};
        let color = |rgb: Option<(u8, u8, u8)>| {
            rgb.map(|(r, g, b)| {
                craft_wordmodel::TextColor::Rgb(
                    craft_wordmodel::Rgb::parse(&format!("#{r:02x}{g:02x}{b:02x}"))
                        .unwrap_or_default(),
                )
            })
        };
        // Headings carry their outline level: flow-based writers (ODT, RTF,
        // LaTeX) recognise a heading by the style's level, not its name.
        let outline_level = |id: &str| {
            id.strip_prefix("Heading")
                .and_then(|n| n.parse::<u8>().ok())
                .map(|n| n.saturating_sub(1))
        };
        let style = |id: &str, name: &str, el: &ElStyle, next: &str| Style {
            id: id.to_string(),
            name: name.to_string(),
            kind: StyleKind::Paragraph,
            based_on: Some("Normal".to_string()),
            next: Some(next.to_string()),
            linked: None,
            para: ParaProps {
                outline_level: outline_level(id),
                align: Some(match el.align {
                    ExportAlign::Left => Align::Left,
                    ExportAlign::Center => Align::Center,
                    ExportAlign::Right => Align::Right,
                    ExportAlign::Justify => Align::Justify,
                }),
                space_after: el.space_after_pt,
                line_spacing: el.line_height.map(LineSpacing::Multiple),
                indent_first: el.text_indent,
                indent_left: el.margin_left,
                indent_right: el.margin_right,
                page_break_before: el.break_before.then_some(true),
                ..Default::default()
            },
            chr: CharProps {
                size: Some(el.size_pt),
                bold: el.bold.then_some(true),
                italic: el.italic.then_some(true),
                color: color(el.color),
                font: el.family.clone(),
                ..Default::default()
            },
            priority: None,
            quick: true,
            hidden: false,
            builtin: false,
            locked: false,
            default: false,
            table: None,
            para_change: None,
            chr_change: None,
        };
        craft_wordmodel::StyleSheet {
            default_chr: CharProps {
                font: theme.body.family.clone(),
                size: Some(theme.body.size_pt),
                ..Default::default()
            },
            default_para: ParaProps {
                space_after: theme.body.space_after_pt,
                line_spacing: theme.body.line_height.map(LineSpacing::Multiple),
                ..Default::default()
            },
            default_para_present: true,
            styles: {
                // The title opens a sheet; a page break before it would put a
                // blank page in front of the document. Breaks between sheets
                // are set on the paragraph instead.
                let mut title = style("Title", "Title", &theme.title, "Body");
                title.para.page_break_before = None;
                vec![
                    title,
                    style("Heading1", "Heading 1", &theme.h1, "Body"),
                    style("Heading2", "Heading 2", &theme.h2, "Body"),
                    style("Heading3", "Heading 3", &theme.h3, "Body"),
                    style("Body", "Body", &theme.body, "Body"),
                    style("Quote", "Quote", &theme.quote, "Body"),
                    style("Code", "Code", &theme.code, "Body"),
                ]
            },
            latent_styles: None,
        }
    }

    /// One paragraph in a style, its inline markup turned into runs: bold,
    /// italic, code and links are carried as run properties, links as real
    /// hyperlinks. Tables, images and equations are not in this slice.
    pub(crate) fn craft_para(
        text: &str,
        style: &str,
        _theme: &ExportTheme,
        link_color: Option<(u8, u8, u8)>,
        page_break_before: bool,
    ) -> craft_wordmodel::Paragraph {
        use craft_wordmodel::{CharProps, Run, TextColor};
        let mut para = craft_wordmodel::Paragraph::new();
        para.props.style = Some(style.to_string());
        if page_break_before {
            para.props.page_break_before = Some(true);
        }
        for span in Self::parse_spans(text) {
            let len = span.text.len();
            if len == 0 {
                continue;
            }
            para.text.push_str(&span.text);
            let mut props = CharProps::default();
            if span.bold {
                props.bold = Some(true);
            }
            if span.italic {
                props.italic = Some(true);
            }
            if span.code {
                props.font = Some("Courier New".to_string());
            }
            if let Some(href) = &span.href {
                props.link = Some(href.clone());
                if let Some((r, g, b)) = link_color {
                    props.color = Some(TextColor::Rgb(
                        craft_wordmodel::Rgb::parse(&format!("#{r:02x}{g:02x}{b:02x}"))
                            .unwrap_or_default(),
                    ));
                }
            }
            para.runs.push(Run { len, props });
        }
        para
    }

    /// Word list definitions for the markdown lists: one bullet level, one
    /// decimal level. Numbering ids 1 and 2 are what the paragraphs reference.
    pub(crate) fn craft_numbering() -> craft_wordmodel::numbering::Numbering {
        use craft_wordmodel::numbering::{AbstractNum, Level, Num};
        use craft_wordmodel::section::NumFormat;
        let bullet = Level {
            format: NumFormat::Bullet,
            text: "•".to_string(),
            indent: 18.0,
            hanging: 18.0,
            ..Default::default()
        };
        let decimal = Level {
            format: NumFormat::Decimal,
            text: "%1.".to_string(),
            indent: 18.0,
            hanging: 18.0,
            ..Default::default()
        };
        craft_wordmodel::numbering::Numbering {
            abstracts: vec![
                AbstractNum {
                    id: 0,
                    levels: vec![bullet],
                    ..Default::default()
                },
                AbstractNum {
                    id: 1,
                    levels: vec![decimal],
                    ..Default::default()
                },
            ],
            nums: vec![
                Num {
                    id: 1,
                    abstract_id: 0,
                    start_overrides: Vec::new(),
                    level_overrides: Vec::new(),
                },
                Num {
                    id: 2,
                    abstract_id: 1,
                    start_overrides: Vec::new(),
                    level_overrides: Vec::new(),
                },
            ],
        }
    }

    /// A horizontal rule as Word draws it: an empty paragraph with a bottom
    /// border, not a line of dashes.
    pub(crate) fn craft_rule() -> craft_wordmodel::Paragraph {
        use craft_wordmodel::props::{Border, BorderStyle, Borders};
        let mut para = craft_wordmodel::Paragraph::new();
        para.props.style = Some("Body".to_string());
        para.props.borders = Some(Borders {
            bottom: Some(Border {
                style: BorderStyle::Single,
                width: 0.5,
                color: None,
                space: 1.0,
            }),
            ..Default::default()
        });
        para
    }

    /// A display equation as a real Word equation object. `text` is the
    /// readable linear form and `latex`, when present, becomes the equation
    /// tree so Word shows the fraction/radical/matrix the author wrote.
    pub(crate) fn craft_math(text: &str, latex: Option<&str>) -> craft_wordmodel::Paragraph {
        use craft_wordmodel::{InlineObject, Run};
        let mut para = craft_wordmodel::Paragraph::new();
        para.props.style = Some("Body".to_string());
        para.props.align = Some(craft_wordmodel::Align::Center);
        para.text.push('\u{FFFC}');
        para.runs.push(Run {
            len: '\u{FFFC}'.len_utf8(),
            props: Default::default(),
        });
        // The LaTeX the sheet wrote becomes the equation tree, so Word shows
        // a fraction/radical/matrix it can edit rather than a linear string.
        let math = match latex {
            Some(src) => craft_wordmodel::math::Math {
                nodes: craft_wordmodel::math_latex::parse_latex(src),
                ..Default::default()
            },
            None => Default::default(),
        };
        para.objects.push(InlineObject::Equation {
            linear: text.to_string(),
            display: true,
            math,
        });
        para
    }

    /// A task item with its box: a Word check-box content control around the
    /// state glyph, so clicking it in Word flips the stored state. The glyph
    /// is drawn in a symbol font and stays as the visible text in readers
    /// that do not render content controls.
    pub(crate) fn craft_task(done: bool, text: &str) -> craft_wordmodel::Paragraph {
        use craft_wordmodel::{CharProps, ContentControl, ControlKind, InlineObject, Run};
        let mut para = craft_wordmodel::Paragraph::new();
        para.props.style = Some("Body".to_string());
        // A real Word check box: clicking it in Word flips the stored state.
        // The glyph inside keeps that state visible in readers that do not
        // draw content controls, and in the paragraph's plain text.
        let mut control = ContentControl::new(ControlKind::CheckBox {
            checked: done,
            checked_char: '\u{2612}',
            checked_font: "Segoe UI Symbol".to_string(),
            unchecked_char: '\u{2610}',
            unchecked_font: "Segoe UI Symbol".to_string(),
        });
        control.block = false;
        para.push_object(
            InlineObject::ControlStart {
                control: Box::new(control),
            },
            &CharProps::default(),
        );
        let glyph_props = CharProps {
            font: Some("Segoe UI Symbol".to_string()),
            ..CharProps::default()
        };
        let glyph = if done { '\u{2612}' } else { '\u{2610}' }.to_string();
        para.push_text(&glyph, &glyph_props);
        para.push_object(InlineObject::ControlEnd, &CharProps::default());
        para.push_text(" ", &CharProps::default());
        for span in Self::parse_spans(text) {
            if span.text.is_empty() {
                continue;
            }
            let mut p = CharProps::default();
            if span.bold {
                p.bold = Some(true);
            }
            if span.italic {
                p.italic = Some(true);
            }
            if span.code {
                p.font = Some("Courier New".to_string());
            }
            if let Some(href) = &span.href {
                p.link = Some(href.clone());
            }
            para.text.push_str(&span.text);
            para.runs.push(Run {
                len: span.text.len(),
                props: p,
            });
        }
        para
    }

    /// A pipe table as a real Word table: one row of header cells in bold,
    /// then the body rows, with the column alignment the markdown declared.
    pub(crate) fn craft_table(
        headers: &[String],
        rows: &[Vec<String>],
        aligns: &[ExportAlign],
        theme: &ExportTheme,
        link_color: Option<(u8, u8, u8)>,
    ) -> craft_wordmodel::Table {
        use craft_wordmodel::{Cell, Row, Table};
        let cols = headers.len().max(1);
        let width = 468.0 / cols as f32;
        let mut table = Table {
            grid: vec![width; cols],
            ..Default::default()
        };
        let cell = |text: &str, bold: bool, align: Option<ExportAlign>| -> Cell {
            let mut para = Self::craft_para(text, "Body", theme, link_color, false);
            if bold {
                for run in &mut para.runs {
                    run.props.bold = Some(true);
                }
            }
            if let Some(align) = align {
                para.props.align = Some(match align {
                    ExportAlign::Left => craft_wordmodel::Align::Left,
                    ExportAlign::Center => craft_wordmodel::Align::Center,
                    ExportAlign::Right => craft_wordmodel::Align::Right,
                    ExportAlign::Justify => craft_wordmodel::Align::Justify,
                });
            }
            let mut cell = Cell::empty();
            cell.blocks = vec![std::sync::Arc::new(craft_wordmodel::Block::Para(para))];
            cell
        };
        table.rows.push(Row {
            cells: headers
                .iter()
                .enumerate()
                .map(|(i, h)| cell(h, true, aligns.get(i).copied()))
                .collect(),
            ..Default::default()
        });
        for row in rows {
            table.rows.push(Row {
                cells: row
                    .iter()
                    .enumerate()
                    .map(|(i, c)| cell(c, false, aligns.get(i).copied()))
                    .collect(),
                ..Default::default()
            });
        }
        table
    }

    /// A picture paragraph: the image is added to the document's media and
    /// scaled down (never up) to the page's content width, centred the way
    /// the other exporters place it.
    pub(crate) fn craft_image_para(
        &self,
        doc: &mut craft_wordmodel::Document,
        alt: &str,
        src: &str,
        theme: &ExportTheme,
    ) -> craft_wordmodel::Paragraph {
        use craft_wordmodel::{InlineObject, Run};
        let mut para = craft_wordmodel::Paragraph::new();
        para.props.style = Some("Body".to_string());
        para.props.align = Some(craft_wordmodel::Align::Center);
        let Some((bytes, ext)) = self.resolve_image_bytes(src) else {
            para.text = format!("[image: {}]", if alt.is_empty() { "image" } else { alt });
            para.runs.push(Run {
                len: para.text.len(),
                props: Default::default(),
            });
            return para;
        };
        let (w_px, h_px) = Self::image_dimensions(&bytes).unwrap_or((600, 400));
        let page_w = theme
            .page
            .as_ref()
            .and_then(|p| p.size)
            .map(|(w, _)| w)
            .unwrap_or(612.0);
        let content_w =
            (page_w - theme.page_margin(3).unwrap_or(72.0) - theme.page_margin(1).unwrap_or(72.0))
                .max(36.0);
        let px_in_pt = 0.75;
        let (mut w, mut h) = (w_px as f32 * px_in_pt, h_px as f32 * px_in_pt);
        if w > content_w {
            let scale = content_w / w;
            w *= scale;
            h *= scale;
        }
        let media = doc.add_media(bytes, &ext);
        para.text.push('\u{FFFC}');
        para.runs.push(Run {
            len: '\u{FFFC}'.len_utf8(),
            props: Default::default(),
        });
        para.objects.push(InlineObject::Image {
            media,
            w,
            h,
            alt: alt.to_string(),
            float: Default::default(),
            crop: [0.0; 4],
            fx: Default::default(),
            ole: None,
        });
        para
    }

    /// A wordmodel document for these sheets, built from the same blocks the
    /// other exporters use.
    pub(crate) fn craft_document(
        &self,
        idxs: &[usize],
        theme: &ExportTheme,
    ) -> craft_wordmodel::Document {
        use craft_wordmodel::{Block as WmBlock, SectionProps};
        let mut doc = craft_wordmodel::Document::default();
        // Default documents start with one empty paragraph; the body here is
        // built from the sheets, and a stray one makes Word open on a blank
        // line (or a blank page when the title also breaks).
        doc.body.clear();
        doc.styles = std::sync::Arc::new(Self::craft_stylesheet(theme));
        doc.numbering = std::sync::Arc::new(Self::craft_numbering());
        let link_color = theme.link_color;
        let mut first = true;
        for idx in idxs {
            let Some(sheet) = self.sheets.get(*idx) else {
                continue;
            };
            let title = Self::inferred_title(&sheet.content);
            doc.body
                .push(std::sync::Arc::new(WmBlock::Para(Self::craft_para(
                    &title, "Title", theme, link_color,
                    // A break before the very first paragraph is a blank page;
                    // a stylesheet's break only applies between sheets.
                    !first,
                ))));
            first = false;
            for block in self.export_blocks_quoted(&sheet.content) {
                let para = match block {
                    Block::Heading(n, t) => {
                        let style = if n <= 1 {
                            "Heading1"
                        } else if n == 2 {
                            "Heading2"
                        } else {
                            "Heading3"
                        };
                        Self::craft_para(&t, style, theme, link_color, false)
                    }
                    Block::Bullet(t) => {
                        let mut para = Self::craft_para(&t, "Body", theme, link_color, false);
                        para.props.numbering =
                            Some(craft_wordmodel::props::NumRef { num: 1, level: 0 });
                        para
                    }
                    Block::Numbered(_, t) => {
                        let mut para = Self::craft_para(&t, "Body", theme, link_color, false);
                        para.props.numbering =
                            Some(craft_wordmodel::props::NumRef { num: 2, level: 0 });
                        para
                    }
                    Block::Task(done, t) => Self::craft_task(done, &t),
                    Block::Quote(t) => Self::craft_para(&t, "Quote", theme, link_color, false),
                    Block::Code(t) => Self::craft_para(&t, "Code", theme, link_color, false),
                    Block::Hr => {
                        doc.body
                            .push(std::sync::Arc::new(WmBlock::Para(Self::craft_rule())));
                        continue;
                    }
                    Block::Math { text, latex } => {
                        doc.body
                            .push(std::sync::Arc::new(WmBlock::Para(Self::craft_math(
                                &text,
                                latex.as_deref(),
                            ))));
                        continue;
                    }
                    Block::Para(t) => Self::craft_para(&t, "Body", theme, link_color, false),
                    // Tables and images come next; their text is kept so the
                    // slice does not silently drop content.
                    Block::Image { alt, src } => {
                        let image = self.craft_image_para(&mut doc, &alt, &src, theme);
                        doc.body.push(std::sync::Arc::new(WmBlock::Para(image)));
                        continue;
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        doc.body
                            .push(std::sync::Arc::new(WmBlock::Table(Self::craft_table(
                                &headers, &rows, &aligns, theme, link_color,
                            ))));
                        continue;
                    }
                };
                doc.body.push(std::sync::Arc::new(WmBlock::Para(para)));
            }
        }
        doc.last_section = SectionProps {
            page_w: theme
                .page
                .as_ref()
                .and_then(|p| p.size)
                .map(|(w, _)| w)
                .unwrap_or(612.0),
            page_h: theme
                .page
                .as_ref()
                .and_then(|p| p.size)
                .map(|(_, h)| h)
                .unwrap_or(792.0),
            margin_top: theme.page_margin(0).unwrap_or(72.0),
            margin_bottom: theme.page_margin(2).unwrap_or(72.0),
            margin_left: theme.page_margin(3).unwrap_or(72.0),
            margin_right: theme.page_margin(1).unwrap_or(72.0),
            ..Default::default()
        };
        doc
    }

    /// DOCX bytes through craft-docx. Not wired to the picker yet: the old
    /// writer stays until the corpus passes.
    pub(crate) fn export_docx_bytes(&self, idxs: &[usize]) -> Vec<u8> {
        let theme = ExportTheme::from_css(&self.export_css);
        let doc = self.craft_document(idxs, &theme);
        craft_docx::write(&doc).unwrap_or_default()
    }

    /// ODT bytes through craft-odf, from the same document model as DOCX.
    pub(crate) fn export_odt_bytes(&self, idxs: &[usize]) -> Vec<u8> {
        let theme = ExportTheme::from_css(&self.export_css);
        let doc = self.craft_document(idxs, &theme);
        craft_odf::text::export(&doc).unwrap_or_default()
    }

    /// A standalone LaTeX article from the same model: sections, tables,
    /// equations and links.
    pub(crate) fn export_latex(&self, idxs: &[usize]) -> String {
        let theme = ExportTheme::from_css(&self.export_css);
        craft_latex::export(&self.craft_document(idxs, &theme))
    }

    pub(crate) fn export_epub_bytes(&self, idxs: &[usize]) -> Vec<u8> {
        let theme = ExportTheme::from_css(&self.export_css);
        let stem = Self::export_stem(&self.sheets, idxs);
        // Reader stylesheet: a small built-in base plus the user's CSS, which
        // wins on equal specificity because it comes last.
        const EPUB_BASE_CSS: &str = "body { font-family: Georgia, serif; line-height: 1.6; }\npre { white-space: pre-wrap; }\nblockquote { border-left: 3px solid #ccc; margin-left: 0; padding-left: 1em; }\ntable { border-collapse: collapse; margin: 1em 0; width: 100%; }\nth, td { border: 1px solid #bbb; padding: 0.35em 0.55em; vertical-align: top; }\nth { background: #f4f4f4; }\nimg { max-width: 100%; }\n";

        let mut resources: Vec<craft_epub::Resource> = vec![craft_epub::Resource::new(
            "css",
            "stylesheet.css",
            "text/css",
            format!("{EPUB_BASE_CSS}\n{}", theme.raw_css).into_bytes(),
        )];
        let mut spine: Vec<String> = Vec::new();
        let mut nav_items: Vec<craft_epub::NavItem> = Vec::new();
        let mut images = ImageStore::default();
        for (k, idx) in idxs.iter().enumerate() {
            let Some(sheet) = self.sheets.get(*idx) else {
                continue;
            };
            let title = Self::inferred_title(&sheet.content);
            let body = self.blocks_html_fragment(
                &self.export_blocks_quoted(&sheet.content),
                &mut images,
                true,
            );
            let chapter = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"stylesheet.css\"/></head><body><h1>{}</h1>\n{}</body></html>",
            Self::escape_xml(&title),
            Self::escape_xml(&title),
            body
        );
            let id = format!("ch{k}");
            resources.push(craft_epub::Resource::new(
                id.clone(),
                format!("chapter{k}.xhtml"),
                "application/xhtml+xml",
                chapter.into_bytes(),
            ));
            spine.push(id);
            nav_items.push(craft_epub::NavItem {
                href: format!("chapter{k}.xhtml"),
                label: title,
                level: 1,
            });
        }
        for (i, img) in images.items.iter().enumerate() {
            resources.push(
                craft_epub::Resource::new(
                    format!("img{i}"),
                    format!("images/{}", img.name),
                    img.mime,
                    img.bytes.clone(),
                )
                .stored(),
            );
        }

        // Stable per book: two exports of the same sheets carry the same
        // identifier, so a reader or Calibre treats them as the same title
        // (a random id made every export a different book).
        let mut seed = stem.clone().into_bytes();
        for idx in idxs {
            seed.extend_from_slice(idx.to_string().as_bytes());
        }
        let digest = md5::compute(&seed);
        let ident = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        digest[8], digest[9], digest[10], digest[11], digest[12], digest[13], digest[14],
        digest[15]
    );
        // Optional cover: the chosen attachment becomes the cover image and a
        // first page in the spine. Skipped silently when it is gone.
        if let Some(wanted) = &self.export_cover {
            if let Some(img) = self.attached_images.iter().find(|i| &i.id == wanted) {
                if let Some((bytes, ext)) =
                    self.resolve_image_bytes(&format!("attachment:{}", img.id))
                {
                    let file = format!("cover.{ext}");
                    resources.push(
                        craft_epub::Resource::new(
                            "cover-image",
                            format!("images/{file}"),
                            ImageStore::mime_for(&ext),
                            bytes,
                        )
                        .with_properties("cover-image")
                        .stored(),
                    );
                    let page = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Cover</title></head><body><div style=\"text-align:center\"><img src=\"images/{file}\" alt=\"Cover\"/></div></body></html>"
                );
                    resources.push(craft_epub::Resource::new(
                        "cover",
                        "cover.xhtml",
                        "application/xhtml+xml",
                        page.into_bytes(),
                    ));
                    spine.insert(0, "cover".to_string());
                }
            }
        }

        let book = craft_epub::Book {
            metadata: craft_epub::Metadata {
                identifier: format!("urn:uuid:{ident}"),
                title: stem,
                language: if self.export_language.trim().is_empty() {
                    "en".to_string()
                } else {
                    self.export_language.trim().to_string()
                },
                creators: if self.export_author.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![self.export_author.trim().to_string()]
                },
                subjects: Vec::new(),
                description: None,
                modified: format_utc_timestamp(SystemTime::now()),
                generator: Some("Ariadne".to_string()),
            },
            layout: craft_epub::Layout::Reflowable,
            resources,
            spine,
            nav: craft_epub::Nav {
                kind: craft_epub::NavKind::Toc,
                heading: "Contents".to_string(),
                items: nav_items,
            },
            ncx: true,
        };
        craft_epub::write(&book).unwrap_or_default()
    }
}
