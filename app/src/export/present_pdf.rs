//! PDF export of a presentation: one page per slide, in the chosen aspect.

use crate::{
    pdf_family_for, Block, ElStyle, ExportAlign, ExportTheme, ImageStore, PdfBlock, PdfFamily,
    PdfImage, PdfPlaced, PdfPlacedImage, PresentAspect, SlideLayout, WritingApp,
};

impl WritingApp {
    /// Place a presenter image filling a slide box exactly (like the PPTX
    /// cover images and the audience window): center-crop the pixels to the
    /// box aspect and re-encode as PNG, so images run all the way to the
    /// slide edges with no bars. Falls back to contain-fit of the original
    /// bytes when decoding fails.
    pub(crate) fn present_pdf_cover_placed(
        img: &PdfImage,
        bx: f32,
        btop: f32,
        bw: f32,
        bh: f32,
    ) -> PdfPlacedImage {
        let bw = bw.max(1.0);
        let bh = bh.max(1.0);
        let mut bytes = img.bytes.clone();
        let mut kind = img.kind;
        let target = bw / bh;
        if target.is_finite() && target > 0.0 {
            if let Ok(decoded) = image::load_from_memory(&img.bytes) {
                let (iw, ih) = (decoded.width(), decoded.height());
                if iw > 0 && ih > 0 {
                    let current = iw as f32 / ih as f32;
                    if (current - target).abs() / target.max(0.01) > 0.005 {
                        let (cw, ch) = if current > target {
                            (((ih as f32 * target).round() as u32).max(1), ih)
                        } else {
                            (iw, (((iw as f32 / target).round()) as u32).max(1))
                        };
                        let (cw, ch) = (cw.min(iw), ch.min(ih));
                        if cw > 0 && ch > 0 {
                            let cropped = decoded.crop_imm((iw - cw) / 2, (ih - ch) / 2, cw, ch);
                            let mut buf = std::io::Cursor::new(Vec::new());
                            if cropped.write_to(&mut buf, image::ImageFormat::Png).is_ok() {
                                bytes = buf.into_inner();
                                kind = "png";
                            }
                        }
                    }
                }
            }
        }
        PdfPlacedImage {
            alt: img.alt.clone(),
            bytes,
            kind,
            x: bx,
            top: btop,
            w: bw,
            h: bh,
        }
    }

