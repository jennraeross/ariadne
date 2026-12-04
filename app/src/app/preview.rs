//! The live export preview: cache keys, page pagination, styled text layout
//! and the painted page itself.

use egui::{Color32, RichText, Vec2};

use crate::{
    Block, ElStyle, ExportAlign, ExportFormat, ExportTheme, PreviewCache, PreviewDoc, PreviewItem,
    Span, WritingApp,
};

impl WritingApp {
    /// Hash one export block for the preview cache key.
    pub(crate) fn hash_preview_block<H: std::hash::Hasher>(block: &Block, state: &mut H) {
        use std::hash::Hash;
        std::mem::discriminant(block).hash(state);
        match block {
            Block::Heading(n, t) => {
                n.hash(state);
                t.hash(state);
            }
            Block::Bullet(t) | Block::Quote(t) | Block::Code(t) | Block::Para(t) => {
                t.hash(state);
            }
            Block::Numbered(n, t) => {
                n.hash(state);
                t.hash(state);
            }
            Block::Task(done, t) => {
                done.hash(state);
                t.hash(state);
            }
            Block::Hr => {}
            Block::Image { alt, src } => {
                alt.hash(state);
                src.hash(state);
            }
            Block::Table {
                headers,
                rows,
                aligns,
            } => {
                headers.hash(state);
                rows.hash(state);
                for align in aligns {
                    (*align as u8).hash(state);
                }
            }
            Block::Math { text, latex } => {
                text.hash(state);
                latex.hash(state);
            }
        }
    }

    /// Cache key for the live preview: format, stylesheet, sheet contents,
    /// and layout width. Anything the preview shows is covered, so a clean
    /// key means the cached galleys are still valid.
    pub(crate) fn preview_cache_key(
        fmt: ExportFormat,
        css: &str,
        docs: &[PreviewDoc],
        width: f32,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut state = std::collections::hash_map::DefaultHasher::new();
        fmt.hash(&mut state);
        css.hash(&mut state);
        for doc in docs {
            doc.title.hash(&mut state);
            for block in &doc.blocks {
                Self::hash_preview_block(block, &mut state);
            }
        }
        width.to_bits().hash(&mut state);
        state.finish()
    }

    /// Live document model for the preview window, built from the current
    /// selection every frame (cheap); layout is cached by content hash.
    pub(crate) fn live_preview_docs(&self, targets: &[usize]) -> Vec<PreviewDoc> {
        targets
            .iter()
            .filter_map(|i| self.sheets.get(*i))
            .map(|s| PreviewDoc {
                title: Self::inferred_title(&s.content),
                blocks: self.export_blocks_quoted(&s.content),
            })
            .collect()
    }

    /// Page size in points plus [top, right, bottom, left] margins for the
    /// rendered export preview. Falls back to each paged format's real
    /// default (PDF: A4/56pt; Word: Letter/1in) so the estimate matches the
    /// export when the stylesheet sets no `@page`.
    pub(crate) fn preview_page_geometry(
        theme: &ExportTheme,
        fmt: ExportFormat,
    ) -> ((f32, f32), [f32; 4]) {
        let (w, h) = theme
            .page
            .as_ref()
            .and_then(|p| p.size)
            .unwrap_or(match fmt {
                ExportFormat::Docx => (612.0, 792.0),
                _ => (595.0, 842.0),
            });
        let fallback = match fmt {
            ExportFormat::Docx => 72.0,
            _ => Self::PDF_MARGIN,
        };
        let m = [
            theme.page_margin(0).unwrap_or(fallback),
            theme.page_margin(1).unwrap_or(fallback),
            theme.page_margin(2).unwrap_or(fallback),
            theme.page_margin(3).unwrap_or(fallback),
        ];
        ((w, h), m)
    }

