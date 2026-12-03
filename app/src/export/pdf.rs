//! PDF export: page layout on measured font advances, font planning and
//! subsetting, and the krilla renderer (with the legacy one as a fallback).

use crate::{
    Block, ElStyle, EmbeddedFont, ExportAlign, ExportFormat, ExportTheme, ImageStore, PdfBlock,
    PdfFamily, PdfFontPlan, PdfFontWidths, PdfImage, PdfItem, PdfLine, PdfMetrics, PdfPlaced,
    PdfPlacedImage, Sheet, WritingApp,
};

impl WritingApp {
    /// Wrap + paginate items. Shared by both PDF backends so that switching
    /// fonts never reflows the document.
    pub(crate) fn layout_pdf_pages(
        items: Vec<PdfBlock>,
        dims: (f32, f32),
        margins: [f32; 4],
        metrics: Option<&PdfMetrics>,
        hyphen_lang: craft_text::hyphen::Lang,
    ) -> Vec<Vec<PdfPlaced>> {
        let (page_w, page_h) = dims;
        let [mt, mr, mb, ml] = margins;
        let mut pages: Vec<Vec<PdfPlaced>> = vec![Vec::new()];
        let mut used = 0.0;
        let mut y = page_h - mt;
        let mut pending_break = false;
        for item in items {
            match item {
                PdfBlock::Text((
                    text,
                    size,
                    bold,
                    color,
                    align,
                    leading_mult,
                    gap,
                    family,
                    pdf_family,
                    ind_l,
                    ind_f,
                    ind_r,
                    brk_before,
                    brk_after,
                )) => {
                    if (brk_before || pending_break) && !pages.last().unwrap().is_empty() {
                        pages.push(Vec::new());
                        used = 0.0;
                        y = page_h - mt;
                    }
                    pending_break = brk_after;
                    let usable = (page_w - ml - mr - ind_l - ind_r).max(10.0);
                    // The first line is narrower when it carries a first-line indent.
                    let first_width = (usable - ind_f).max(10.0);
                    let mono = pdf_family == PdfFamily::Mono;
                    // Real glyph advances when the face resolved; the old
                    // half-em-per-character guess otherwise.
                    let measure = |line: &str, first: bool| -> f32 {
                        if let Some(w) =
                            metrics.and_then(|m| m.width(line, size, family.as_deref(), bold, mono))
                        {
                            return w;
                        }
                        line.chars().count() as f32 * size * 0.5
                    };
                    let words: Vec<&str> = text.split_whitespace().collect();
                    let mut lines: Vec<(String, bool)> = Vec::new();
                    if words.is_empty() {
                        lines.push((String::new(), true));
                    } else {
                        let hyphens = craft_text::hyphen::Limits::default();
                        let mut cur = String::new();
                        let mut first = true;
                        for w in words {
                            let width = if first { first_width } else { usable };
                            if cur.is_empty() {
                                cur = w.to_string();
                                continue;
                            }
                            let mut candidate = String::with_capacity(cur.len() + 1 + w.len());
                            candidate.push_str(&cur);
                            candidate.push(' ');
                            candidate.push_str(w);
                            if measure(&candidate, first) <= width {
                                cur = candidate;
                                continue;
                            }
                            // The word does not fit whole: break it at a
                            // hyphenation point when that keeps more of the
                            // line, so justified text keeps even spacing.
                            let mut placed = false;
                            for bp in craft_text::hyphen::hyphen_points_in(w, &hyphens, hyphen_lang)
                                .iter()
                                .rev()
                                .copied()
                            {
                                let (head, tail) = w.split_at(bp);
                                if head.is_empty() || tail.is_empty() {
                                    continue;
                                }
                                let mut broken = cur.clone();
                                broken.push(' ');
                                broken.push_str(head);
                                broken.push('-');
                                if measure(&broken, first) <= width {
                                    lines.push((broken, first));
                                    first = false;
                                    cur = tail.to_string();
                                    placed = true;
                                    break;
                                }
                            }
                            if placed {
                                continue;
                            }
                            lines.push((std::mem::take(&mut cur), first));
                            first = false;
                            cur = w.to_string();
                        }
                        if !cur.is_empty() {
                            lines.push((cur, first));
                        }
                    }
                    let line_count = lines.len();
                    for (i, (line, is_first)) in lines.into_iter().enumerate() {
                        let leading = size * leading_mult;
                        if used + leading > page_h - mt - mb && !pages.last().unwrap().is_empty() {
                            pages.push(Vec::new());
                            used = 0.0;
                            y = page_h - mt;
                        }
                        y -= leading;
                        // A justified paragraph's last line is flush left;
                        // the renderer stretches only the lines still marked
                        // justify, so this is how it knows.
                        let align = if align == ExportAlign::Justify && i + 1 == line_count {
                            ExportAlign::Left
                        } else {
                            align
                        };
                        pages.last_mut().unwrap().push(PdfPlaced::Text((
                            line,
                            size,
                            bold,
                            color,
                            align,
                            leading,
                            y,
                            family.clone(),
                            pdf_family,
                            ind_l,
                            if is_first { ind_f } else { 0.0 },
                            ind_r,
                        )));
                        used += leading;
                    }
                    // Paragraph gap.
                    used += gap;
                }
                PdfBlock::Image(img) => {
                    if pending_break && !pages.last().unwrap().is_empty() {
                        pages.push(Vec::new());
                        used = 0.0;
                        y = page_h - mt;
                    }
                    pending_break = false;
                    // Scale down to fit the content box (never up).
                    let max_w = (page_w - ml - mr).max(10.0);
                    let max_h = (page_h - mt - mb).max(10.0);
                    let w_pt = img.w_px as f32 * 0.75;
                    let h_pt = img.h_px as f32 * 0.75;
                    let scale = (1.0f32)
                        .min(max_w / w_pt.max(1.0))
                        .min(max_h / h_pt.max(1.0));
                    let w = (w_pt * scale).max(1.0);
                    let h = (h_pt * scale).max(1.0);
                    if used + h > page_h - mt - mb && !pages.last().unwrap().is_empty() {
                        pages.push(Vec::new());
                        used = 0.0;
                        y = page_h - mt;
                    }
                    // A small pad separates the image from the line above.
                    y -= 6.0;
                    let top = y;
                    y -= h;
                    pages
                        .last_mut()
                        .unwrap()
                        .push(PdfPlaced::Image(PdfPlacedImage {
                            alt: img.alt,
                            bytes: img.bytes,
                            kind: img.kind,
                            x: ml,
                            top,
                            w,
                            h,
                        }));
                    used += 6.0 + h;
                }
            }
        }
        pages
    }

