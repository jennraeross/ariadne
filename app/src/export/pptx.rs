//! PowerPoint export of a presentation: one slide per page, speaker notes in
//! the notes pane, with the shapes laid out by the same slide model the
//! audience view draws.

use egui::Color32;

use crate::{Block, ImageStore, PresentAspect, Slide, SlideLayout, Span, WritingApp};

impl WritingApp {
    /// Grid cells within `(ox, oy, ow, oh)` mirroring `render_image_grid`
    /// (silent first-4): 1 fills, 2 split along the shorter side (columns
    /// when wide, rows when tall), 3 use two on top plus one full-width
    /// below, 4+ form a 2x2. All in EMU.
    pub(crate) fn pptx_grid_cells(
        ox: i64,
        oy: i64,
        ow: i64,
        oh: i64,
        n: usize,
    ) -> Vec<(i64, i64, i64, i64)> {
        const GAP: i64 = 114_300;
        match n.min(4) {
            0 => Vec::new(),
            1 => vec![(ox, oy, ow, oh)],
            2 => {
                // Single divider parallel to the shorter side: wide areas
                // split into columns, tall areas into rows. Ties go columns.
                if ow >= oh {
                    let cw = ((ow - GAP) / 2).max(1);
                    vec![(ox, oy, cw, oh), (ox + cw + GAP, oy, cw, oh)]
                } else {
                    let ch = ((oh - GAP) / 2).max(1);
                    vec![(ox, oy, ow, ch), (ox, oy + ch + GAP, ow, ch)]
                }
            }
            3 => {
                let cw = ((ow - GAP) / 2).max(1);
                let ch = ((oh - GAP) / 2).max(1);
                vec![
                    (ox, oy, cw, ch),
                    (ox + cw + GAP, oy, cw, ch),
                    (ox, oy + ch + GAP, ow, ch),
                ]
            }
            _ => {
                let cw = ((ow - GAP) / 2).max(1);
                let ch = ((oh - GAP) / 2).max(1);
                vec![
                    (ox, oy, cw, ch),
                    (ox + cw + GAP, oy, cw, ch),
                    (ox, oy + ch + GAP, cw, ch),
                    (ox + cw + GAP, oy + ch + GAP, cw, ch),
                ]
            }
        }
    }