    /// 16:9 slide PDF for the presenter Style tab: one page per slide with
    /// the rotating background, header/body fonts, and contrast text.
    /// Speaker notes are never rendered here (they live in the PPTX notes
    /// slides instead).
    pub(crate) fn export_present_pdf_bytes(
        &mut self,
        aspect: PresentAspect,
    ) -> (Vec<u8>, Vec<String>) {
        let slides = self.present_slides_cached();
        if slides.is_empty() {
            return (Vec::new(), vec!["Nothing to present".to_string()]);
        }
        let dims = aspect.pdf_dims();
        const MARGINS: [f32; 4] = [48.0, 48.0, 48.0, 48.0];
        let header_family = self.present_header_family();
        let body_family = self.present_body_family();
        let header_pdf = header_family
            .as_deref()
            .map(pdf_family_for)
            .unwrap_or(PdfFamily::Sans);
        let body_pdf = body_family
            .as_deref()
            .map(pdf_family_for)
            .unwrap_or(PdfFamily::Sans);
        let mut warnings: Vec<String> = Vec::new();
        let mut all_pages: Vec<Vec<PdfPlaced>> = Vec::new();
        let mut all_bgs: Vec<(u8, u8, u8)> = Vec::new();
        // Text margins per page, parallel to `all_pages`: split slides lay
        // text out in a narrowed half-column, and the renderers position
        // text with these so titles can't drift under the images.
        let mut all_margins: Vec<[f32; 4]> = Vec::new();
        let layouts = self.present_layouts_cached();
        for (i, slide) in slides.iter().enumerate() {
            let layout = layouts.get(i).copied().unwrap_or(SlideLayout::Stacked);
            let scheme = self.slide_scheme(i);
            let bg = scheme.bg.unwrap_or(self.theme.bg_app());
            let bg_rgb = (bg.r(), bg.g(), bg.b());
            let bright = (scheme.bright.r(), scheme.bright.g(), scheme.bright.b());
            let main = (scheme.main.r(), scheme.main.g(), scheme.main.b());
            let dim = (scheme.dim.r(), scheme.dim.g(), scheme.dim.b());
            let mut items: Vec<PdfBlock> = Vec::new();
            // Resolved slide images (silent first-4 in present exports).
            let mut slide_imgs: Vec<PdfImage> = Vec::new();
            let mut img_count = 0usize;
            // Untitled slides render no title block: the on-screen
            // "(untitled)" marker is a console placeholder, not slide
            // content, so the PDF leaves it out entirely.
            if !slide.title.is_empty() {
                items.push(PdfBlock::Text((
                    slide.title.clone(),
                    30.0,
                    true,
                    Some(bright),
                    ExportAlign::Center,
                    1.25,
                    12.0,
                    header_family.clone(),
                    header_pdf,
                    0.0,
                    0.0,
                    0.0,
                    false,
                    false,
                )));
            }
            for block in &slide.visual {
                match block {
                    Block::Heading(level, text) => {
                        let size = match level {
                            3 => 20.0,
                            4 => 18.0,
                            _ => 22.0,
                        };
                        items.push(PdfBlock::Text((
                            Self::heading_plain_text(text),
                            size,
                            true,
                            Some(bright),
                            ExportAlign::Left,
                            1.25,
                            6.0,
                            header_family.clone(),
                            header_pdf,
                            0.0,
                            0.0,
                            0.0,
                            false,
                            false,
                        )));
                    }
                    Block::Bullet(text) => items.push(PdfBlock::Text((
                        format!("\u{2022}  {}", Self::heading_plain_text(text)),
                        17.0,
                        false,
                        Some(main),
                        ExportAlign::Left,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Numbered(n, text) => items.push(PdfBlock::Text((
                        format!("{n}.  {}", Self::heading_plain_text(text)),
                        17.0,
                        false,
                        Some(main),
                        ExportAlign::Left,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Task(done, text) => items.push(PdfBlock::Text((
                        format!(
                            "{}  {}",
                            if *done { "[x]" } else { "[ ]" },
                            Self::heading_plain_text(text)
                        ),
                        17.0,
                        false,
                        Some(main),
                        ExportAlign::Left,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Quote(text) => items.push(PdfBlock::Text((
                        Self::heading_plain_text(text),
                        16.0,
                        false,
                        Some(dim),
                        ExportAlign::Left,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Code(code) => {
                        for line in code.lines() {
                            items.push(PdfBlock::Text((
                                line.to_string(),
                                11.5,
                                false,
                                Some(main),
                                ExportAlign::Left,
                                1.2,
                                2.0,
                                None,
                                PdfFamily::Mono,
                                0.0,
                                0.0,
                                0.0,
                                false,
                                false,
                            )));
                        }
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        for line in Self::table_text_rows(headers, rows, aligns) {
                            items.push(PdfBlock::Text((
                                line,
                                12.0,
                                false,
                                Some(main),
                                ExportAlign::Left,
                                1.2,
                                2.0,
                                None,
                                PdfFamily::Mono,
                                0.0,
                                0.0,
                                0.0,
                                false,
                                false,
                            )));
                        }
                    }
                    Block::Math { text, .. } => items.push(PdfBlock::Text((
                        text.clone(),
                        17.0,
                        false,
                        Some(main),
                        ExportAlign::Center,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Hr => items.push(PdfBlock::Text((
                        "---".to_string(),
                        17.0,
                        false,
                        Some(dim),
                        ExportAlign::Center,
                        1.3,
                        6.0,
                        body_family.clone(),
                        body_pdf,
                        0.0,
                        0.0,
                        0.0,
                        false,
                        false,
                    ))),
                    Block::Image { alt, src } => match self.resolve_image_bytes(src) {
                        Some((bytes, kind)) => {
                            let kind: &'static str = match kind.as_str() {
                                "png" => "png",
                                "jpg" => "jpg",
                                _ => "gif",
                            };
                            match self.image_dimensions_cached(src, &bytes) {
                                Some((w, h)) if w > 0 && h > 0 => {
                                    if img_count < 4 {
                                        slide_imgs.push(PdfImage {
                                            alt: alt.clone(),
                                            bytes,
                                            kind,
                                            w_px: w,
                                            h_px: h,
                                        });
                                    }
                                    img_count += 1;
                                }
                                _ => items.push(PdfBlock::Text((
                                    format!("[image: {}]", Self::image_label(alt)),
                                    12.0,
                                    false,
                                    Some(dim),
                                    ExportAlign::Left,
                                    1.3,
                                    6.0,
                                    body_family.clone(),
                                    body_pdf,
                                    0.0,
                                    0.0,
                                    0.0,
                                    false,
                                    false,
                                ))),
                            }
                        }
                        None => {
                            if Self::image_needs_warning(src) {
                                warnings.push(format!("Image not found: {src}"));
                            }
                            items.push(PdfBlock::Text((
                                format!("[image: {}]", Self::image_label(alt)),
                                12.0,
                                false,
                                Some(dim),
                                ExportAlign::Left,
                                1.3,
                                6.0,
                                body_family.clone(),
                                body_pdf,
                                0.0,
                                0.0,
                                0.0,
                                false,
                                false,
                            )));
                        }
                    },
                    Block::Para(_) => {}
                }
            }
            // One slide per page, mirroring the audience window layouts:
            // a lone image covers the slide, text-free multi-image slides
            // grid the whole slide, text+images split side-by-side, and
            // text-only slides stack. Speaker notes never render here.
            let (page_w, page_h) = dims;
            let [mt, mr, mb, ml] = MARGINS;
            let gap = 12.0;
            // Grid cells within a box, mirroring `render_image_grid`: 1
            // fills, 2 split along the shorter side, 3 use two on top plus
            // one full-width below, 4+ form a 2x2. Each cell is (x, top, w, h).
            let grid_cells = |bx: f32, btop: f32, bw: f32, bh: f32, n: usize| {
                let mut cells = Vec::new();
                match n.min(4) {
                    0 => {}
                    1 => cells.push((bx, btop, bw, bh)),
                    2 => {
                        // Two images share one edge-to-edge butt joint (no
                        // gutter): a background strip down the middle reads
                        // as a mistake rather than a grid.
                        if bw >= bh {
                            let cw = bw / 2.0;
                            cells.push((bx, btop, cw, bh));
                            cells.push((bx + cw, btop, cw, bh));
                        } else {
                            let ch = bh / 2.0;
                            cells.push((bx, btop, bw, ch));
                            cells.push((bx, btop - ch, bw, ch));
                        }
                    }
                    3 => {
                        let cw = ((bw - gap) / 2.0).max(10.0);
                        let ch = ((bh - gap) / 2.0).max(20.0);
                        cells.push((bx, btop, cw, ch));
                        cells.push((bx + cw + gap, btop, cw, ch));
                        cells.push((bx, btop - ch - gap, bw, ch));
                    }
                    _ => {
                        let cw = ((bw - gap) / 2.0).max(10.0);
                        let ch = ((bh - gap) / 2.0).max(20.0);
                        cells.push((bx, btop, cw, ch));
                        cells.push((bx + cw + gap, btop, cw, ch));
                        cells.push((bx, btop - ch - gap, cw, ch));
                        cells.push((bx + cw + gap, btop - ch - gap, cw, ch));
                    }
                }
                cells
            };
            match layout {
                SlideLayout::FullBleed if !slide_imgs.is_empty() => {
                    // Lone image: cover the whole slide edge-to-edge like
                    // the PPTX export and the audience window.
                    let img = &slide_imgs[0];
                    all_bgs.push(bg_rgb);
                    all_margins.push(MARGINS);
                    all_pages.push(vec![PdfPlaced::Image(Self::present_pdf_cover_placed(
                        img, 0.0, page_h, page_w, page_h,
                    ))]);
                }
                SlideLayout::Grid if !slide_imgs.is_empty() => {
                    // Text-free multi-image: grid the whole slide
                    // edge-to-edge, matching the PPTX export.
                    let k = slide_imgs.len().min(4);
                    let cells = grid_cells(0.0, page_h, page_w, page_h, k);
                    let mut page = Vec::new();
                    for (img, (bx, btop, bw, bh)) in
                        slide_imgs.into_iter().take(k).zip(cells.iter())
                    {
                        page.push(PdfPlaced::Image(Self::present_pdf_cover_placed(
                            &img, *bx, *btop, *bw, *bh,
                        )));
                    }
                    all_bgs.push(bg_rgb);
                    all_margins.push(MARGINS);
                    all_pages.push(page);
                }
                SlideLayout::Split { image_left } if !slide_imgs.is_empty() => {
                    // Text in one half, images covering the other half
                    // edge-to-edge like the PPTX export: laying text out
                    // full-width and stacking the image below overflows the
                    // short slide and paginates into a second slide.
                    let half = page_w / 2.0;
                    // Text keeps the outer page margin plus a pad against
                    // the image half.
                    let pad = 32.0;
                    let img_x = if image_left { 0.0 } else { half };
                    let text_margins = if image_left {
                        [mt, mr, mb, half + pad]
                    } else {
                        [mt, half + pad, mb, ml]
                    };
                    let text_pages = Self::layout_pdf_pages(
                        items,
                        dims,
                        text_margins,
                        None,
                        craft_text::hyphen::Lang::English,
                    );
                    if text_pages.len() != 1 {
                        // Text alone overflows the column: fall back to
                        // sequential pages rather than hiding content.
                        for _ in &text_pages {
                            all_bgs.push(bg_rgb);
                            all_margins.push(text_margins);
                        }
                        all_pages.extend(text_pages);
                        let img_blocks: Vec<PdfBlock> =
                            slide_imgs.into_iter().map(PdfBlock::Image).collect();
                        let img_pages = Self::layout_pdf_pages(
                            img_blocks,
                            dims,
                            MARGINS,
                            None,
                            craft_text::hyphen::Lang::English,
                        );
                        for _ in &img_pages {
                            all_bgs.push(bg_rgb);
                            all_margins.push(MARGINS);
                        }
                        all_pages.extend(img_pages);
                    } else {
                        let mut page = text_pages.into_iter().next().unwrap();
                        // Vertically center short text like the audience
                        // window does; top-aligned text hugged the top.
                        let min_y = page
                            .iter()
                            .filter_map(|p| match p {
                                PdfPlaced::Text((_, _, _, _, _, _, y, _, _, _, _, _)) => Some(*y),
                                PdfPlaced::Image(_) => None,
                            })
                            .fold(f32::INFINITY, f32::min);
                        if min_y.is_finite() {
                            let shift = ((min_y - mb) / 2.0).max(0.0);
                            if shift > 0.0 {
                                for p in page.iter_mut() {
                                    if let PdfPlaced::Text((_, _, _, _, _, _, y, _, _, _, _, _)) = p
                                    {
                                        *y -= shift;
                                    }
                                }
                            }
                        }
                        let k = slide_imgs.len().min(4);
                        let cells = grid_cells(img_x, page_h, half, page_h, k);
                        for (img, (bx, btop, bw, bh)) in
                            slide_imgs.into_iter().take(k).zip(cells.iter())
                        {
                            page.push(PdfPlaced::Image(Self::present_pdf_cover_placed(
                                &img, *bx, *btop, *bw, *bh,
                            )));
                        }
                        all_bgs.push(bg_rgb);
                        all_margins.push(text_margins);
                        all_pages.push(page);
                    }
                }
                _ => {
                    for img in slide_imgs {
                        items.push(PdfBlock::Image(img));
                    }
                    let pages = Self::layout_pdf_pages(
                        items,
                        dims,
                        MARGINS,
                        None,
                        craft_text::hyphen::Lang::English,
                    );
                    for _ in &pages {
                        all_bgs.push(bg_rgb);
                        all_margins.push(MARGINS);
                    }
                    all_pages.extend(pages);
                }
            }
        }
        let (plan, mut plan_warnings) = self.plan_pdf_fonts(&all_pages);
        warnings.append(&mut plan_warnings);
        let bytes = match plan {
            Some(plan) => Self::render_pdf_krilla_with_bg(
                &all_pages,
                &plan,
                dims,
                &all_margins,
                Some(&all_bgs),
                None,
            )
            .unwrap_or_else(|| {
                Self::render_pdf_legacy_with_bg(&all_pages, dims, &all_margins, Some(&all_bgs))
            }),
            None => Self::render_pdf_legacy_with_bg(&all_pages, dims, &all_margins, Some(&all_bgs)),
        };
        (bytes, warnings)
    }
}
