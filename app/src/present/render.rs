//! Slide layout and painting: text blocks, titles, images and grids at any
//! aspect, shared by the audience window and the thumbnails.

use egui::{Color32, FontId, RichText, Vec2};

use crate::{Block, Slide, SlideLayout, SlideScheme, WritingApp};

impl WritingApp {
    /// One text visual (heading, list, quote, or code) at presentation size.
    /// Images, notes, and rules are handled by the caller. Headings use the
    /// header font, body blocks use the body font; code stays monospace.
    pub(crate) fn render_text_block(
        &self,
        ui: &mut egui::Ui,
        block: &Block,
        scale: f32,
        scheme: &SlideScheme,
        header_font: &egui::FontFamily,
        body_font: &egui::FontFamily,
    ) {
        match block {
            Block::Heading(level, text) => {
                let size = match level {
                    3 => 28.0,
                    4 => 24.0,
                    _ => 20.0,
                } * scale;
                ui.label(
                    RichText::new(Self::heading_plain_text(text))
                        .font(FontId::new(size, header_font.clone()))
                        .strong()
                        .color(scheme.bright),
                );
                ui.add_space(4.0 * scale);
            }
            Block::Bullet(text) => {
                ui.label(
                    RichText::new(format!("\u{2022}  {}", Self::heading_plain_text(text)))
                        .font(FontId::new(24.0 * scale, body_font.clone()))
                        .color(scheme.main),
                );
                ui.add_space(6.0 * scale);
            }
            Block::Numbered(n, text) => {
                ui.label(
                    RichText::new(format!("{n}.  {}", Self::heading_plain_text(text)))
                        .font(FontId::new(24.0 * scale, body_font.clone()))
                        .color(scheme.main),
                );
                ui.add_space(6.0 * scale);
            }
            Block::Task(done, text) => {
                let box_glyph = if *done { "\u{2611}" } else { "\u{2610}" };
                ui.label(
                    RichText::new(format!("{box_glyph}  {}", Self::heading_plain_text(text)))
                        .font(FontId::new(24.0 * scale, body_font.clone()))
                        .color(scheme.main),
                );
                ui.add_space(6.0 * scale);
            }
            Block::Quote(text) => {
                ui.label(
                    RichText::new(Self::heading_plain_text(text))
                        .font(FontId::new(24.0 * scale, body_font.clone()))
                        .italics()
                        .color(scheme.dim),
                );
                ui.add_space(6.0 * scale);
            }
            Block::Code(code) => {
                for line in code.lines() {
                    ui.label(
                        RichText::new(line)
                            .font(FontId::monospace(18.0 * scale))
                            .color(scheme.main),
                    );
                }
                ui.add_space(6.0 * scale);
            }
            Block::Table {
                headers,
                rows,
                aligns,
            } => {
                for line in Self::table_text_rows(headers, rows, aligns) {
                    ui.label(
                        RichText::new(line)
                            .font(FontId::monospace(14.0 * scale))
                            .color(scheme.main),
                    );
                }
                ui.add_space(6.0 * scale);
            }
            Block::Math { text, .. } => {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(text)
                            .font(FontId::new(22.0 * scale, body_font.clone()))
                            .italics()
                            .color(scheme.main),
                    );
                });
                ui.add_space(6.0 * scale);
            }
            Block::Para(_) | Block::Hr | Block::Image { .. } => {}
        }
    }

    /// Estimated height of the split-slide text column (title plus text
    /// visuals, same spacing as `render_slide` uses). egui lays top-down
    /// children from the top, so `with_main_align(Center)` never centered
    /// the column — it hugged the top. Measuring up front lets the caller
    /// pad the top by half the remainder for true vertical centering.
    /// Wrapping is estimated from character count; close enough that the
    /// column lands centered within a few points either way.
    pub(crate) fn estimate_split_text_height(slide: &Slide, content_w: f32, scale: f32) -> f32 {
        fn wrapped_h(text: &str, font_size: f32, width: f32) -> f32 {
            if width <= 0.0 {
                return font_size * 1.3;
            }
            let avg_char_w = (font_size * 0.55).max(1.0);
            let per_line = (width / avg_char_w).max(1.0);
            let lines = (text.chars().count() as f32 / per_line).ceil().max(1.0);
            lines * font_size * 1.3
        }
        let mut h = if slide.title.is_empty() {
            22.0 * scale * 1.3
        } else {
            wrapped_h(&slide.title, 44.0 * scale, content_w)
        };
        let mut has_text = false;
        for block in &slide.visual {
            match block {
                Block::Heading(level, text) => {
                    let size = match level {
                        3 => 28.0,
                        4 => 24.0,
                        _ => 20.0,
                    } * scale;
                    h += 4.0 * scale + wrapped_h(&Self::heading_plain_text(text), size, content_w);
                    has_text = true;
                }
                Block::Bullet(text) => {
                    let size = 24.0 * scale;
                    let plain = format!("\u{2022}  {}", Self::heading_plain_text(text));
                    h += 6.0 * scale + wrapped_h(&plain, size, content_w);
                    has_text = true;
                }
                Block::Numbered(n, text) => {
                    let size = 24.0 * scale;
                    let plain = format!("{n}.  {}", Self::heading_plain_text(text));
                    h += 6.0 * scale + wrapped_h(&plain, size, content_w);
                    has_text = true;
                }
                Block::Task(done, text) => {
                    let size = 24.0 * scale;
                    let plain = format!(
                        "{}  {}",
                        if *done { "\u{2611}" } else { "\u{2610}" },
                        Self::heading_plain_text(text)
                    );
                    h += 6.0 * scale + wrapped_h(&plain, size, content_w);
                    has_text = true;
                }
                Block::Quote(text) => {
                    let size = 24.0 * scale;
                    h += 6.0 * scale + wrapped_h(&Self::heading_plain_text(text), size, content_w);
                    has_text = true;
                }
                Block::Code(code) => {
                    let size = 18.0 * scale;
                    let mut lines = 0.0;
                    for line in code.lines() {
                        lines += 1.0;
                        // Long code lines wrap like the labels do.
                        if !line.is_empty() {
                            let avg_char_w = (size * 0.6).max(1.0);
                            let per_line = (content_w / avg_char_w).max(1.0);
                            let extra =
                                (line.chars().count() as f32 / per_line).ceil().max(1.0) - 1.0;
                            lines += extra.max(0.0);
                        }
                    }
                    h += lines * size * 1.3 + 6.0 * scale;
                    if lines > 0.0 {
                        has_text = true;
                    }
                }
                Block::Table {
                    headers,
                    rows,
                    aligns,
                } => {
                    let size = 14.0 * scale;
                    let lines = Self::table_text_rows(headers, rows, aligns).len() as f32;
                    h += lines.max(1.0) * size * 1.3 + 6.0 * scale;
                    has_text = true;
                }
                Block::Math { text, .. } => {
                    let size = 22.0 * scale;
                    h += 6.0 * scale + wrapped_h(text, size, content_w);
                    has_text = true;
                }
                Block::Para(_) | Block::Hr | Block::Image { .. } => {}
            }
        }
        if has_text {
            h += 14.0 * scale;
        }
        h
    }

    /// Slide title at presentation size (or the untitled marker).
    /// Uses the header font.
    pub(crate) fn render_slide_title(
        &self,
        ui: &mut egui::Ui,
        slide: &Slide,
        scale: f32,
        scheme: &SlideScheme,
        header_font: &egui::FontFamily,
    ) {
        if slide.title.is_empty() {
            ui.label(
                RichText::new("(untitled)")
                    .font(FontId::new(22.0 * scale, header_font.clone()))
                    .italics()
                    .color(scheme.dim),
            );
        } else {
            ui.label(
                RichText::new(&slide.title)
                    .font(FontId::new(44.0 * scale, header_font.clone()))
                    .strong()
                    .color(scheme.bright),
            );
        }
    }

    /// Missing-image placeholder at presentation size. Uses the body font.
    pub(crate) fn render_missing_image(
        &self,
        ui: &mut egui::Ui,
        alt: &str,
        scale: f32,
        scheme: &SlideScheme,
        body_font: &egui::FontFamily,
    ) {
        ui.label(
            RichText::new(format!(
                "[image: {}]",
                if alt.is_empty() { "untitled" } else { alt }
            ))
            .font(FontId::new(18.0 * scale, body_font.clone()))
            .italics()
            .color(scheme.dim),
        );
    }

    /// Paint `src` center-cropped to fill exactly `target` (like a slide
    /// background). Allocates precisely `target`, so surrounding layout is
    /// unaffected — no clip scrollers, no out-of-flow painting.
    /// `body_font` is only for the missing-image fallback.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_cover_image(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        alt: &str,
        src: &str,
        target: Vec2,
        scale: f32,
        scheme: &SlideScheme,
        body_font: &egui::FontFamily,
    ) {
        match self.export_preview_texture(ctx, src) {
            Some(handle) => {
                let native = handle.size_vec2();
                if native.x <= 0.0 || native.y <= 0.0 {
                    self.render_missing_image(ui, alt, scale, scheme, body_font);
                    return;
                }
                let (rect, _) = ui.allocate_exact_size(target, egui::Sense::hover());
                // Cover scale, then the centered source region for that scale.
                let s = (target.x / native.x).max(target.y / native.y);
                let need = Vec2::new(target.x / s, target.y / s);
                let src_min = ((native - need) * 0.5).max(Vec2::ZERO);
                let uv = egui::Rect::from_min_size(
                    egui::Pos2::new(src_min.x / native.x, src_min.y / native.y),
                    Vec2::new(need.x / native.x, need.y / native.y),
                );
                ui.painter()
                    .with_clip_rect(rect)
                    .image(handle.id(), rect, uv, Color32::WHITE);
            }
            None => self.render_missing_image(ui, alt, scale, scheme, body_font),
        }
    }

    /// One grid cell: cover image when resolvable, otherwise a fixed-size
    /// missing-image box so the grid stays aligned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_grid_cell(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        alt: &str,
        src: &str,
        size: Vec2,
        scale: f32,
        scheme: &SlideScheme,
        body_font: &egui::FontFamily,
    ) {
        if self.export_preview_texture(ctx, src).is_some() {
            self.render_cover_image(ctx, ui, alt, src, size, scale, scheme, body_font);
        } else {
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("[image: {}]", if alt.is_empty() { "untitled" } else { alt }),
                FontId::new((18.0 * scale).max(10.0), body_font.clone()),
                scheme.dim,
            );
        }
    }

    /// Grid up to four images into `area` (silent first-4): one fills it,
    /// two split along the shorter side (columns when wide, rows when
    /// tall), three use two on top plus one full-width below, four form
    /// a 2x2. Cells tile exactly with no gutters and center-crop, matching
    /// the full-bleed cover grids of the PDF/PPTX exports.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_image_grid(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        images: &[(String, String)],
        area: Vec2,
        scale: f32,
        scheme: &SlideScheme,
        body_font: &egui::FontFamily,
    ) {
        let n = images.len().min(4);
        if n == 0 {
            return;
        }
        if n == 1 {
            let (alt, src) = &images[0];
            self.render_cover_image(ctx, ui, alt, src, area, scale, scheme, body_font);
            return;
        }
        // Exact-fit cells: silence the container's item spacing so the
        // cells sum to precisely `area` with no slivers between them.
        let old_spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if n == 2 {
            // Single divider runs parallel to the shorter side (split the
            // long axis): wide areas get side-by-side columns, tall areas
            // get stacked rows. Ties go to columns.
            if area.x >= area.y {
                let cw = (area.x / 2.0).max(20.0);
                let (a0, s0) = &images[0];
                let (a1, s1) = &images[1];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    self.render_grid_cell(
                        ctx,
                        ui,
                        a0,
                        s0,
                        Vec2::new(cw, area.y),
                        scale,
                        scheme,
                        body_font,
                    );
                    self.render_grid_cell(
                        ctx,
                        ui,
                        a1,
                        s1,
                        Vec2::new(cw, area.y),
                        scale,
                        scheme,
                        body_font,
                    );
                });
            } else {
                let ch = (area.y / 2.0).max(20.0);
                let (a0, s0) = &images[0];
                let (a1, s1) = &images[1];
                self.render_grid_cell(
                    ctx,
                    ui,
                    a0,
                    s0,
                    Vec2::new(area.x, ch),
                    scale,
                    scheme,
                    body_font,
                );
                self.render_grid_cell(
                    ctx,
                    ui,
                    a1,
                    s1,
                    Vec2::new(area.x, ch),
                    scale,
                    scheme,
                    body_font,
                );
            }
            ui.spacing_mut().item_spacing = old_spacing;
            return;
        }
        let cw = (area.x / 2.0).max(20.0);
        let ch = (area.y / 2.0).max(20.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (a0, s0) = &images[0];
            let (a1, s1) = &images[1];
            self.render_grid_cell(ctx, ui, a0, s0, Vec2::new(cw, ch), scale, scheme, body_font);
            self.render_grid_cell(ctx, ui, a1, s1, Vec2::new(cw, ch), scale, scheme, body_font);
        });
        if n == 3 {
            let (a2, s2) = &images[2];
            self.render_grid_cell(
                ctx,
                ui,
                a2,
                s2,
                Vec2::new(area.x, ch),
                scale,
                scheme,
                body_font,
            );
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (a2, s2) = &images[2];
                let (a3, s3) = &images[3];
                self.render_grid_cell(ctx, ui, a2, s2, Vec2::new(cw, ch), scale, scheme, body_font);
                self.render_grid_cell(ctx, ui, a3, s3, Vec2::new(cw, ch), scale, scheme, body_font);
            });
        }
        ui.spacing_mut().item_spacing = old_spacing;
    }

    /// Render one slide's title plus visuals (never the speaker notes).
    /// `layout` comes from [`slide_layouts`](Self::slide_layouts); `row_h`
    /// is the split row height, measured by the caller where available
    /// sizes are valid (it's meaningless inside horizontal layouts).
    /// `index` selects the rotating custom background (`slide i` uses
    /// `colors[i % len]`) and drives the scheme for the whole slide.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_slide(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slide: &Slide,
        index: usize,
        scale: f32,
        layout: SlideLayout,
        row_h: f32,
    ) {
        let scheme = self.slide_scheme(index);
        let header_font = self.present_header_font(ctx);
        let body_font = self.present_body_font(ctx);
        match layout {
            SlideLayout::FullBleed => {
                let target = Vec2::new(
                    ui.available_width().max(80.0),
                    ui.available_height().max(80.0),
                );
                if let Some((alt, src)) = slide.visual.iter().find_map(|b| match b {
                    Block::Image { alt, src } => Some((alt.clone(), src.clone())),
                    _ => None,
                }) {
                    self.render_cover_image(
                        ctx, ui, &alt, &src, target, scale, &scheme, &body_font,
                    );
                }
            }
            SlideLayout::Split { image_left } => {
                // Text on one side, images gridding the entire other half
                // edge-to-edge: the row is exactly `row_h` tall (passed in,
                // measured where available sizes are valid), the text is
                // vertically centered in its half, images center-crop to
                // their grid cells. The halves touch with no gap; grid gaps
                // show the slide background.
                let half_w = (ui.available_width() / 2.0).max(80.0);
                let images: Vec<(String, String)> = slide
                    .visual
                    .iter()
                    .filter_map(|b| match b {
                        Block::Image { alt, src } => Some((alt.clone(), src.clone())),
                        _ => None,
                    })
                    .take(4)
                    .collect();
                // Generous side padding so text never touches the slide or
                // image edges.
                let pad_l = (half_w * 0.12).max(20.0 * scale);
                let pad_r = (half_w * 0.05).max(12.0 * scale);
                let content_w = (half_w - pad_l - pad_r).max(40.0);
                // True vertical centering: egui's `with_main_align(Center)`
                // only centers content *within* widgets, not the whole
                // text column within its half, so top-down layout always
                // hugged the top. Estimate the text height up front and
                // pad the top by half the remainder.
                let text_h = Self::estimate_split_text_height(slide, content_w, scale);
                let top_pad = ((row_h - text_h) / 2.0).max(0.0);
                let has_text = slide.visual.iter().any(|b| {
                    matches!(
                        b,
                        Block::Heading(_, _)
                            | Block::Bullet(_)
                            | Block::Numbered(_, _)
                            | Block::Task(_, _)
                            | Block::Quote(_)
                            | Block::Code(_)
                    )
                });
                let scheme_c = scheme;
                let header_c = header_font.clone();
                let body_c = body_font.clone();
                let text_side = |s: &mut Self, ui: &mut egui::Ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(half_w, row_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.add_space(top_pad);
                            ui.horizontal(|ui| {
                                ui.add_space(pad_l);
                                ui.vertical(|ui| {
                                    ui.set_width(content_w);
                                    s.render_slide_title(ui, slide, scale, &scheme_c, &header_c);
                                    if has_text {
                                        ui.add_space(14.0 * scale);
                                    }
                                    for block in &slide.visual {
                                        s.render_text_block(
                                            ui, block, scale, &scheme_c, &header_c, &body_c,
                                        );
                                    }
                                });
                                // Trailing pad: `pad_r` is subtracted from
                                // `content_w` above, so it must be allocated
                                // here or the text column shrinks and the
                                // image half drifts off the slide edge.
                                ui.add_space(pad_r);
                            });
                        },
                    );
                };
                let scheme_i = scheme;
                let body_i = body_font.clone();
                let image_side = |s: &mut Self, ui: &mut egui::Ui| {
                    s.render_image_grid(
                        ctx,
                        ui,
                        &images,
                        Vec2::new(half_w, row_h),
                        scale,
                        &scheme_i,
                        &body_i,
                    );
                };
                ui.horizontal_top(|ui| {
                    // No gap between halves: like the exports, the text
                    // column and the image half touch exactly.
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Each side gets its own vertical child so the columns
                    // lay out (and advance) independently.
                    if image_left {
                        ui.vertical(|ui| {
                            image_side(self, ui);
                        });
                        ui.vertical(|ui| {
                            text_side(self, ui);
                        });
                    } else {
                        ui.vertical(|ui| {
                            text_side(self, ui);
                        });
                        ui.vertical(|ui| {
                            image_side(self, ui);
                        });
                    }
                });
            }
            SlideLayout::Grid => {
                // Text-free multi-image: full-slide 2x2 cover grid. Height
                // is `row_h` (not the full available height) so the
                // counter strip below survives in the audience window; in
                // minis `row_h` equals the card height, so they are
                // unchanged.
                let target = Vec2::new(ui.available_width().max(80.0), row_h.max(80.0));
                let images: Vec<(String, String)> = slide
                    .visual
                    .iter()
                    .filter_map(|b| match b {
                        Block::Image { alt, src } => Some((alt.clone(), src.clone())),
                        _ => None,
                    })
                    .take(4)
                    .collect();
                self.render_image_grid(ctx, ui, &images, target, scale, &scheme, &body_font);
            }
            SlideLayout::Stacked => {
                self.render_slide_title(ui, slide, scale, &scheme, &header_font);
                if !slide.visual.is_empty() {
                    ui.add_space(14.0 * scale);
                }
                for block in &slide.visual {
                    match block {
                        Block::Image { alt, src } => {
                            match self.export_preview_texture(ctx, src) {
                                Some(handle) => {
                                    let native = handle.size_vec2();
                                    let max_w = ui.available_width().max(80.0);
                                    let max_h = 420.0 * scale;
                                    let fit =
                                        (max_w / native.x).min(max_h / native.y).clamp(0.05, 1.0);
                                    ui.add(
                                        egui::Image::new(&handle).fit_to_exact_size(native * fit),
                                    );
                                }
                                None => {
                                    self.render_missing_image(ui, alt, scale, &scheme, &body_font)
                                }
                            }
                            ui.add_space(6.0 * scale);
                        }
                        _ => self.render_text_block(
                            ui,
                            block,
                            scale,
                            &scheme,
                            &header_font,
                            &body_font,
                        ),
                    }
                }
            }
        }
    }

    /// Audience window contents: the current slide only, edge-to-edge like
    /// the exports. No counter and no reserved strips: the console shows
    /// the slide number. Speaker notes never render here.
    pub(crate) fn render_audience_viewport(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // Valid here (vertical context): every layout below derives its
        // sizes from this, never from inside a horizontal row.
        let avail = ui.available_size();
        let slides = self.present_slides_cached();
        let total = slides.len();
        if total == 0 {
            ui.centered_and_justified(|ui| {
                ui.label("Nothing to present.");
            });
            return;
        }
        if self.present_index >= total {
            self.present_index = total - 1;
        }
        let slide = slides[self.present_index].clone();
        let layouts = self.present_layouts_cached();
        let layout = layouts[self.present_index];
        let slide_idx = self.present_index;
        let scheme = self.slide_scheme(slide_idx);
        let body_font = self.present_body_font(ctx);
        if layout == SlideLayout::FullBleed {
            // Lone image: cover the whole window edge-to-edge.
            let target = Vec2::new(avail.x.max(80.0), avail.y.max(80.0));
            if let Some((alt, src)) = slide.visual.iter().find_map(|b| match b {
                Block::Image { alt, src } => Some((alt.clone(), src.clone())),
                _ => None,
            }) {
                self.render_cover_image(ctx, ui, &alt, &src, target, 1.0, &scheme, &body_font);
            }
            return;
        }
        let scale = (avail.x / 900.0).clamp(0.7, 1.6);
        if layout != SlideLayout::Stacked {
            // Split and grid slides fill the whole window edge-to-edge,
            // exactly like the PDF/PPTX exports.
            self.render_slide(ctx, ui, &slide, slide_idx, scale, layout, avail.y);
            return;
        }
        // Vertical centering: flexible space above and below the slide.
        ui.vertical(|ui| {
            ui.add_space(ui.available_height() * 0.08);
            ui.horizontal(|ui| {
                let margin = (ui.available_width() * 0.1).clamp(24.0, 140.0);
                ui.add_space(margin);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    self.render_slide(ctx, ui, &slide, slide_idx, scale, layout, avail.y);
                });
            });
        });
    }
}