    /// Editable `.pptx` for the presenter Style tab: title/body shapes with
    /// the rotating background, header/body fonts, and contrast text, plus
    /// real notes slides from the speaker-note paragraphs.
    pub(crate) fn export_present_pptx_bytes(&self, aspect: PresentAspect) -> Vec<u8> {
        const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
        const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
        let (SLD_W, SLD_H) = aspect.pptx_size();
        fn hex(c: Color32) -> String {
            format!("{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
        }
        let slides = self.present_slides();
        let slides: Vec<Slide> = if slides.is_empty() {
            vec![Slide {
                title: "(untitled)".to_string(),
                ..Slide::default()
            }]
        } else {
            slides
        };
        let layouts = Self::slide_layouts(&slides);
        let header_face = Self::escape_xml(
            &self
                .present_header_family()
                .unwrap_or_else(|| "Calibri".to_string()),
        );
        let body_face = Self::escape_xml(
            &self
                .present_body_family()
                .unwrap_or_else(|| "Calibri".to_string()),
        );
        // One run of editable text.
        fn run(
            text: &str,
            bold: bool,
            italic: bool,
            size_hpt: u32,
            color: &str,
            face: &str,
            _ns_a: &str,
        ) -> String {
            let mut pr = format!("<a:rPr sz=\"{size_hpt}\"");
            if bold {
                pr.push_str(" b=\"1\"");
            }
            if italic {
                pr.push_str(" i=\"1\"");
            }
            pr.push_str(&format!(
                "><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill>\
             <a:latin typeface=\"{face}\"/><a:ea typeface=\"{face}\"/>\
             <a:cs typeface=\"{face}\"/></a:rPr>"
            ));
            let t = WritingApp::escape_xml(text);
            let space = if text.starts_with(' ') || text.ends_with(' ') {
                " xml:space=\"preserve\""
            } else {
                ""
            };
            format!(
                "<a:r>{pr}<a:t{space}>{t}</a:t></a:r>",
                pr = pr,
                space = space,
                t = t
            )
        }
        // One paragraph from inline spans.
        fn para(
            spans: &[Span],
            bold: bool,
            italic: bool,
            size_hpt: u32,
            color: &str,
            face: &str,
            _ns_a: &str,
            bullet: bool,
            center: bool,
            level: u8,
        ) -> String {
            let mut ppr = format!("<a:pPr lvl=\"{level}\"");
            if center {
                ppr.push_str(" algn=\"ctr\"");
            }
            ppr.push('>');
            if bullet {
                ppr.push_str("<a:buChar char=\"\u{2022}\"/><a:buSzPct val=\"100000\"/>");
            } else {
                ppr.push_str("<a:buNone/>");
            }
            ppr.push_str("</a:pPr>");
            let mut runs = String::new();
            for s in spans {
                if s.text.is_empty() {
                    continue;
                }
                runs.push_str(&run(
                    &s.text,
                    bold || s.bold,
                    italic || s.italic,
                    size_hpt,
                    color,
                    face,
                    NS_A,
                ));
            }
            if runs.is_empty() {
                runs.push_str(&run("", bold, italic, size_hpt, color, face, NS_A));
            }
            format!("<a:p>{ppr}{runs}</a:p>", ppr = ppr, runs = runs)
        }
        let mut images = ImageStore::default();
        // Per slide: (slide xml, notes text, image placements).
        struct PlacedImg {
            idx: usize,
            alt: String,
            x: i64,
            y: i64,
            cx: i64,
            cy: i64,
            /// Center-crop amounts (1000ths of a percent) for the cover
            /// behavior the audience window uses: (left, top, right, bottom).
            crop: (u32, u32, u32, u32),
        }
        let mut slide_xmls: Vec<String> = Vec::new();
        let mut notes_texts: Vec<String> = Vec::new();
        let mut slide_imgs: Vec<Vec<PlacedImg>> = Vec::new();
        for (i, slide) in slides.iter().enumerate() {
            let layout = layouts.get(i).copied().unwrap_or(SlideLayout::Stacked);
            let scheme = self.slide_scheme(i);
            let bg_hex = hex(scheme.bg.unwrap_or(self.theme.bg_app()));
            let bright_hex = hex(scheme.bright);
            let main_hex = hex(scheme.main);
            let dim_hex = hex(scheme.dim);
            let title = if slide.title.is_empty() {
                "(untitled)".to_string()
            } else {
                slide.title.clone()
            };
            let title_para = format!(
                "<a:p><a:pPr algn=\"ctr\"><a:buNone/></a:pPr>{}</a:p>",
                run(&title, true, false, 3200, &bright_hex, &header_face, NS_A)
            );
            let mut body_paras: Vec<String> = Vec::new();
            let mut img_srcs: Vec<(String, String)> = Vec::new();
            // True once any real (non-image) visual lands in the body, so
            // text-free slides skip the body box instead of showing an
            // empty "Click to add text" placeholder.
            let mut has_body = false;
            for block in &slide.visual {
                match block {
                    Block::Heading(level, text) => {
                        let size = match level {
                            3 => 2400,
                            4 => 2000,
                            _ => 2200,
                        };
                        body_paras.push(para(
                            &Self::parse_spans(text),
                            true,
                            false,
                            size,
                            &bright_hex,
                            &header_face,
                            NS_A,
                            false,
                            false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Bullet(text) => {
                        body_paras.push(para(
                            &Self::parse_spans(text),
                            false,
                            false,
                            1800,
                            &main_hex,
                            &body_face,
                            NS_A,
                            true,
                            false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Numbered(n, text) => {
                        let mut spans = vec![Span {
                            text: format!("{n}.  "),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(text));
                        body_paras.push(para(
                            &spans, false, false, 1800, &main_hex, &body_face, NS_A, false, false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Task(done, text) => {
                        let mut spans = vec![Span {
                            text: if *done {
                                "[x]  ".to_string()
                            } else {
                                "[ ]  ".to_string()
                            },
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(text));
                        body_paras.push(para(
                            &spans, false, false, 1800, &main_hex, &body_face, NS_A, false, false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Quote(text) => {
                        body_paras.push(para(
                            &Self::parse_spans(text),
                            false,
                            true,
                            1600,
                            &dim_hex,
                            &body_face,
                            NS_A,
                            false,
                            false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Code(code) => {
                        let mut lines = 0;
                        for line in code.lines() {
                            body_paras.push(para(
                                &Self::parse_spans(line),
                                false,
                                false,
                                1100,
                                &main_hex,
                                "Courier New",
                                NS_A,
                                false,
                                false,
                                0,
                            ));
                            lines += 1;
                        }
                        if lines > 0 {
                            has_body = true;
                        }
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        for line in Self::table_text_rows(headers, rows, aligns) {
                            body_paras.push(para(
                                &Self::parse_spans(&line),
                                false,
                                false,
                                1400,
                                &main_hex,
                                &body_face,
                                NS_A,
                                false,
                                false,
                                0,
                            ));
                        }
                        has_body = true;
                    }
                    Block::Math { text, .. } => {
                        body_paras.push(para(
                            &Self::parse_spans(text),
                            false,
                            false,
                            1800,
                            &main_hex,
                            &body_face,
                            NS_A,
                            false,
                            false,
                            0,
                        ));
                        has_body = true;
                    }
                    Block::Hr => {
                        body_paras.push(format!(
                            "<a:p><a:pPr algn=\"ctr\"><a:buNone/></a:pPr>{}</a:p>",
                            run("---", false, false, 1800, &dim_hex, &body_face, NS_A)
                        ));
                        has_body = true;
                    }
                    Block::Image { alt, src } => img_srcs.push((alt.clone(), src.clone())),
                    Block::Para(_) => {}
                }
            }
            // Image placement per layout (EMU). `cover` matches the
            // audience window's center-crop; `fit` matches its contain
            // behavior for stacked images.
            let mut placed: Vec<PlacedImg> = Vec::new();
            let mut place_image = |alt: &str,
                                   src: &str,
                                   x: i64,
                                   y: i64,
                                   bw: i64,
                                   bh: i64,
                                   out: &mut Vec<PlacedImg>,
                                   images: &mut ImageStore,
                                   cover: bool| {
                let Some((bytes, kind)) = self.resolve_image_bytes(src) else {
                    return false;
                };
                let (w_px, h_px) = self
                    .image_dimensions_cached(src, &bytes)
                    .unwrap_or((800, 600));
                if w_px == 0 || h_px == 0 {
                    return false;
                }
                let w_emu = w_px as f64 * 9525.0;
                let h_emu = h_px as f64 * 9525.0;
                let (ox, oy, cx, cy, crop) = if cover {
                    // Fill the box, then center-crop the overflow (in
                    // 1000ths of a percent per side, like the app's
                    // center-cropped cover images).
                    let scale = (bw as f64 / w_emu).max(bh as f64 / h_emu).max(0.01);
                    let sw = w_emu * scale;
                    let sh = h_emu * scale;
                    let crop_x = (((sw - bw as f64).max(0.0) / 2.0) / sw * 100_000.0) as u32;
                    let crop_y = (((sh - bh as f64).max(0.0) / 2.0) / sh * 100_000.0) as u32;
                    (
                        x.max(0),
                        y.max(0),
                        bw.max(1),
                        bh.max(1),
                        (crop_x, crop_y, crop_x, crop_y),
                    )
                } else {
                    let mut scale = (bw as f64 / w_emu).min(bh as f64 / h_emu);
                    scale = scale.min(1.0).max(0.01);
                    let cx = (w_emu * scale) as i64;
                    let cy = (h_emu * scale) as i64;
                    // Center within the box.
                    let ox = x + (bw - cx) / 2;
                    let oy = y + (bh - cy) / 2;
                    (ox.max(0), oy.max(0), cx.max(1), cy.max(1), (0, 0, 0, 0))
                };
                let idx = images.add(src, bytes, &kind);
                out.push(PlacedImg {
                    idx,
                    alt: alt.to_string(),
                    x: ox,
                    y: oy,
                    cx,
                    cy,
                    crop,
                });
                true
            };
            match layout {
                SlideLayout::FullBleed => {
                    if let Some((alt, src)) = img_srcs.first() {
                        place_image(alt, src, 0, 0, SLD_W, SLD_H, &mut placed, &mut images, true);
                    }
                }
                SlideLayout::Split { image_left } => {
                    let half = SLD_W / 2;
                    let ix = if image_left { 0i64 } else { half };
                    let cells = Self::pptx_grid_cells(ix, 0, half, SLD_H, img_srcs.len());
                    for ((alt, src), (x, y, bw, bh)) in img_srcs.iter().take(4).zip(cells.iter()) {
                        place_image(alt, src, *x, *y, *bw, *bh, &mut placed, &mut images, true);
                    }
                }
                SlideLayout::Grid => {
                    let cells = Self::pptx_grid_cells(0, 0, SLD_W, SLD_H, img_srcs.len());
                    for ((alt, src), (x, y, bw, bh)) in img_srcs.iter().take(4).zip(cells.iter()) {
                        place_image(alt, src, *x, *y, *bw, *bh, &mut placed, &mut images, true);
                    }
                }
                SlideLayout::Stacked => {
                    if !img_srcs.is_empty() {
                        // Text keeps the top; images share a bottom strip.
                        let n = img_srcs.len() as i64;
                        let strip_y = 4_400_000i64;
                        let strip_h = 2_100_000i64;
                        let gap = 228_600i64;
                        let avail_w = SLD_W - 914_400 - gap * (n - 1).max(0);
                        let cell_w = (avail_w / n.max(1)).max(500_000);
                        for (k, (alt, src)) in img_srcs.iter().enumerate() {
                            let x = 457_200 + k as i64 * (cell_w + gap);
                            place_image(
                                alt,
                                src,
                                x,
                                strip_y,
                                cell_w,
                                strip_h,
                                &mut placed,
                                &mut images,
                                false,
                            );
                        }
                    }
                }
            }
            // Shape geometry per layout (derived from the slide size so
            // both 16:9 and 4:3 keep the same margins and text sizes).
            let half = SLD_W / 2;
            let title_w = SLD_W - 914_400;
            let body_wide = SLD_W - 1_279_200;
            let split_text_w = (half - 996_000).max(2_000_000);
            // The title box stays inside the text column on split slides:
            // a full-width box would run underneath the image and PowerPoint
            // would clip the title where the picture covers it.
            let (title_off, title_w, body_off, body_ext) = match layout {
                SlideLayout::FullBleed => (
                    (457_200i64, 274_320i64),
                    body_wide,
                    (639_600i64, 5_200_000i64),
                    (body_wide, 1_200_000i64),
                ),
                SlideLayout::Split { image_left } => {
                    let tx = if image_left {
                        half + 304_000i64
                    } else {
                        457_200i64
                    };
                    let tw = split_text_w + 182_400;
                    (
                        (tx, 274_320i64),
                        tw,
                        (tx + 182_400, 1_645_920i64),
                        (split_text_w, 4_663_440i64),
                    )
                }
                SlideLayout::Grid => (
                    (457_200i64, 274_320i64),
                    body_wide,
                    (639_600i64, 5_200_000i64),
                    (body_wide, 1_200_000i64),
                ),
                SlideLayout::Stacked => (
                    (457_200i64, 274_320i64),
                    title_w,
                    (639_600i64, 1_645_920i64),
                    (body_wide, 2_600_000i64),
                ),
            };
            let mut tree = String::new();
            tree.push_str(&format!(
                "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
            <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/>\
            <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>",
                w = SLD_W,
                h = SLD_H
            ));
            let mut next_id = 2u32;
            if layout != SlideLayout::FullBleed && layout != SlideLayout::Grid
                || title != "(untitled)"
            {
                if !((layout == SlideLayout::FullBleed || layout == SlideLayout::Grid)
                    && slide.title.is_empty())
                {
                    tree.push_str(&format!(
                        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Title\"/>\
                     <p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                     <p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr>\
                     <p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/>\
                     <a:ext cx=\"{tw}\" cy=\"1097280\"/></a:xfrm>\
                     <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
                     <p:txBody><a:bodyPr wrap=\"square\" anchor=\"ctr\">\
                     <a:normAutofit/></a:bodyPr><a:lstStyle/>{title_para}</p:txBody></p:sp>",
                        id = next_id,
                        x = title_off.0,
                        y = title_off.1,
                        tw = title_w,
                        title_para = title_para,
                    ));
                    next_id += 1;
                }
            }
            if has_body {
                // Split slides vertically center their text on screen, so
                // center the body within its box too; stacked slides stay
                // top-anchored like the audience window.
                let body_anchor = if matches!(layout, SlideLayout::Split { .. }) {
                    " anchor=\"ctr\""
                } else {
                    ""
                };
                tree.push_str(&format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Content\"/>\
                 <p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                 <p:nvPr><p:ph type=\"body\"/></p:nvPr></p:nvSpPr>\
                 <p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/>\
                 <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
                 <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
                 <p:txBody><a:bodyPr wrap=\"square\"{body_anchor}><a:normAutofit/></a:bodyPr>\
                 <a:lstStyle/>{body}</p:txBody></p:sp>",
                    id = next_id,
                    x = body_off.0,
                    y = body_off.1,
                    cx = body_ext.0,
                    cy = body_ext.1,
                    body = body_paras.join(""),
                ));
                next_id += 1;
            }
            for p in &placed {
                let alt_esc = Self::escape_xml(if p.alt.is_empty() { "image" } else { &p.alt });
                let src_rect = if p.crop != (0, 0, 0, 0) {
                    format!(
                        "<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
                        p.crop.0, p.crop.1, p.crop.2, p.crop.3
                    )
                } else {
                    String::new()
                };
                tree.push_str(&format!(
                    "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{alt}\"/>\
                 <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>\
                 <p:nvPr/></p:nvPicPr>\
                 <p:blipFill><a:blip r:embed=\"rIdImg{img}\">{src_rect}</a:blip>\
                 <a:stretch><a:fillRect/></a:stretch></p:blipFill>\
                 <p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/>\
                 <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
                 <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                    id = next_id,
                    alt = alt_esc,
                    img = p.idx,
                    src_rect = src_rect,
                    x = p.x,
                    y = p.y,
                    cx = p.cx,
                    cy = p.cy,
                ));
                next_id += 1;
            }
            let slide_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <p:sld xmlns:a=\"{ns_a}\" xmlns:r=\"{ns_r}\" xmlns:p=\"{ns_p}\">\
             <p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{bg}\"/>\
             </a:solidFill><a:effectLst/></p:bgPr></p:bg>\
             <p:spTree>{tree}</p:spTree></p:cSld>\
             <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
                ns_a = NS_A,
                ns_r = NS_R,
                ns_p = NS_P,
                bg = bg_hex,
                tree = tree,
            );
            slide_xmls.push(slide_xml);
            slide_imgs.push(placed);
            notes_texts.push(slide.notes_text());
        }
        // File assembly.
        let n = slide_xmls.len();
        let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
         <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
         <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
         <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>\
         <Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/>",
    );
        for i in 1..=n {
            content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>\
             <Override PartName=\"/ppt/notesSlides/notesSlide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"
        ));
        }
        let mut seen_ext: Vec<&str> = Vec::new();
        for img in &images.items {
            let ext = img.name.rsplit('.').next().unwrap_or("");
            if !seen_ext.contains(&ext) {
                seen_ext.push(ext);
                let mime = match ext {
                    "png" => "image/png",
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    _ => "application/octet-stream",
                };
                content_types.push_str(&format!(
                    "<Default Extension=\"{ext}\" ContentType=\"{mime}\"/>"
                ));
            }
        }
        content_types.push_str(
        "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
         <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>\
         </Types>",
    );
        const PKG_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/>\
        <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
        <Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>\
        </Relationships>";
        let mut sld_ids = String::new();
        for i in 1..=n {
            sld_ids.push_str(&format!(
                "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
                255 + i,
                1 + i
            ));
        }
        let notes_master_rid = 2 + n;
        // Notes slides are discovered through their own rels (each one
        // points at the notes master and its slide), so the presentation
        // lists only the single notes master here — never the notes slides.
        let notes_slide_ids = format!(
            "<p:notesMasterId r:id=\"rId{notes}\"/>",
            notes = notes_master_rid
        );
        let presentation = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:presentation xmlns:a=\"{ns_a}\" xmlns:r=\"{ns_r}\" xmlns:p=\"{ns_p}\">\
         <p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
         <p:notesMasterIdLst>{notes_ids}</p:notesMasterIdLst>\
         <p:sldIdLst>{sld_ids}</p:sldIdLst>\
         <p:sldSz cx=\"{w}\" cy=\"{h}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
        ns_a = NS_A, ns_r = NS_R, ns_p = NS_P,
        notes_ids = notes_slide_ids, sld_ids = sld_ids, w = SLD_W, h = SLD_H,
    );
        let mut pres_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>",
    );
        for i in 1..=n {
            pres_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{i}.xml\"/>",
            1 + i
        ));
        }
        pres_rels.push_str(&format!(
        "<Relationship Id=\"rId{notes}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/>",
        notes = notes_master_rid
    ));
        pres_rels.push_str("</Relationships>");
        let slide_master = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <p:sldMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
        <p:cSld><p:bg><p:bgPr/></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
        <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
        <p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz=\"4400\"/></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr sz=\"1800\"/></a:lvl1pPr></p:bodyStyle></p:txStyles></p:sldMaster>", w = SLD_W, h = SLD_H);
        const SLIDE_MASTER_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>\
        <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>\
        </Relationships>";
        const SLIDE_LAYOUT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <p:sldLayout xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" type=\"blank\" preserve=\"1\">\
        <p:cSld name=\"Blank\"><p:bg><p:bgPr/></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
        <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr><p:timing><p:tnLst/></p:timing></p:sldLayout>";
        const SLIDE_LAYOUT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/>\
        </Relationships>";
        const THEME: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Ariadne\">\
        <a:themeElements><a:clrScheme name=\"Office\"><a:dk1><a:sysClr val=\"windowText\" lastClr=\"000000\"/></a:dk1><a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"1F2933\"/></a:dk2><a:lt2><a:srgbClr val=\"EEECE1\"/></a:lt2><a:accent1><a:srgbClr val=\"0F2A44\"/></a:accent1><a:accent2><a:srgbClr val=\"84A98C\"/></a:accent2><a:accent3><a:srgbClr val=\"E5989B\"/></a:accent3><a:accent4><a:srgbClr val=\"F2DB6B\"/></a:accent4><a:accent5><a:srgbClr val=\"546A8F\"/></a:accent5><a:accent6><a:srgbClr val=\"D4A373\"/></a:accent6><a:hlink><a:srgbClr val=\"0066CC\"/></a:hlink><a:folHlink><a:srgbClr val=\"800080\"/></a:folHlink></a:clrScheme>\
        <a:fmtScheme name=\"Office\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>";
        const NOTES_MASTER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <p:notesMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
        <p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
        <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>";
        const NOTES_MASTER_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>\
        </Relationships>";
        let title_esc = slides
            .first()
            .map(|s| Self::escape_xml(&Self::inferred_title_from_slide(s)))
            .unwrap_or_else(|| "Ariadne presentation".to_string());
        let core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{t}</dc:title><dc:creator>Ariadne</dc:creator></cp:coreProperties>",
        t = title_esc
    );
        let app_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>Ariadne</Application><PresentationFormat>{fmt}</PresentationFormat><Slides>{n}</Slides><Notes>{n}</Notes></Properties>",
        fmt = match aspect {
            PresentAspect::SixteenNine => "Widescreen",
            PresentAspect::FourThree => "On-screen Show (4:3)",
        },
        n = n
    );
        let mut owned: Vec<(String, Vec<u8>)> = vec![
            (
                "[Content_Types].xml".to_string(),
                content_types.into_bytes(),
            ),
            ("_rels/.rels".to_string(), PKG_RELS.as_bytes().to_vec()),
            (
                "ppt/presentation.xml".to_string(),
                presentation.into_bytes(),
            ),
            (
                "ppt/_rels/presentation.xml.rels".to_string(),
                pres_rels.into_bytes(),
            ),
            (
                "ppt/slideMasters/slideMaster1.xml".to_string(),
                slide_master.into_bytes(),
            ),
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels".to_string(),
                SLIDE_MASTER_RELS.as_bytes().to_vec(),
            ),
            (
                "ppt/slideLayouts/slideLayout1.xml".to_string(),
                SLIDE_LAYOUT.as_bytes().to_vec(),
            ),
            (
                "ppt/slideLayouts/_rels/slideLayout1.xml.rels".to_string(),
                SLIDE_LAYOUT_RELS.as_bytes().to_vec(),
            ),
            (
                "ppt/theme/theme1.xml".to_string(),
                THEME.as_bytes().to_vec(),
            ),
            (
                "ppt/notesMasters/notesMaster1.xml".to_string(),
                NOTES_MASTER.as_bytes().to_vec(),
            ),
            (
                "ppt/notesMasters/_rels/notesMaster1.xml.rels".to_string(),
                NOTES_MASTER_RELS.as_bytes().to_vec(),
            ),
            ("docProps/core.xml".to_string(), core.into_bytes()),
            ("docProps/app.xml".to_string(), app_xml.into_bytes()),
        ];
        for (k, slide_xml) in slide_xmls.iter().enumerate() {
            let i = k + 1;
            owned.push((
                format!("ppt/slides/slide{i}.xml"),
                slide_xml.clone().into_bytes(),
            ));
            let mut rels = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>"
        );
            for p in &slide_imgs[k] {
                let ext = images.items[p.idx].name.rsplit('.').next().unwrap_or("png");
                let mime = match ext {
                    "png" => "image/png",
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    _ => "application/octet-stream",
                };
                let _ = mime;
                rels.push_str(&format!(
                "<Relationship Id=\"rIdImg{idx}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/{name}\"/>",
                idx = p.idx,
                name = images.items[p.idx].name,
            ));
            }
            // The slide points at its notes slide (rId2 is free here:
            // image rels use the rIdImg prefix), mirroring what
            // PowerPoint itself writes.
            rels.push_str(&format!(
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide{i}.xml\"/>"
        ));
            rels.push_str("</Relationships>");
            owned.push((
                format!("ppt/slides/_rels/slide{i}.xml.rels"),
                rels.into_bytes(),
            ));
            // Real notes slide for the speaker notes.
            let notes = &notes_texts[k];
            let notes_body = if notes.trim().is_empty() {
                format!(
                    "<a:p><a:pPr><a:buNone/></a:pPr>{}</a:p>",
                    run("", false, false, 1200, "808080", &body_face, NS_A)
                )
            } else {
                notes
                    .lines()
                    .map(|line| {
                        format!(
                            "<a:p><a:pPr><a:buNone/></a:pPr>{}</a:p>",
                            run(line, false, false, 1200, "404040", &body_face, NS_A)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("")
            };
            let notes_slide = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <p:notes xmlns:a=\"{ns_a}\" xmlns:r=\"{ns_r}\" xmlns:p=\"{ns_p}\">\
             <p:cSld><p:spTree>\
             <p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
             <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
             <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes\"/>\
             <p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
             <p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr>\
             <p:spPr><a:xfrm><a:off x=\"457200\" y=\"457200\"/>\
             <a:ext cx=\"5943600\" cy=\"7683500\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
             <p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/>{body}</p:txBody></p:sp>\
             </p:spTree></p:cSld>\
             <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",
                ns_a = NS_A,
                ns_r = NS_R,
                ns_p = NS_P,
                body = notes_body,
            );
            owned.push((
                format!("ppt/notesSlides/notesSlide{i}.xml"),
                notes_slide.into_bytes(),
            ));
            let notes_rels = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/slide{i}.xml\"/>\
             </Relationships>"
        );
            owned.push((
                format!("ppt/notesSlides/_rels/notesSlide{i}.xml.rels"),
                notes_rels.into_bytes(),
            ));
        }
        for img in &images.items {
            owned.push((format!("ppt/media/{}", img.name), img.bytes.clone()));
        }
        let refs: Vec<(&str, &[u8])> = owned
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice()))
            .collect();
        crate::archive::build_zip(&refs)
    }
}