    /// Measure the fonts this export will use, so layout can break lines on
    /// real advances. Families that do not resolve are left out and the
    /// layout keeps its character estimate for those lines.
    pub(crate) fn pdf_metrics_for_blocks(&mut self, items: &[PdfBlock]) -> PdfMetrics {
        use std::collections::{BTreeSet, HashMap};
        let mut wanted: HashMap<(String, bool, bool), (String, BTreeSet<char>)> = HashMap::new();
        for block in items {
            let PdfBlock::Text(t) = block else { continue };
            let authored = t.7.clone().unwrap_or_default();
            let key = PdfMetrics::key(t.7.as_deref(), t.2, t.8 == PdfFamily::Mono);
            wanted
                .entry(key)
                .or_insert_with(|| (authored, BTreeSet::new()))
                .1
                .extend(t.0.chars());
        }
        let (user_map, _) = self.attached_font_map();
        let mut fonts: HashMap<(String, bool, bool), PdfFontWidths> = HashMap::new();
        for ((key, bold, mono), (authored, chars)) in wanted {
            let font = if let Some(faces) = user_map.get(&key) {
                Self::pick_attached(faces, bold).cloned()
            } else if !authored.trim().is_empty() {
                self.query_system_font(&authored, bold)
                    .or_else(|| self.query_generic_font(mono, bold))
            } else {
                self.query_generic_font(mono, bold)
            };
            let Some(font) = font else { continue };
            use skrifa::instance::{LocationRef, Size};
            use skrifa::MetadataProvider;
            let Ok(face) = skrifa::FontRef::from_index(&font.bytes, font.index) else {
                continue;
            };
            let upem = face
                .metrics(Size::unscaled(), LocationRef::default())
                .units_per_em
                .max(1) as f32;
            let glyphs = face.glyph_metrics(Size::unscaled(), LocationRef::default());
            let charmap = face.charmap();
            let mut widths: HashMap<char, f32> = HashMap::new();
            for c in chars {
                if let Some(glyph) = charmap.map(c) {
                    if let Some(advance) = glyphs.advance_width(glyph) {
                        widths.insert(c, advance / upem);
                    }
                }
            }
            let missing = widths.get(&' ').copied().unwrap_or(0.5).max(0.2);
            fonts.insert((key, bold, mono), PdfFontWidths { widths, missing });
        }
        PdfMetrics { fonts }
    }