    /// Assign each block a page: a block moves to a fresh page when it sets
    /// `break_before`, follows a `break_after`, or no longer fits in the
    /// remaining space. Oversized blocks still take their own page.
    /// Returns the page index per block. Pure, so unit tests cover it.
    pub(crate) fn paginate(
        heights: &[f32],
        gaps: &[f32],
        force_break: &[bool],
        usable_h: f32,
    ) -> Vec<usize> {
        let mut pages = Vec::with_capacity(heights.len());
        let mut page = 0;
        let mut used = 0.0;
        let mut fresh = true;
        for (i, h) in heights.iter().enumerate() {
            let forced = *force_break.get(i).unwrap_or(&false);
            if (forced || used + h > usable_h) && !fresh {
                page += 1;
                used = 0.0;
            }
            pages.push(page);
            used += h + gaps.get(i).copied().unwrap_or(0.0);
            fresh = false;
        }
        pages
    }

    pub(crate) fn preview_ink(el: &ElStyle) -> Color32 {
        el.color
            .map(|(r, g, b)| Color32::from_rgb(r, g, b))
            .unwrap_or_else(|| {
                let (r, g, b) = Self::PREVIEW_INK;
                Color32::from_rgb(r, g, b)
            })
    }

    /// Build the laid-out job for one text block. `width` is the exact wrap
    /// width the block will render at, so measuring this job gives the
    /// rendered height by construction.
    /// Build the laid-out job for one text block. `width` is the exact wrap
    /// width the block will render at, so measuring this job gives the
    /// rendered height by construction. Inline styling mirrors the target
    /// format: Html underlines links in the link color, Docx colors them
    /// (appending the URL, as the export does) without underlining, and
    /// Pdf flattens links and inline code to the element style.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preview_text_job(
        spans: &[Span],
        el: &ElStyle,
        link_color: Option<(u8, u8, u8)>,
        width: f32,
        scale: f32,
        indent_first: f32,
        fmt: ExportFormat,
        body_font: &egui::FontFamily,
    ) -> egui::text::LayoutJob {
        let size = (el.size_pt * scale).max(4.0);
        let lh = el.line_height.unwrap_or(1.35);
        let link = link_color.unwrap_or((0, 102, 204));
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width.max(10.0);
        job.halign = match el.align {
            ExportAlign::Left => egui::Align::LEFT,
            ExportAlign::Center => egui::Align::Center,
            ExportAlign::Right => egui::Align::RIGHT,
            ExportAlign::Justify => egui::Align::LEFT,
        };
        job.justify = el.align == ExportAlign::Justify;
        let mut first = true;
        for s in spans {
            // The PDF export flattens inline runs to plain element text.
            let mono = s.code && fmt != ExportFormat::Pdf;
            let (text, color, underline) = match (s.href.as_deref(), fmt) {
                (Some(url), ExportFormat::Docx) => (
                    format!("{} ({})", s.text, url),
                    link_color.or(el.color).map_or_else(
                        || Self::preview_ink(el),
                        |(r, g, b)| Color32::from_rgb(r, g, b),
                    ),
                    egui::Stroke::NONE,
                ),
                (Some(_), ExportFormat::Html) => (
                    s.text.clone(),
                    Color32::from_rgb(link.0, link.1, link.2),
                    egui::Stroke::new(1.0, Color32::from_rgb(link.0, link.1, link.2)),
                ),
                _ => (s.text.clone(), Self::preview_ink(el), egui::Stroke::NONE),
            };
            let format = egui::text::TextFormat {
                font_id: egui::FontId::new(
                    size,
                    if mono {
                        egui::FontFamily::Monospace
                    } else {
                        body_font.clone()
                    },
                ),
                line_height: Some(size * lh),
                color,
                italics: s.italic || (el.italic && !mono),
                underline,
                ..Default::default()
            };
            // Bold has no egui font: headings already differ by size and
            // color, matching the app's editor preview. The first section's
            // offset doubles as the CSS first-line indent.
            job.append(&text, if first { indent_first } else { 0.0 }, format);
            first = false;
        }
        if job.text.is_empty() {
            // A blank line still occupies a row (the PDF export counts one
            // line for empty pushes such as sheet separators).
            let format = egui::text::TextFormat {
                font_id: egui::FontId::new(size, body_font.clone()),
                line_height: Some(size * lh),
                color: Self::preview_ink(el),
                ..Default::default()
            };
            job.append(" ", 0.0, format);
        }
        job
    }

    /// Gap after a block, mirroring the PDF export's default rhythm so the
    /// estimate and the export agree on unstyled documents.
    pub(crate) fn preview_gap(el: &ElStyle) -> f32 {
        el.space_after_pt.unwrap_or(el.size_pt * 0.45)
    }

    /// Zoom factor so a page fills the preview width, like a viewer's
    /// fit-width zoom. Unbounded by content (egui text stays crisp at any
    /// size); capped to avoid absurd window sizes, floored by the window's
    /// own minimum size in practice.
    pub(crate) fn preview_page_scale(avail: f32, page_w: f32) -> f32 {
        (avail / page_w.max(1.0)).min(4.0)
    }

    /// Display size for a preview image in preview units. Paged exports
    /// print pixels at 96dpi (0.75pt each), scaled to the preview; Html
    /// shows them 1:1. Either way images never upscale past the content.
    pub(crate) fn preview_image_size(
        w_px: u32,
        h_px: u32,
        content_w: f32,
        scale: f32,
        fmt: ExportFormat,
    ) -> (f32, f32) {
        let (mut w, mut h) = (w_px as f32, h_px as f32);
        if fmt != ExportFormat::Html {
            w *= 0.75 * scale;
            h *= 0.75 * scale;
        }
        if w > content_w {
            h *= content_w / w;
            w = content_w;
        }
        (w.max(1.0), h.max(1.0))
    }

    /// Cached texture for an export-preview image, keyed by source so each
    /// file uploads to the GPU once. Missing/unreadable images are `None`
    /// (the preview shows their alt text, like the exports do).
    /// Shell-first: this never blocks. Cache hits return immediately;
    /// anything else queues a background decode (after the shell has
    /// painted) and returns a placeholder until `poll_present_images`
    /// uploads the finished texture. Exports still read full-res bytes via
    /// `resolve_image_bytes`, so output quality is unaffected.
    pub(crate) fn export_preview_texture(
        &mut self,
        ctx: &egui::Context,
        src: &str,
    ) -> Option<egui::TextureHandle> {
        let key = format!("ariadne-export-src:{src}");
        if let Some(handle) = self.image_textures.get(&key) {
            return Some(handle.clone());
        }
        if self.present_image_failed.contains(src) {
            return None;
        }
        if self.present_image_pending.contains(src) {
            // Decode in flight: keep painting until the upload lands.
            ctx.request_repaint();
            return None;
        }
        if !self.present_shell_ready() {
            // Shell not up yet: placeholder this frame, queue after paint.
            ctx.request_repaint();
            return None;
        }
        self.queue_present_image(ctx, src);
        ctx.request_repaint();
        None
    }

    /// Render the staged export as styled pages: one continuous paper card
    /// for Html, one card per estimated page for Pdf/Docx with the `@page`
    /// size and margins. Measurement and rendering share the same laid-out
    /// galleys, so the breaks fall where the preview content does.
    /// Lay out every preview item (phase 2 of the rendered preview),
    /// caching galleys and sizes. Only rerun when the cache key changes;
    /// text/summary entries are preserved (they rebuild separately).
    pub(crate) fn measure_preview_items(
        &mut self,
        ctx: &egui::Context,
        items: &[PreviewItem],
        content_w: f32,
        scale: f32,
        fmt: ExportFormat,
    ) {
        let mut cache = PreviewCache {
            text: self.preview_cache.text.clone(),
            text_key: self.preview_cache.text_key,
            summary: self.preview_cache.summary.clone(),
            ..PreviewCache::default()
        };
        for item in items {
            match item {
                PreviewItem::Text {
                    job,
                    gap_after,
                    break_before,
                    code_pad,
                    ..
                } => {
                    let g = ctx.fonts_mut(|f| f.layout_job(job.clone()));
                    cache.heights.push(g.size().y + 2.0 * code_pad);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(Some(g));
                    cache.img_sizes.push(None);
                }
                PreviewItem::Rule {
                    gap_after,
                    break_before,
                } => {
                    cache.heights.push(8.0 * scale + 1.0);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(None);
                    cache.img_sizes.push(None);
                }
                PreviewItem::Image {
                    src,
                    gap_after,
                    break_before,
                    pad_top,
                    ..
                } => {
                    let dims = self
                        .resolve_image_bytes(src)
                        .and_then(|(bytes, _)| Self::image_dimensions(&bytes))
                        .map(|(w, h)| Self::preview_image_size(w, h, content_w, scale, fmt));
                    cache
                        .heights
                        .push(dims.map(|(_, h)| h).unwrap_or(18.0) + pad_top);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(None);
                    cache.img_sizes.push(dims);
                }
            }
        }

        self.preview_cache = cache;
    }

    /// Append one body-text block (separators, rules-as-text) for the
    /// rendered preview.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_preview_body(
        &mut self,
        ctx: &egui::Context,
        items: &mut Vec<PreviewItem>,
        text: &str,
        theme: &ExportTheme,
        content_w: f32,
        scale: f32,
        pending_break: &mut bool,
        fmt: ExportFormat,
    ) {
        self.push_preview_text(
            ctx,
            items,
            Self::parse_spans(text),
            &theme.body,
            theme.link_color,
            content_w,
            scale,
            false,
            0.0,
            pending_break,
            fmt,
        );
    }

    /// Append one laid-out text block for the rendered preview, folding the
    /// block's side margins (plus quote gutter / code padding for Html)
    /// into the job width so measuring matches rendering. A pending
    /// `break-after` from the previous block becomes this block's
    /// `break_before`. Quote bars and `pre` padding are Html chrome: the
    /// paged exports render plain paragraphs instead.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_preview_text(
        &mut self,
        ctx: &egui::Context,
        items: &mut Vec<PreviewItem>,
        spans: Vec<Span>,
        el: &ElStyle,
        link_color: Option<(u8, u8, u8)>,
        content_w: f32,
        scale: f32,
        quote: bool,
        code_pad: f32,
        pending_break: &mut bool,
        fmt: ExportFormat,
    ) {
        let chrome = fmt == ExportFormat::Html;
        let gutter = if quote && chrome { 9.0 * scale } else { 0.0 } + 2.0 * code_pad;
        let ml = el.margin_left.unwrap_or(0.0) * scale;
        let mr = el.margin_right.unwrap_or(0.0) * scale;
        let w = (content_w - ml - mr - gutter).max(10.0);
        let body_font = self.preview_font(ctx, el);
        let job = Self::preview_text_job(
            &spans,
            el,
            link_color,
            w,
            scale,
            el.text_indent.unwrap_or(0.0).max(0.0) * scale,
            fmt,
            &body_font,
        );
        items.push(PreviewItem::Text {
            job,
            indent_left: ml + if quote && chrome { 9.0 * scale } else { 0.0 } + code_pad,
            gap_after: Self::preview_gap(el) * scale,
            break_before: el.break_before || *pending_break,
            quote: quote && chrome,
            code_pad,
            break_after: el.break_after,
        });
        *pending_break = false;
    }

    /// Paint origin x for a preview galley inside its full-width rect.
    /// egui centers laid-out rows on x = 0 (see
    /// `preview_centered_rows_center_on_origin`), so Center starts half
    /// a width in and Right a full width in; Left starts at the rect.
    pub(crate) fn preview_text_origin(rect_x: f32, width: f32, align: egui::Align) -> f32 {
        match align {
            egui::Align::LEFT => rect_x,
            egui::Align::Center => rect_x + width / 2.0,
            egui::Align::RIGHT => rect_x + width,
        }
    }

    /// Paint one laid-out preview galley across its full job width so the
    /// job's halign takes effect. A shrink-wrapped `Label` would defeat
    /// centering (the galley is only as wide as its rows); allocating the
    /// wrap width and offsetting the origin by alignment renders
    /// left/center/right where the stylesheet puts them.
    pub(crate) fn paint_preview_galley(ui: &mut egui::Ui, galley: &std::sync::Arc<egui::Galley>) {
        let width = galley.job.wrap.max_width.max(1.0);
        let h = galley.size().y.max(1.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), egui::Sense::hover());
        let x = Self::preview_text_origin(rect.min.x, width, galley.job.halign);
        ui.painter().galley(
            egui::Pos2::new(x, rect.min.y),
            galley.clone(),
            Color32::GRAY,
        );
    }

    /// Render a slice of laid-out preview items (one page, or the whole
    /// continuous card), with code backgrounds, quote bars, and images.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_preview_items(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        items: &[PreviewItem],
        galleys: &[Option<std::sync::Arc<egui::Galley>>],
        img_sizes: &[Option<(f32, f32)>],
        content_w: f32,
        base_indent: f32,
        scale: f32,
        start: usize,
        end: usize,
    ) {
        for (i, item) in items.iter().enumerate().take(end).skip(start) {
            match item {
                PreviewItem::Text {
                    job,
                    indent_left,
                    gap_after,
                    quote,
                    code_pad,
                    ..
                } => {
                    let Some(g) = galleys.get(i).and_then(|g| g.clone()) else {
                        continue;
                    };
                    let indent = base_indent + indent_left;
                    if *quote {
                        let bar_w = (3.0 * scale).max(1.0);
                        let gap_w = 6.0 * scale;
                        ui.horizontal(|ui| {
                            ui.add_space((indent - bar_w - gap_w).max(0.0));
                            let h = g.size().y;
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(bar_w, h), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(rect, 0.0, Color32::from_rgb(200, 200, 200));
                            ui.add_space(gap_w);
                            Self::paint_preview_galley(ui, &g);
                        });
                    } else if *code_pad > 0.0 {
                        ui.horizontal(|ui| {
                            ui.add_space(indent);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(244, 244, 244))
                                .inner_margin(egui::Margin::same(code_pad.clamp(0.0, 100.0) as i8))
                                .show(ui, |ui| {
                                    Self::paint_preview_galley(ui, &g);
                                });
                        });
                    } else {
                        // Centered/right-aligned blocks: the text layout
                        // centers rows on x=0 (right ends at 0), so shift the
                        // label so the block sits centered (or right) within
                        // the wrap width it was laid out for.
                        let shift = match job.halign {
                            egui::Align::Center => {
                                ((job.wrap.max_width - g.size().x) / 2.0).max(0.0)
                            }
                            egui::Align::RIGHT => (job.wrap.max_width - g.size().x).max(0.0),
                            _ => 0.0,
                        };
                        ui.horizontal(|ui| {
                            ui.add_space(indent + shift);
                            ui.add(egui::Label::new(g));
                        });
                    }
                    ui.add_space(*gap_after);
                }
                PreviewItem::Rule { gap_after, .. } => {
                    ui.horizontal(|ui| {
                        ui.add_space(base_indent);
                        ui.add_space(4.0 * scale);
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(content_w.max(10.0), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().line_segment(
                            [rect.left_top(), rect.right_top()],
                            egui::Stroke::new(1.0, Color32::from_rgb(180, 180, 180)),
                        );
                        ui.add_space(4.0 * scale);
                    });
                    ui.add_space(*gap_after);
                }
                PreviewItem::Image {
                    src,
                    alt,
                    gap_after,
                    pad_top,
                    ..
                } => {
                    ui.add_space(*pad_top);
                    let dims = img_sizes.get(i).copied().flatten();
                    let texture = self.export_preview_texture(ctx, src);
                    match (texture, dims) {
                        (Some(handle), Some((dw, dh))) => {
                            ui.horizontal(|ui| {
                                ui.add_space(base_indent);
                                ui.add(
                                    egui::Image::new(&handle).fit_to_exact_size(Vec2::new(dw, dh)),
                                );
                            });
                        }
                        _ => {
                            ui.horizontal(|ui| {
                                ui.add_space(base_indent);
                                ui.label(
                                    RichText::new(format!(
                                        "[image: {}]",
                                        if alt.is_empty() { "untitled" } else { alt }
                                    ))
                                    .italics()
                                    .color(Color32::from_rgb(120, 120, 120)),
                                );
                            });
                        }
                    }
                    ui.add_space(*gap_after);
                }
            }
        }
    }

    pub(crate) fn show_rendered_preview(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        fmt: ExportFormat,
        docs: &[PreviewDoc],
        css: &str,
    ) {
        let theme = ExportTheme::from_css(css);
        let paged = matches!(fmt, ExportFormat::Pdf | ExportFormat::Docx);
        let avail = ui.available_width().max(120.0);
        // Geometry: paged formats zoom the whole page to fill the preview
        // width (viewer-style fit-width); Html reflows its card to fill it.
        let (scale, content_w, page) = if paged {
            let ((pw, ph), m) = Self::preview_page_geometry(&theme, fmt);
            let s = Self::preview_page_scale(avail, pw);
            let cw = ((pw - m[1] - m[3]) * s).max(50.0);
            (s, cw, Some(((pw, ph), m)))
        } else {
            let card = avail;
            (1.0, (card - 64.0).max(50.0), None)
        };
        // Phase 1: build every item (no UI yet).
        let mut items: Vec<PreviewItem> = Vec::new();
        let mut pending_break = false;
        for (k, doc) in docs.iter().enumerate() {
            if k > 0 {
                // Sheet separators mirror each export: a rule for Html,
                // blank/"---"/blank body lines for Pdf, one "---" for Docx.
                if fmt == ExportFormat::Html {
                    items.push(PreviewItem::Rule {
                        gap_after: Self::preview_gap(&theme.body) * scale + 12.0 * scale,
                        break_before: theme.body.break_before || pending_break,
                    });
                    pending_break = false;
                } else {
                    if fmt == ExportFormat::Pdf {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            "",
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    self.push_preview_body(
                        ctx,
                        &mut items,
                        "---",
                        &theme,
                        content_w,
                        scale,
                        &mut pending_break,
                        fmt,
                    );
                    if fmt == ExportFormat::Pdf {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            "",
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                }
            }
            self.push_preview_text(
                ctx,
                &mut items,
                Self::parse_spans(&doc.title),
                &theme.title,
                theme.link_color,
                content_w,
                scale,
                false,
                0.0,
                &mut pending_break,
                fmt,
            );
            for b in &doc.blocks {
                match b {
                    Block::Heading(n, t) => {
                        let el = if *n <= 1 {
                            &theme.h1
                        } else if *n == 2 {
                            &theme.h2
                        } else {
                            &theme.h3
                        };
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            el,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Bullet(t) => {
                        let mut spans = vec![Span {
                            text: "\u{2022}  ".to_string(),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Numbered(n, t) => {
                        let mut spans = vec![Span {
                            text: format!("{n}.  "),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Task(done, t) => {
                        let mark = if *done { "\u{2611}" } else { "\u{2610}" };
                        let mut spans = vec![Span {
                            text: format!("{mark}  "),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Quote(t) => {
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            &theme.quote,
                            theme.link_color,
                            content_w,
                            scale,
                            true,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Code(c) => {
                        if fmt == ExportFormat::Html {
                            let spans = vec![Span {
                                text: c.clone(),
                                bold: false,
                                italic: false,
                                code: true,
                                href: None,
                            }];
                            self.push_preview_text(
                                ctx,
                                &mut items,
                                spans,
                                &theme.code,
                                theme.link_color,
                                content_w,
                                scale,
                                false,
                                theme.code.size_pt * scale,
                                &mut pending_break,
                                fmt,
                            );
                        } else {
                            // The paged exports lay out one paragraph per
                            // source line, with no frame.
                            for line in c.lines() {
                                let spans = vec![Span {
                                    text: line.to_string(),
                                    bold: false,
                                    italic: false,
                                    code: true,
                                    href: None,
                                }];
                                self.push_preview_text(
                                    ctx,
                                    &mut items,
                                    spans,
                                    &theme.code,
                                    theme.link_color,
                                    content_w,
                                    scale,
                                    false,
                                    0.0,
                                    &mut pending_break,
                                    fmt,
                                );
                            }
                        }
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        for line in Self::table_text_rows(headers, rows, aligns) {
                            let spans = vec![Span {
                                text: line,
                                bold: false,
                                italic: false,
                                code: true,
                                href: None,
                            }];
                            self.push_preview_text(
                                ctx,
                                &mut items,
                                spans,
                                &theme.code,
                                theme.link_color,
                                content_w,
                                scale,
                                false,
                                0.0,
                                &mut pending_break,
                                fmt,
                            );
                        }
                    }
                    Block::Math { text, .. } => {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            text,
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Hr => {
                        if fmt == ExportFormat::Html {
                            items.push(PreviewItem::Rule {
                                gap_after: Self::preview_gap(&theme.body) * scale,
                                break_before: theme.body.break_before || pending_break,
                            });
                            pending_break = false;
                        } else {
                            // Paged exports print a literal "---" paragraph.
                            self.push_preview_body(
                                ctx,
                                &mut items,
                                "---",
                                &theme,
                                content_w,
                                scale,
                                &mut pending_break,
                                fmt,
                            );
                        }
                    }
                    Block::Para(t) => {
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Image { alt, src } => {
                        items.push(PreviewItem::Image {
                            src: src.clone(),
                            alt: alt.clone(),
                            gap_after: Self::preview_gap(&theme.body) * scale,
                            break_before: theme.body.break_before || pending_break,
                            // The PDF export pads images by 6pt from above.
                            pad_top: if fmt == ExportFormat::Pdf {
                                6.0 * scale
                            } else {
                                0.0
                            },
                        });
                        pending_break = false;
                    }
                }
                // A trailing `break-after` forces the next block on, which the
                // paginator reads as a break-before.
                if let Some(last) = items.last() {
                    let after = match last {
                        PreviewItem::Text {
                            job: _,
                            indent_left: _,
                            gap_after: _,
                            break_before: _,
                            quote: _,
                            code_pad: _,
                            break_after,
                        } => *break_after,
                        _ => false,
                    };
                    if after {
                        pending_break = true;
                    }
                }
            }
        }
        // Phase 2: measure, cached by content hash. Font shaping is the
        // expensive part; the jobs above rebuild cheaply, and the cached
        // galleys are reused verbatim by phase 3.
        let key = Self::preview_cache_key(fmt, css, docs, content_w);
        if self.preview_cache.key != Some(key) {
            self.measure_preview_items(ctx, &items, content_w, scale, fmt);
            self.preview_cache.key = Some(key);
        }
        let galleys = self.preview_cache.galleys.clone();
        let heights = self.preview_cache.heights.clone();
        let gaps = self.preview_cache.gaps.clone();
        let forced = self.preview_cache.forced.clone();
        let img_sizes = self.preview_cache.img_sizes.clone();
        // Phase 3: render. Paged formats flow items into page cards; Html
        // renders one continuous paper card.
        ui.spacing_mut().item_spacing.y = 0.0;
        if !paged {
            let card_w = content_w + 64.0;
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(6.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Force the full card width even when lines are short.
                    ui.set_min_width(card_w);
                    ui.add_space(32.0);
                    self.show_preview_items(
                        ctx,
                        ui,
                        &items,
                        &galleys,
                        &img_sizes,
                        content_w,
                        32.0,
                        scale,
                        0,
                        items.len(),
                    );
                    ui.add_space(32.0);
                });
            return;
        }
        let ((pw, _ph), m) = page.unwrap();
        let page_w = pw * scale;
        let usable_h = ((_ph - m[0] - m[2]) * scale).max(40.0);
        if items.is_empty() {
            ui.label(
                RichText::new("Page 1 of 1 — estimated")
                    .small()
                    .color(self.theme.text_dim()),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.set_min_width(page_w);
                    ui.add_space(m[0] * scale);
                    ui.add_space(usable_h.min(120.0));
                    ui.add_space(m[2] * scale);
                });
            return;
        }
        let pages = Self::paginate(&heights, &gaps, &forced, usable_h);
        let page_count = pages.iter().max().map(|p| p + 1).unwrap_or(1);
        let mut start = 0;
        for pg in 0..page_count {
            let end = pages
                .iter()
                .enumerate()
                .skip(start)
                .take_while(|(_, p)| **p == pg)
                .map(|(i, _)| i + 1)
                .last()
                .unwrap_or(start);
            if end <= start {
                break;
            }
            ui.label(
                RichText::new(format!("Page {} of {page_count} — estimated", pg + 1))
                    .small()
                    .color(self.theme.text_dim()),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_min_width(page_w);
                    ui.add_space(m[0] * scale);
                    self.show_preview_items(
                        ctx,
                        ui,
                        &items,
                        &galleys,
                        &img_sizes,
                        content_w,
                        m[3] * scale,
                        scale,
                        start,
                        end,
                    );
                    ui.add_space(m[2] * scale);
                });
            ui.add_space(16.0);
            start = end;
        }
    }
}