    /// Decide per-line fonts. Returns None (keep the legacy writer) when no
    /// line resolves to an embeddable font and there are no images, or when
    /// the system has no fonts at all for the generic fallback.
    pub(crate) fn plan_pdf_fonts(
        &mut self,
        pages: &[Vec<PdfPlaced>],
    ) -> (Option<PdfFontPlan>, Vec<String>) {
        let (user_map, warnings) = self.attached_font_map();
        // Distinct (family, bold) needs, plus whether the fallback is mono.
        let mut keys: Vec<(String, bool, bool)> = Vec::new();
        let mut any_image = false;
        for page in pages {
            for line in page {
                match line {
                    PdfPlaced::Text(t) => {
                        let key = (t.7.clone().unwrap_or_default(), t.2, t.8 == PdfFamily::Mono);
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                    PdfPlaced::Image(_) => {
                        any_image = true;
                    }
                }
            }
        }
        let mut resolved: std::collections::HashMap<(String, bool), EmbeddedFont> =
            std::collections::HashMap::new();
        for (fam, bold, _) in &keys {
            // User fonts are keyed case-insensitively; the system query
            // keeps the authored spelling.
            let key = Self::font_key(fam);
            let found = if key.is_empty() {
                None
            } else if let Some(faces) = user_map.get(&key) {
                Self::pick_attached(faces, *bold).cloned()
            } else {
                self.query_system_font(fam, *bold)
            };
            if let Some(font) = found {
                resolved.insert((key, *bold), font);
            }
        }
        // Runs without a resolvable family fall back to generic system fonts
        // so the whole document uses one writer. This also covers a theme
        // whose families are not installed here (Georgia on Linux): a
        // substitute font keeps the Unicode the base-14 fonts lack. If the
        // system has no fonts at all, keep the legacy writer instead.
        for (fam, bold, mono) in &keys {
            if resolved.contains_key(&(Self::font_key(fam), *bold)) {
                continue;
            }
            match self.query_generic_font(*mono, *bold) {
                Some(font) => {
                    resolved.insert((Self::font_key(fam), *bold), font);
                }
                None => return (None, warnings),
            }
        }
        if resolved.is_empty() && !any_image {
            return (None, warnings);
        }
        let mut fonts: Vec<EmbeddedFont> = Vec::new();
        let mut slots: Vec<Vec<usize>> = Vec::new();
        let mut images: Vec<(Vec<u8>, &'static str)> = Vec::new();
        let mut img_slots: Vec<Vec<usize>> = Vec::new();
        for page in pages {
            let mut row = Vec::new();
            let mut irow = Vec::new();
            for line in page {
                match line {
                    PdfPlaced::Text(t) => {
                        let key = (Self::font_key(&t.7.clone().unwrap_or_default()), t.2);
                        let font = resolved.get(&key).expect("planned above");
                        let slot = fonts
                            .iter()
                            .position(|f: &EmbeddedFont| {
                                f.bytes == font.bytes && f.index == font.index
                            })
                            .unwrap_or_else(|| {
                                fonts.push(font.clone());
                                fonts.len() - 1
                            });
                        row.push(slot);
                        irow.push(0);
                    }
                    PdfPlaced::Image(img) => {
                        row.push(0);
                        let slot = images
                            .iter()
                            .position(|(b, _)| *b == img.bytes)
                            .unwrap_or_else(|| {
                                images.push((img.bytes.clone(), img.kind));
                                images.len() - 1
                            });
                        irow.push(slot);
                    }
                }
            }
            slots.push(row);
            img_slots.push(irow);
        }
        (
            Some(PdfFontPlan {
                slots,
                fonts,
                img_slots,
                images,
            }),
            warnings,
        )
    }

    /// Render laid-out pages with embedded subset fonts. Returns None if any
    /// font or image fails to load, in which case the caller keeps the legacy
    /// writer.
    pub(crate) fn render_pdf_krilla(
        pages: &[Vec<PdfPlaced>],
        plan: &PdfFontPlan,
        dims: (f32, f32),
        margins: [f32; 4],
        metrics: Option<&PdfMetrics>,
    ) -> Option<Vec<u8>> {
        Self::render_pdf_krilla_with_bg(pages, plan, dims, &[margins], None, metrics)
    }

    /// Krilla writer with optional per-page solid backgrounds (presenter
    /// export). `None` keeps the document look byte-identical. Text x
    /// positions use per-page margins so split slides (narrow text column
    /// beside images) render where they were laid out.
    pub(crate) fn render_pdf_krilla_with_bg(
        pages: &[Vec<PdfPlaced>],
        plan: &PdfFontPlan,
        dims: (f32, f32),
        page_margins: &[[f32; 4]],
        bgs: Option<&[(u8, u8, u8)]>,
        metrics: Option<&PdfMetrics>,
    ) -> Option<Vec<u8>> {
        let (page_w, page_h) = dims;
        let fallback = page_margins.first().copied().unwrap_or([48.0; 4]);
        let mut kfonts: Vec<krilla::text::Font> = Vec::new();
        for font in &plan.fonts {
            kfonts.push(krilla::text::Font::new(
                font.bytes.clone().into(),
                font.index,
            )?);
        }
        let mut kimages: Vec<krilla::image::Image> = Vec::new();
        for (bytes, kind) in &plan.images {
            let data: krilla::Data = bytes.clone().into();
            let img = match *kind {
                "png" => krilla::image::Image::from_png(data, true),
                "jpg" => krilla::image::Image::from_jpeg(data, true),
                "gif" => krilla::image::Image::from_gif(data, true),
                _ => return None,
            }
            .ok()?;
            kimages.push(img);
        }
        let mut doc = krilla::Document::new();
        for (pi, page) in pages.iter().enumerate() {
            let slots = &plan.slots[pi];
            let img_slots = &plan.img_slots[pi];
            let [_, mr, _, ml] = page_margins.get(pi).copied().unwrap_or(fallback);
            let mut pg = doc.start_page_with(krilla::page::PageSettings::new(
                krilla::geom::Size::from_wh(page_w, page_h)?,
            ));
            let mut surface = pg.surface();
            if let Some(bgs) = bgs {
                if let Some(&(r, g, b)) = bgs.get(pi) {
                    surface.set_fill(Some(krilla::paint::Fill {
                        paint: krilla::color::rgb::Color::new(r, g, b).into(),
                        opacity: krilla::num::NormalizedF32::ONE,
                        rule: Default::default(),
                    }));
                    if let Some(rect) = krilla::geom::Rect::from_xywh(0.0, 0.0, page_w, page_h) {
                        let mut pb = krilla::geom::PathBuilder::new();
                        pb.push_rect(rect);
                        if let Some(path) = pb.finish() {
                            surface.draw_path(&path);
                        }
                    }
                }
            }
            for ((line, slot), islot) in page.iter().zip(slots.iter()).zip(img_slots.iter()) {
                match line {
                    PdfPlaced::Text(t) => {
                        if t.0.is_empty() {
                            continue;
                        }
                        let font = kfonts.get(*slot)?;
                        let (r, g, b) = t.3.unwrap_or((0, 0, 0));
                        surface.set_fill(Some(krilla::paint::Fill {
                            paint: krilla::color::rgb::Color::new(r, g, b).into(),
                            opacity: krilla::num::NormalizedF32::ONE,
                            rule: Default::default(),
                        }));
                        let max_w = page_w - ml - mr;
                        let avail = max_w - t.9 - t.11 - t.10;
                        let measure = |s: &str| -> f32 {
                            metrics
                                .and_then(|m| {
                                    m.width(s, t.1, t.7.as_deref(), t.2, t.8 == PdfFamily::Mono)
                                })
                                .unwrap_or_else(|| s.chars().count() as f32 * t.1 * 0.5)
                        };
                        let mut x = ml + t.9 + t.10;
                        if t.4 == ExportAlign::Justify {
                            // Stretch the spaces so the line fills the measure.
                            // The layout marks a justified paragraph's last
                            // line as Left, so only the others arrive here.
                            let words: Vec<&str> =
                                t.0.split(' ').filter(|w| !w.is_empty()).collect();
                            if words.len() > 1 {
                                let words_w: f32 = words.iter().map(|w| measure(w)).sum();
                                let extra = ((avail - words_w) / (words.len() - 1) as f32).max(0.0);
                                for word in &words {
                                    surface.draw_text(
                                        krilla::geom::Point::from_xy(x, page_h - t.6),
                                        font.clone(),
                                        t.1,
                                        word,
                                        false,
                                        krilla::text::TextDirection::Auto,
                                    );
                                    x += measure(word) + extra;
                                }
                            } else {
                                surface.draw_text(
                                    krilla::geom::Point::from_xy(x, page_h - t.6),
                                    font.clone(),
                                    t.1,
                                    &t.0,
                                    false,
                                    krilla::text::TextDirection::Auto,
                                );
                            }
                        } else {
                            let w_est = measure(&t.0);
                            x += match t.4 {
                                ExportAlign::Left => 0.0,
                                ExportAlign::Center => ((avail - w_est) / 2.0).max(0.0),
                                ExportAlign::Right => (avail - w_est).max(0.0),
                                ExportAlign::Justify => 0.0,
                            };
                            surface.draw_text(
                                krilla::geom::Point::from_xy(x, page_h - t.6),
                                font.clone(),
                                t.1,
                                &t.0,
                                false,
                                krilla::text::TextDirection::Auto,
                            );
                        }
                    }
                    PdfPlaced::Image(img) => {
                        let krilla_img = kimages.get(*islot)?.clone();
                        surface.push_transform(&krilla::geom::Transform::from_translate(
                            img.x,
                            page_h - img.top,
                        ));
                        surface.draw_image(krilla_img, krilla::geom::Size::from_wh(img.w, img.h)?);
                        surface.pop();
                    }
                }
            }
            surface.finish();
            pg.finish();
        }
        doc.finish().ok()
    }

    /// Minimal single-column PDF (Helvetica / Helvetica-Bold, A4). Colors,
    /// sizes, alignment, line height and paragraph gaps follow the export
    /// stylesheet when it sets them; otherwise the built-in look is kept.
    /// When a styled family resolves to a real font file, the document is
    /// rendered with embedded subsets instead; the returned warnings (e.g.
    /// unreadable attached files) are reported in the status bar.
    pub(crate) fn export_pdf_bytes(&mut self, idxs: &[usize]) -> (Vec<u8>, Vec<String>) {
        let theme = ExportTheme::from_css(&self.export_css);
        let mut warnings: Vec<String> = Vec::new();
        let mut items: Vec<PdfBlock> = Vec::new();
        let push = |items: &mut Vec<PdfBlock>, text: String, style: &ElStyle, bold: bool| {
            items.push(PdfBlock::Text((
                text,
                style.size_pt,
                bold,
                style.color,
                style.align,
                style.line_height.unwrap_or(1.35),
                style.space_after_pt.unwrap_or(style.size_pt * 0.45),
                style.family.clone(),
                style.pdf_family(),
                style.margin_left.unwrap_or(0.0),
                style.text_indent.unwrap_or(0.0),
                style.margin_right.unwrap_or(0.0),
                style.break_before,
                style.break_after,
            )));
        };
        for (k, idx) in idxs.iter().enumerate() {
            let Some(sheet) = self.sheets.get(*idx) else {
                continue;
            };
            if k > 0 {
                push(&mut items, String::new(), &theme.body, false);
                push(&mut items, "---".to_string(), &theme.body, false);
                push(&mut items, String::new(), &theme.body, false);
            }
            push(
                &mut items,
                Self::inferred_title(&sheet.content),
                &theme.title,
                true,
            );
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
                        push(
                            &mut items,
                            Self::spans_plain(&Self::parse_spans(&t)),
                            style,
                            true,
                        );
                    }
                    Block::Bullet(t) => push(
                        &mut items,
                        format!("\u{2022}  {}", Self::spans_plain(&Self::parse_spans(&t))),
                        &theme.body,
                        false,
                    ),
                    Block::Numbered(n, t) => push(
                        &mut items,
                        format!("{n}.  {}", Self::spans_plain(&Self::parse_spans(&t))),
                        &theme.body,
                        false,
                    ),
                    Block::Task(done, t) => push(
                        &mut items,
                        format!(
                            "{}  {}",
                            if done { "\u{2611}" } else { "\u{2610}" },
                            Self::spans_plain(&Self::parse_spans(&t))
                        ),
                        &theme.body,
                        false,
                    ),
                    Block::Quote(t) => push(
                        &mut items,
                        Self::spans_plain(&Self::parse_spans(&t)),
                        &theme.quote,
                        false,
                    ),
                    Block::Code(c) => {
                        for line in c.lines() {
                            push(&mut items, line.to_string(), &theme.code, false);
                        }
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        for line in Self::table_text_rows(&headers, &rows, &aligns) {
                            push(&mut items, line, &theme.code, false);
                        }
                    }
                    Block::Math { text, .. } => push(&mut items, text.clone(), &theme.body, false),
                    Block::Hr => push(&mut items, "---".to_string(), &theme.body, false),
                    Block::Para(t) => push(
                        &mut items,
                        Self::spans_plain(&Self::parse_spans(&t)),
                        &theme.body,
                        false,
                    ),
                    Block::Image { alt, src } => match self.resolve_image_bytes(&src) {
                        Some((bytes, kind)) => {
                            let kind: &'static str = match kind.as_str() {
                                "png" => "png",
                                "jpg" => "jpg",
                                _ => "gif",
                            };
                            match Self::image_dimensions(&bytes) {
                                Some((w, h)) if w > 0 && h > 0 => {
                                    items.push(PdfBlock::Image(PdfImage {
                                        alt,
                                        bytes,
                                        kind,
                                        w_px: w,
                                        h_px: h,
                                    }));
                                }
                                _ => push(
                                    &mut items,
                                    format!("[image: {}]", Self::image_label(&alt)),
                                    &theme.body,
                                    false,
                                ),
                            }
                        }
                        None => {
                            if Self::image_needs_warning(&src) {
                                warnings.push(format!("Image not found: {src}"));
                            }
                            push(
                                &mut items,
                                format!("[image: {}]", Self::image_label(&alt)),
                                &theme.body,
                                false,
                            );
                        }
                    },
                }
            }
        }
        let dims = theme.page_dims();
        let margins = [
            theme.page_margin(0).unwrap_or(Self::PDF_MARGIN),
            theme.page_margin(1).unwrap_or(Self::PDF_MARGIN),
            theme.page_margin(2).unwrap_or(Self::PDF_MARGIN),
            theme.page_margin(3).unwrap_or(Self::PDF_MARGIN),
        ];
        let metrics = self.pdf_metrics_for_blocks(&items);
        // Hyphenate in the proofing language; languages with no patterns
        // fall back to English rather than not breaking words at all.
        let hyphen_lang = craft_text::hyphen::Lang::for_language(&self.grammar.language)
            .unwrap_or(craft_text::hyphen::Lang::English);
        let pages = Self::layout_pdf_pages(items, dims, margins, Some(&metrics), hyphen_lang);
        let (plan, mut plan_warnings) = self.plan_pdf_fonts(&pages);
        warnings.append(&mut plan_warnings);
        let bytes = match plan {
            Some(plan) => Self::render_pdf_krilla(&pages, &plan, dims, margins, Some(&metrics))
                .unwrap_or_else(|| Self::render_pdf_legacy(&pages, dims, margins)),
            None => Self::render_pdf_legacy(&pages, dims, margins),
        };
        (bytes, warnings)
    }

    /// The original hand-rolled writer: base-14 fonts, byte-identical output
    /// for exports without embeddable fonts.
    pub(crate) fn render_pdf_legacy(
        pages: &[Vec<PdfPlaced>],
        dims: (f32, f32),
        margins: [f32; 4],
    ) -> Vec<u8> {
        Self::render_pdf_legacy_with_bg(pages, dims, &[margins], None)
    }

    /// Legacy writer with optional per-page solid backgrounds (presenter
    /// export). `None` keeps the document look byte-identical. Text x
    /// positions use per-page margins so split slides (narrow text column
    /// beside images) render where they were laid out.
    pub(crate) fn render_pdf_legacy_with_bg(
        pages: &[Vec<PdfPlaced>],
        dims: (f32, f32),
        page_margins: &[[f32; 4]],
        bgs: Option<&[(u8, u8, u8)]>,
    ) -> Vec<u8> {
        let (page_w, page_h) = dims;
        let fallback = page_margins.first().copied().unwrap_or([48.0; 4]);
        let use_color = pages.iter().flat_map(|p| p.iter()).any(|l| match l {
            PdfPlaced::Text(t) => t.3.is_some(),
            PdfPlaced::Image(_) => false,
        });
        // Emit PDF.
        fn pdf_escape(s: &str) -> String {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                match c {
                    '(' => out.push_str("\\("),
                    ')' => out.push_str("\\)"),
                    '\\' => out.push_str("\\\\"),
                    c if (c as u32) > 255 => out.push('?'),
                    c => out.push(c),
                }
            }
            out
        }
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
        let mut offsets: Vec<usize> = Vec::new();
        let obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, n: usize, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        let n_pages = pages.len();
        // 1: catalog, 2: page tree, 3-8: Helvetica, Helvetica-Bold,
        // Times-Roman, Times-Bold, Courier, Courier-Bold.
        let kids: String = (0..n_pages)
            .map(|i| format!("{} 0 R ", 9 + 2 * i))
            .collect();
        obj(
            &mut out,
            &mut offsets,
            1,
            format!("<< /Type /Catalog /Pages 2 0 R >>").as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            2,
            format!("<< /Type /Pages /Kids [{kids}] /Count {n_pages} >>").as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            3,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            4,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            5,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            6,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>".as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            7,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".as_bytes(),
        );
        obj(
            &mut out,
            &mut offsets,
            8,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold >>".as_bytes(),
        );
        for (i, page) in pages.iter().enumerate() {
            let page_id = 9 + 2 * i;
            let content_id = 10 + 2 * i;
            let [_, mr, _, ml] = page_margins.get(i).copied().unwrap_or(fallback);
            let mut stream = String::new();
            if let Some(bgs) = bgs {
                if let Some(&(r, g, b)) = bgs.get(i) {
                    stream.push_str(&format!(
                        "{:.3} {:.3} {:.3} rg 0 0 {} {} re f\n",
                        r as f32 / 255.0,
                        g as f32 / 255.0,
                        b as f32 / 255.0,
                        page_w,
                        page_h,
                    ));
                }
            }
            stream.push_str("BT\n");
            let mut cur_color: Option<(u8, u8, u8)> = None;
            for placed in page {
                // Unreachable in practice: the planner picks the embedded
                // writer whenever an image is present, falling back here only
                // when no fonts exist at all. Render a caption, never panic.
                let line: PdfLine = match placed {
                    PdfPlaced::Text(t) => t.clone(),
                    PdfPlaced::Image(img) => (
                        format!("[image: {}]", img.alt),
                        11.0,
                        false,
                        None,
                        ExportAlign::Left,
                        15.0,
                        img.top - 11.0,
                        None,
                        PdfFamily::Sans,
                        0.0,
                        0.0,
                        0.0,
                    ),
                };
                let (
                    line,
                    size,
                    bold,
                    color,
                    align,
                    _leading,
                    y,
                    _family,
                    pdf_family,
                    ind_l,
                    ind_f,
                    ind_r,
                ) = line;
                if use_color && color != cur_color {
                    cur_color = color;
                    match color {
                        Some((r, g, b)) => {
                            stream.push_str(&format!(
                                "{:.3} {:.3} {:.3} rg\n",
                                r as f32 / 255.0,
                                g as f32 / 255.0,
                                b as f32 / 255.0
                            ));
                        }
                        None => stream.push_str("0 0 0 rg\n"),
                    }
                }
                let font = match (pdf_family, bold) {
                    (PdfFamily::Sans, false) => "F1",
                    (PdfFamily::Sans, true) => "F2",
                    (PdfFamily::Serif, false) => "F3",
                    (PdfFamily::Serif, true) => "F4",
                    (PdfFamily::Mono, false) => "F5",
                    (PdfFamily::Mono, true) => "F6",
                };
                let max_w = page_w - ml - mr;
                let w_est = line.chars().count() as f32 * size * 0.5;
                let avail = max_w - ind_l - ind_r - ind_f;
                let x = ml
                    + ind_l
                    + ind_f
                    + match align {
                        ExportAlign::Left | ExportAlign::Justify => 0.0,
                        ExportAlign::Center => ((avail - w_est) / 2.0).max(0.0),
                        ExportAlign::Right => (avail - w_est).max(0.0),
                    };
                stream.push_str(&format!(
                    "/{font} {size} Tf 1 0 0 1 {x:.1} {y:.1} Tm ({}) Tj\n",
                    pdf_escape(&line),
                    font = font,
                    size = size,
                    x = x,
                    y = y
                ));
            }
            stream.push_str("ET");
            obj(
            &mut out,
            &mut offsets,
            page_id,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R /F5 7 0 R /F6 8 0 R >> >> /Contents {content_id} 0 R >>",
                page_w,
                page_h,
            )
            .as_bytes(),
        );
            obj(
                &mut out,
                &mut offsets,
                content_id,
                format!(
                    "<< /Length {} >>\nstream\n{stream}\nendstream",
                    stream.len()
                )
                .as_bytes(),
            );
        }
        let total = offsets.len() + 1;
        let xref_at = out.len();
        out.extend_from_slice(format!("xref\n0 {total}\n").as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    pub(crate) fn take_page_break(style: &ElStyle, pending: &mut bool, first: &mut bool) -> bool {
        let bb = (style.break_before || *pending) && !*first;
        *first = false;
        *pending = style.break_after;
        bb
    }
}
