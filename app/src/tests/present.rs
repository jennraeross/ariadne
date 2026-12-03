//! Present tests.

use super::*;

#[test]
fn present_pptx_has_styled_slides_and_real_notes() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# AlphaTitle\n\n- bullet one\n\nSecretNoteXYZ\n\n## BetaTitle\n\nBody text.\n".to_string();
    app.present_sheet = Some(0);
    app.present_colors = vec!["#123456".to_string()];
    app.present_header_font = Some("Georgia".to_string());
    app.present_body_font = Some("Arial".to_string());
    let pptx = app.export_present_pptx_bytes(PresentAspect::SixteenNine);
    let entries = parse_stored_zip(&pptx).expect("valid pptx");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"ppt/slides/slide1.xml"));
    assert!(names.contains(&"ppt/slides/slide2.xml"));
    assert!(names.contains(&"ppt/notesSlides/notesSlide1.xml"));
    let slide1 = entries
        .iter()
        .find(|(n, _)| n == "ppt/slides/slide1.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let s1 = String::from_utf8_lossy(&slide1);
    assert!(s1.contains("AlphaTitle"), "slide has title");
    assert!(s1.contains("bullet one"), "slide has editable bullet");
    assert!(s1.contains("123456"), "slide uses the Style tab background");
    assert!(s1.contains("Georgia"), "slide uses the header font");
    assert!(s1.contains("Arial"), "slide uses the body font");
    assert!(s1.contains("<p:sp"), "editable shapes");
    assert!(!s1.contains("SecretNoteXYZ"), "notes stay out of the slide");
    let notes1 = entries
        .iter()
        .find(|(n, _)| n == "ppt/notesSlides/notesSlide1.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let n1 = String::from_utf8_lossy(&notes1);
    assert!(n1.contains("SecretNoteXYZ"), "real notes slide");
}

#[test]
fn present_pdf_is_16x9_slides_only() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# AlphaTitle\n\n- bullet one\n\nSecretNoteXYZ\n\n## BetaTitle\n\nBody text.\n".to_string();
    app.present_sheet = Some(0);
    app.present_colors = vec!["#123456".to_string()];
    let (pdf, warnings) = app.export_present_pdf_bytes(PresentAspect::SixteenNine);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 960 540]"), "16:9 slide size");
    assert_eq!(
        text.matches("/Type /Page ").count(),
        2,
        "one page per slide"
    );
    assert!(text.contains("AlphaTitle"));
    assert!(text.contains("BetaTitle"));
    assert!(!text.contains("SecretNoteXYZ"), "notes excluded from PDF");
}

#[test]
fn present_exports_support_4x3() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# SoloTitle\n\n- one\n".to_string();
    app.present_sheet = Some(0);
    let (pdf, warnings) = app.export_present_pdf_bytes(PresentAspect::FourThree);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 720 540]"), "4:3 slide size");
    assert!(text.contains("SoloTitle"));
    let pptx = app.export_present_pptx_bytes(PresentAspect::FourThree);
    let entries = parse_stored_zip(&pptx).expect("valid pptx");
    let presentation = entries
        .iter()
        .find(|(n, _)| n == "ppt/presentation.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let p = String::from_utf8_lossy(&presentation);
    assert!(
        p.contains("<p:sldSz cx=\"9144000\" cy=\"6858000\""),
        "4:3 slide size"
    );
}

/// Notes slides must be discoverable: exactly one notes-master
/// reference in the presentation, and no notes-slide rels at the
/// presentation level (each notes slide points at its slide itself).
#[test]
fn present_pptx_notes_linkage_is_valid() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# T1\n\nNote one.\n\n## T2\n\nNote two.\n".to_string();
    app.present_sheet = Some(0);
    let pptx = app.export_present_pptx_bytes(PresentAspect::SixteenNine);
    let entries = parse_stored_zip(&pptx).expect("valid pptx");
    let presentation = entries
        .iter()
        .find(|(n, _)| n == "ppt/presentation.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let p = String::from_utf8_lossy(&presentation);
    assert_eq!(
        p.matches("<p:notesMasterId ").count(),
        1,
        "single notes-master reference"
    );
    assert!(
        p.contains("<p:notesMasterId r:id=\"rId4\"/>"),
        "notes master referenced, got: {p}"
    );
    let pres_rels = entries
        .iter()
        .find(|(n, _)| n == "ppt/_rels/presentation.xml.rels")
        .map(|(_, d)| d.clone())
        .unwrap();
    let rels = String::from_utf8_lossy(&pres_rels);
    assert!(
        !rels.contains("notesSlide"),
        "no presentation-level notes rels"
    );
    assert!(
        rels.contains("Target=\"notesMasters/notesMaster1.xml\""),
        "notes master reachable"
    );
    for i in 1..=2 {
        let name = format!("ppt/notesSlides/_rels/notesSlide{i}.xml.rels");
        let nr = entries
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| d.clone())
            .unwrap();
        let nrt = String::from_utf8_lossy(&nr);
        assert!(
            nrt.contains(&format!("Target=\"../slides/slide{i}.xml\"")),
            "notes slide {i} points at its slide"
        );
        // ECMA-376: the notes part root is p:notes (p:notesSlide
        // is rejected, silently dropping the notes).
        let xml_name = format!("ppt/notesSlides/notesSlide{i}.xml");
        let xml = entries
            .iter()
            .find(|(n, _)| *n == xml_name)
            .map(|(_, d)| d.clone())
            .unwrap();
        let xt = String::from_utf8_lossy(&xml);
        assert!(xt.contains("<p:notes "), "notes part uses the p:notes root");
        // Each slide points at its own notes slide, as PowerPoint does.
        let rel_name = format!("ppt/slides/_rels/slide{i}.xml.rels");
        let sr = entries
            .iter()
            .find(|(n, _)| *n == rel_name)
            .map(|(_, d)| d.clone())
            .unwrap();
        let srt = String::from_utf8_lossy(&sr);
        assert!(
            srt.contains(&format!("Target=\"../notesSlides/notesSlide{i}.xml\"")),
            "slide {i} points at its notes slide"
        );
    }
}

/// Split slides must keep the title inside the text column (a
/// full-width box hides behind the picture and PowerPoint clips it),
/// cover-crop the image like the audience window, and omit the body
/// box when there is no body text (no "Click to add text" prompt).
#[test]
fn present_pptx_split_matches_audience_layout() {
    let _storage = isolate_storage();
    // Wide image in the tall half-box: cover-cropping must trim the
    // sides, exactly like the app's center-cropped cover images.
    let pixels = image::RgbaImage::from_pixel(200, 100, image::Rgba([200, 100, 50, 255]));
    let mut buf = Vec::new();
    image::DynamicImage::ImageRgba8(pixels)
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    use base64::Engine as _;
    let uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&buf)
    );
    let mut app = sample_app();
    app.sheets[0].content = format!("# SplitTitle\n\n![desk]({uri})\n");
    app.present_sheet = Some(0);
    let pptx = app.export_present_pptx_bytes(PresentAspect::SixteenNine);
    let entries = parse_stored_zip(&pptx).expect("valid pptx");
    let slide = entries
        .iter()
        .find(|(n, _)| n == "ppt/slides/slide1.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let s = String::from_utf8_lossy(&slide);
    assert!(s.contains("SplitTitle"));
    // Title box constrained to the left text column (image is on the
    // right half starting at x=6096000): 457200 + 5282400 = 5739600.
    assert!(
        s.contains("<a:off x=\"457200\" y=\"274320\"/><a:ext cx=\"5282400\""),
        "title stays in the text column, got: {s}"
    );
    // No body box at all: nothing for PowerPoint to prompt about.
    assert!(
        !s.contains("<p:ph type=\"body\"/>"),
        "no empty body placeholder"
    );
    // Cover-crop: the 2:1 image fills the 0.89:1 half-box by trimming
    // left and right (l and r nonzero, t and b zero).
    assert!(s.contains("<a:srcRect"), "cover-crop emitted");
    let l = s.find("<a:srcRect").unwrap();
    let rect = &s[l..l + 60];
    assert!(
        rect.contains("t=\"0\"") && rect.contains("b=\"0\""),
        "no vertical crop: {rect}"
    );
    assert!(!rect.contains("l=\"0\""), "sides cropped: {rect}");
}

#[test]
fn present_style_colors_rotate_and_persist() {
    let _storage = isolate_storage();
    // Hex parsing is case-insensitive, `#` optional.
    assert!(WritingApp::present_color_from_hex("#ff0000").is_some());
    assert!(WritingApp::present_color_from_hex("00FF00").is_some());
    assert!(WritingApp::present_color_from_hex("#zzz").is_none());
    assert_eq!(
        WritingApp::present_color_hex(egui::Color32::from_rgb(1, 2, 3)),
        "#010203"
    );
    // Empty colors fall back to the app theme (no custom bg).
    let mut app = sample_app();
    assert!(app.slide_bg(0).is_none());
    assert!(app.slide_scheme(0).bg.is_none());
    // Multiple colors rotate per slide index.
    app.present_colors = vec!["#ff0000".to_string(), "#00ff00".to_string()];
    assert_eq!(
        app.slide_bg(0),
        WritingApp::present_color_from_hex("#ff0000")
    );
    assert_eq!(
        app.slide_bg(1),
        WritingApp::present_color_from_hex("#00ff00")
    );
    assert_eq!(
        app.slide_bg(2),
        WritingApp::present_color_from_hex("#ff0000")
    );
    // Invalid entries are skipped, not fatal.
    app.present_colors = vec!["not-a-color".to_string()];
    assert!(app.slide_bg(0).is_none());
    // Header/body fonts persist through save/load.
    app.present_colors = vec!["#123456".to_string(), "#abcdef".to_string()];
    app.present_header_font = Some("Georgia".to_string());
    app.present_body_font = Some("Helvetica".to_string());
    app.present_font_family = None;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.present_colors, vec!["#123456", "#abcdef"]);
    assert_eq!(back.present_header_font.as_deref(), Some("Georgia"));
    assert_eq!(back.present_body_font.as_deref(), Some("Helvetica"));
    // Legacy single font migrates to both header and body.
    app.present_header_font = None;
    app.present_body_font = None;
    app.present_font_family = Some("Georgia".to_string());
    app.save_library();
    // Simulate an older save that only has the legacy field: reload
    // through SavedLibrary JSON with just that field set.
    let legacy_font = r#"{"version":1,"groups":[],"sheets":[],"selection":{"Group":0},"selected_sheet":0,"present_font_family":"Georgia"}"#;
    let saved_legacy: SavedLibrary = serde_json::from_str(legacy_font).expect("legacy font parses");
    assert_eq!(saved_legacy.present_font_family.as_deref(), Some("Georgia"));
    assert!(saved_legacy.present_header_font.is_none());
    // Split fields fall back to the legacy font until set.
    let mut migrated = sample_app();
    migrated.present_font_family = Some("Georgia".to_string());
    assert_eq!(migrated.present_header_family().as_deref(), Some("Georgia"));
    assert_eq!(migrated.present_body_family().as_deref(), Some("Georgia"));
    migrated.present_header_font = Some("Helvetica".to_string());
    assert_eq!(
        migrated.present_header_family().as_deref(),
        Some("Helvetica")
    );
    assert_eq!(migrated.present_body_family().as_deref(), Some("Georgia"));
    // Legacy saves without the fields stay on the app theme.
    let legacy =
        r#"{"version":1,"groups":[],"sheets":[],"selection":{"Group":0},"selected_sheet":0}"#;
    let saved: SavedLibrary = serde_json::from_str(legacy).expect("legacy parses");
    assert!(saved.present_colors.is_empty());
    assert_eq!(saved.present_font_family, None);
    assert!(saved.present_header_font.is_none());
    assert!(saved.present_body_font.is_none());
}

#[test]
fn present_preset_themes_match_ui_themes() {
    // Every prebuilt Coolors palette parses and has 5 colors.
    for (name, cols) in WritingApp::PRESENT_THEMES {
        assert_eq!(cols.len(), 5, "{name} preset length");
        for hex in cols {
            assert!(
                WritingApp::present_color_from_hex(hex).is_some(),
                "{name} preset color {hex} parses"
            );
        }
        let via_lookup = WritingApp::present_preset_colors(name);
        assert_eq!(
            via_lookup,
            cols.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
            "{name} lookup round-trips"
        );
    }
    assert!(WritingApp::present_preset_colors("No Such Theme").is_empty());
    // Applying a preset is detected; editing breaks the match.
    let _storage = isolate_storage();
    let mut app = sample_app();
    assert!(app.present_preset_match().is_none());
    app.present_colors = WritingApp::present_preset_colors("Rosette");
    assert_eq!(app.present_preset_match(), Some("Rosette"));
    app.present_colors.push("#123456".to_string());
    assert!(app.present_preset_match().is_none());
    app.present_colors.clear();
    assert!(app.present_preset_match().is_none());
}

/// Dim slide text (quotes, placeholders, counters) must stay readable:
/// WCAG large-text floor is 3:1 against its own slide background.
/// Fixed grays failed this on mid-tones (1.3:1 on `#bd5d5d`).
#[test]
fn present_dim_text_contrast_floor() {
    fn lin(c: f32) -> f32 {
        let c = c / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(c: egui::Color32) -> f32 {
        0.2126 * lin(c.r() as f32) + 0.7152 * lin(c.g() as f32) + 0.0722 * lin(c.b() as f32)
    }
    fn blended(bg: egui::Color32, fg: egui::Color32) -> egui::Color32 {
        // Composite with alpha applied exactly once: Color32 is premultiplied,
        // so read the straight components before blending.
        let [r, g, b, a] = fg.to_srgba_unmultiplied();
        let a = a as f32 / 255.0;
        egui::Color32::from_rgb(
            (r as f32 * a + bg.r() as f32 * (1.0 - a)).round() as u8,
            (g as f32 * a + bg.g() as f32 * (1.0 - a)).round() as u8,
            (b as f32 * a + bg.b() as f32 * (1.0 - a)).round() as u8,
        )
    }
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Every prebuilt palette color plus mid-tone grays near the
    // light/dark threshold.
    let mut hexes: Vec<String> = WritingApp::PRESENT_THEMES
        .iter()
        .flat_map(|(_, cols)| cols.iter().map(|c| c.to_string()))
        .collect();
    hexes.extend(
        ["#808080", "#737373", "#8c8c8c", "#bd5d5d", "#84a98c"]
            .iter()
            .map(|c| c.to_string()),
    );
    for hex in &hexes {
        let bg = WritingApp::present_color_from_hex(hex).expect("parses");
        app.present_colors = vec![hex.clone()];
        let scheme = app.slide_scheme(0);
        let eff = blended(bg, scheme.dim);
        let (hi, lo) = (lum(bg).max(lum(eff)), lum(bg).min(lum(eff)));
        let ratio = (hi + 0.05) / (lo + 0.05);
        assert!(
            ratio >= 3.0,
            "dim contrast {ratio:.2}:1 on {hex} below 3:1 floor"
        );
    }
}

#[test]
fn present_coolors_link_imports_palette() {
    // The documented example link yields its 5 colors, normalized.
    let cols = WritingApp::present_colors_from_coolors_link(
        "https://coolors.co/palette/ccd5ae-e9edc9-fefae0-faedcd-d4a373",
    )
    .expect("example parses");
    assert_eq!(
        cols,
        vec!["#ccd5ae", "#e9edc9", "#fefae0", "#faedcd", "#d4a373"]
    );
    // Case-insensitive, trailing slash and query strings tolerated.
    let cols = WritingApp::present_colors_from_coolors_link(
        "https://coolors.co/palette/CCD5AE-E9EDC9/?ref=share",
    )
    .expect("variants parse");
    assert_eq!(cols, vec!["#ccd5ae", "#e9edc9"]);
    // Non-palette pages, bad hex, and non-Coolors text fail.
    assert!(
        WritingApp::present_colors_from_coolors_link("https://coolors.co/color/ccd5ae").is_none()
    );
    assert!(
        WritingApp::present_colors_from_coolors_link("https://coolors.co/palette/zzzzzz").is_none()
    );
    assert!(WritingApp::present_colors_from_coolors_link("not a link").is_none());
    assert!(WritingApp::present_colors_from_coolors_link("").is_none());
}

#[test]
fn slides_split_headings_and_rules() {
    // `#` and `##` each start a slide: titles on slides, paragraphs as
    // speaker notes, lists and images as visuals.
    let slides = WritingApp::slides_from_content(
        "# Intro\n\nSay hello.\n\n- point one\n\n![Desk](attachment:abc)\n\n## Next\n\nMore notes.\n",
    );
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].title, "Intro");
    assert_eq!(slides[0].notes.len(), 1);
    assert!(matches!(&slides[0].notes[0], Block::Para(t) if t == "Say hello."));
    assert_eq!(slides[0].visual.len(), 2);
    assert!(matches!(&slides[0].visual[0], Block::Bullet(t) if t == "point one"));
    assert!(matches!(&slides[0].visual[1], Block::Image { .. }));
    assert_eq!(slides[1].title, "Next");
    assert_eq!(slides[1].notes_text(), "More notes.");
    // `---` forces an untitled split; `###` stays inside the slide.
    let slides = WritingApp::slides_from_content("# A\n\n---\n\n### Sub\n\nBody\n");
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].title, "A");
    assert!(slides[1].title.is_empty());
    assert!(matches!(&slides[1].visual[0], Block::Heading(3, t) if t == "Sub"));
    assert_eq!(slides[1].notes_text(), "Body");
    // No headings: one slide titled with the inferred title.
    let slides = WritingApp::slides_from_content("Just notes.\n");
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].title, "Just notes.");
    assert_eq!(slides[0].notes_text(), "Just notes.");
}

#[test]
fn handout_blocks_group_slides_with_notes() {
    let blocks =
        WritingApp::handout_blocks("# Intro\n\nSay hello.\n\n- point\n\n## Next\n\nMore.\n");
    // Slide 1 section: h2 title, bullet visual, note paragraph.
    assert!(
        matches!(&blocks[0], Block::Heading(2, t) if t.contains("Intro") && t.contains("slide 1 of 2"))
    );
    assert!(matches!(&blocks[1], Block::Bullet(t) if t == "point"));
    assert!(matches!(&blocks[2], Block::Para(t) if t == "Say hello."));
    // Slide 2 section after a rule.
    assert!(matches!(&blocks[3], Block::Hr));
    assert!(
        matches!(&blocks[4], Block::Heading(2, t) if t.contains("Next") && t.contains("slide 2 of 2"))
    );
    assert!(matches!(&blocks[5], Block::Para(t) if t == "More."));
}

#[test]
fn handout_toggle_flows_into_html() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Intro\n\nSay hello.\n".to_string();
    let plain = app.export_html(&[0]);
    assert!(plain.contains("Say hello."));
    assert!(!plain.contains("slide 1 of 1"));
    app.handout_notes = true;
    let handout = app.export_html(&[0]);
    assert!(handout.contains("Say hello."));
    assert!(handout.contains("slide 1 of 1"));
}

/// Audience-window bleed guard: images must tile the window exactly
/// (full-bleed cover, split halves touching, grid cells gapless),
/// with no counter strip or panel insets reserving space.
#[test]
fn present_audience_images_bleed_edge_to_edge() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let img = image::RgbaImage::from_pixel(64, 32, image::Rgba([200, 50, 50, 255]));
    let mut bytes = Vec::new();
    {
        let mut cur = std::io::Cursor::new(&mut bytes);
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cur, image::ImageFormat::Png)
            .unwrap();
    }
    use base64::Engine as _;
    let uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    );
    let render_images = |app: &mut WritingApp| {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(960.0, 640.0),
            )),
            ..Default::default()
        };
        // Pump the background decode worker until the queued image
        // uploads (or fails), then render the final frame. Shell-first
        // means the first frame is a placeholder by design.
        let mut rects = Vec::new();
        for _ in 0..200 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                let frame_ctx = ui.ctx().clone();
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(app.theme.bg_app())
                            .inner_margin(egui::Margin::same(0)),
                    )
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        app.render_audience_viewport(&frame_ctx, ui);
                    });
            });
            app.poll_present_images(&ctx);
            rects.clear();
            for clipped in &output.shapes {
                if let egui::Shape::Mesh(mesh) = &clipped.shape {
                    if mesh.texture_id != egui::TextureId::default() {
                        rects.push(mesh.calc_bounds());
                    }
                }
            }
            output.textures_delta.clear();
            // Break only once the upload has painted: the poll above
            // lands after this frame's shapes were produced, so a
            // just-drained queue still needs one more run to show.
            if !rects.is_empty() {
                break;
            }
            if app.present_image_pending.is_empty() {
                // No job in flight and still no image: give the worker
                // a beat to pick up the queue, then re-render. After a
                // bounded wait the asserts below report the failure.
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        rects
    };
    // Full-bleed lone image covers the whole window.
    app.sheets[0].content = format!("# Deck\n\n---\n\n![red]({uri})\n");
    app.present_sheet = Some(0);
    app.present_index = 1;
    app.present_tab = PresentTab::Slides;
    let rects = render_images(&mut app);
    assert_eq!(rects.len(), 1, "one cover image, got {rects:?}");
    let r = rects[0];
    assert!((r.min.x - 0.0).abs() < 0.5, "left bleeds: {r:?}");
    assert!((r.min.y - 0.0).abs() < 0.5, "top bleeds: {r:?}");
    assert!((r.max.x - 960.0).abs() < 0.5, "right bleeds: {r:?}");
    assert!(
        (r.max.y - 640.0).abs() < 0.5,
        "bottom fills (no counter strip): {r:?}"
    );
    // Split: image covers exactly the right half, touching the text.
    app.sheets[0].content = format!("# Title here\n\n![red]({uri})\n");
    app.present_sheet = Some(0);
    app.present_index = 0;
    app.present_slides_cache = None;
    app.image_decodes_this_frame = 0;
    let rects = render_images(&mut app);
    assert_eq!(rects.len(), 1, "one split image, got {rects:?}");
    let r = rects[0];
    assert!(
        (r.min.x - 480.0).abs() < 0.5,
        "image starts at midline: {r:?}"
    );
    assert!((r.max.x - 960.0).abs() < 0.5, "right bleeds: {r:?}");
    assert!((r.max.y - 640.0).abs() < 0.5, "bottom fills: {r:?}");
    // Grid pair: cells tile with no sliver between them.
    app.sheets[0].content = format!("# Deck\n\n---\n\n![a]({uri})\n\n![b]({uri})\n");
    app.present_sheet = Some(0);
    app.present_index = 1;
    app.present_slides_cache = None;
    app.image_decodes_this_frame = 0;
    let mut rects = render_images(&mut app);
    assert_eq!(rects.len(), 2, "two grid cells, got {rects:?}");
    rects.sort_by(|a, b| a.min.x.partial_cmp(&b.min.x).unwrap());
    assert!((rects[0].min.x - 0.0).abs() < 0.5, "left bleeds: {rects:?}");
    assert!(
        (rects[1].max.x - 960.0).abs() < 0.5,
        "right bleeds: {rects:?}"
    );
    assert!(
        (rects[1].min.x - rects[0].max.x).abs() < 0.5,
        "no sliver between cells: {rects:?}"
    );
    assert!(
        (rects[0].max.y - 640.0).abs() < 0.5,
        "cells fill height: {rects:?}"
    );
}

#[test]
fn slide_layouts_fullbleed_split_and_alternation() {
    // Lone image, no title: full-bleed.
    let slides = WritingApp::slides_from_content("---\n\n![Solo](attachment:a)\n");
    assert_eq!(slides.len(), 1);
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![SlideLayout::FullBleed]
    );
    // Image plus bullets: split, image right first, then mirrored.
    let slides = WritingApp::slides_from_content(
        "# A\n\n- one\n\n![One](attachment:a)\n\n# B\n\n![Two](attachment:b)\n\n- two\n\n# C\n\nJust text.\n",
    );
    assert_eq!(slides.len(), 3);
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![
            SlideLayout::Split { image_left: false },
            SlideLayout::Split { image_left: true },
            SlideLayout::Stacked,
        ]
    );
    // Two images plus text: split grid (title counts as the text side).
    let slides =
        WritingApp::slides_from_content("# A\n\n![One](attachment:a)\n\n![Two](attachment:b)\n");
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![SlideLayout::Split { image_left: false }]
    );
    // Two images, no text at all: full-slide grid.
    let slides =
        WritingApp::slides_from_content("---\n\n![One](attachment:a)\n\n![Two](attachment:b)\n");
    assert_eq!(WritingApp::slide_layouts(&slides), vec![SlideLayout::Grid]);
    // No image at all: stacked.
    let slides = WritingApp::slides_from_content("# A\n\nJust text.\n");
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![SlideLayout::Stacked]
    );
    // Title plus a lone image splits (title is the text side).
    let slides = WritingApp::slides_from_content("# A\n\n![One](attachment:a)\n");
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![SlideLayout::Split { image_left: false }]
    );
}

#[test]
fn slide_layouts_grid_and_split_mirroring() {
    // Three images plus text: split, alternating side preserved.
    let slides = WritingApp::slides_from_content(
        "# A\n\n- one\n\n![1](attachment:a)\n\n![2](attachment:b)\n\n![3](attachment:c)\n\n# B\n\n- two\n\n![4](attachment:d)\n\n![5](attachment:e)\n",
    );
    assert_eq!(slides.len(), 2);
    assert_eq!(
        WritingApp::slide_layouts(&slides),
        vec![
            SlideLayout::Split { image_left: false },
            SlideLayout::Split { image_left: true },
        ]
    );
    // Four text-free images: grid; five still grid (silent first-4).
    let slides = WritingApp::slides_from_content(
        "---\n\n![1](attachment:a)\n\n![2](attachment:b)\n\n![3](attachment:c)\n\n![4](attachment:d)\n",
    );
    assert_eq!(WritingApp::slide_layouts(&slides), vec![SlideLayout::Grid]);
    let slides = WritingApp::slides_from_content(
        "---\n\n![1](attachment:a)\n\n![2](attachment:b)\n\n![3](attachment:c)\n\n![4](attachment:d)\n\n![5](attachment:e)\n",
    );
    assert_eq!(WritingApp::slide_layouts(&slides), vec![SlideLayout::Grid]);
    // Grid cell geometry mirrors the on-screen grid.
    let cells = WritingApp::pptx_grid_cells(0, 0, 1000, 1000, 1);
    assert_eq!(cells, vec![(0, 0, 1000, 1000)]);
    // Two images split along the shorter side: wide areas (and ties)
    // get columns, tall areas get rows.
    let wide = WritingApp::pptx_grid_cells(0, 0, 12_192_000, 6_858_000, 2);
    assert_eq!(wide.len(), 2);
    assert!(wide[0].2 < 12_192_000, "wide area splits into columns");
    assert_eq!(wide[0].3, 6_858_000);
    assert_eq!(wide[1].0, wide[0].0 + wide[0].2 + 114_300);
    let square = WritingApp::pptx_grid_cells(0, 0, 6_858_000, 6_858_000, 2);
    assert!(square[0].2 < 6_858_000, "ties go to columns");
    let tall = WritingApp::pptx_grid_cells(0, 0, 6_096_000, 6_858_000, 2);
    assert_eq!(tall.len(), 2);
    assert_eq!(tall[0].2, 6_096_000, "tall area stacks into rows");
    assert_eq!(tall[1].1, tall[0].1 + tall[0].3 + 114_300);
    let cells = WritingApp::pptx_grid_cells(0, 0, 1000, 1000, 4);
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0].2, cells[1].2);
    assert_eq!(cells[0].3, cells[2].3);
}

#[test]
fn present_demo_backfills_once_and_respects_delete() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // sample_app predates the demo: backfill appends it exactly once.
    assert!(!app.present_demo_added);
    assert!(app.ensure_present_demo());
    assert!(app.present_demo_added);
    let count = app
        .sheets
        .iter()
        .filter(|s| WritingApp::inferred_title(&s.content) == "Write First, Present Later")
        .count();
    assert_eq!(count, 1);
    assert!(!app.ensure_present_demo());
    // Deleting it afterwards is respected: never re-added.
    app.sheets
        .retain(|s| WritingApp::inferred_title(&s.content) != "Write First, Present Later");
    assert!(!app.ensure_present_demo());
    // A hand-pasted copy is claimed, not duplicated.
    app.present_demo_added = false;
    app.sheets.push(Sheet {
        section: Section::Documents,
        id: new_sheet_id(),
        conflict_of: None,
        content: "# Write First, Present Later\n\nMy own notes.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_present_demo());
    let count = app
        .sheets
        .iter()
        .filter(|s| WritingApp::inferred_title(&s.content) == "Write First, Present Later")
        .count();
    assert_eq!(count, 1);
}

#[test]
fn present_views_render_without_panic() {
    use egui_kittest::Harness;
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\nNotes here.\n\n- point\n\n```\ncode\n```\n\n> quote\n\n![Alt](attachment:missing)\n\n## B\n\nMore.\n".to_string();
    app.present_sheet = Some(0);
    app.present_index = 0;
    app.present_notes_visible = true;
    struct PresentState {
        app: WritingApp,
        view: u8,
    }
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut PresentState| {
                let ctx = ui.ctx().clone();
                if state.view == 0 {
                    state.app.render_audience_viewport(&ctx, ui);
                } else if state.view == 1 {
                    state.app.show_presenter_console(&ctx, ui);
                } else {
                    let slides = state.app.present_slides();
                    let layouts = WritingApp::slide_layouts(&slides);
                    state
                        .app
                        .presenter_filmstrip(&ctx, ui, &slides, &layouts, state.view == 2);
                }
                // Upload any finished background decodes so image pop-in
                // does not leave a perpetual repaint request behind.
                state.app.poll_present_images(&ctx);
            },
            PresentState { app, view: 0 },
        );
    // Shell-first image loading repaints until background decodes land,
    // so step a fixed number of frames instead of waiting for settle.
    harness.run_steps(10);
    harness.state_mut().view = 1;
    harness.run_steps(10);
    // Advance to slide 2 in the console and render again.
    harness.state_mut().app.present_index = 1;
    harness.run_steps(10);
    // Style tab renders with custom header/body fonts and a preset palette.
    harness.state_mut().app.present_tab = PresentTab::Style;
    harness.state_mut().app.present_header_font = Some("No Such Font".to_string());
    harness.state_mut().app.present_body_font = Some("No Such Font".to_string());
    harness.state_mut().app.present_colors = WritingApp::present_preset_colors("Spring");
    harness.run_steps(10);
    // Both filmstrip orientations render without panic.
    harness.state_mut().view = 2;
    harness.run_steps(10);
    harness.state_mut().view = 3;
    harness.run_steps(10);
}

#[test]
fn present_toggle_steps_and_clamps() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\n## B\n\n## C\n".to_string();
    app.selected_sheets = vec![0];
    assert!(!app.present_window_open);
    app.toggle_present();
    assert!(app.present_window_open);
    assert_eq!(app.present_sheet, Some(0));
    assert_eq!(app.present_slides().len(), 3);
    app.present_step(1, 3);
    assert_eq!(app.present_index, 1);
    app.present_step(10, 3);
    assert_eq!(app.present_index, 2);
    app.present_step(-10, 3);
    assert_eq!(app.present_index, 0);
    // Elapsed timer formats mm:ss without a start and h:mm:ss after.
    assert_eq!(app.present_elapsed(61.0), "00:00");
    app.present_started_at = Some(0.0);
    assert_eq!(app.present_elapsed(61.0), "01:01");
    assert_eq!(app.present_elapsed(3661.0), "1:01:01");
    app.toggle_present();
    assert!(!app.present_window_open);
}

/// The variety decides which spelling is the odd one out, and the
/// setting round-trips by name.
/// The console's `talk:` line is read for the target and never reaches
/// a slide or the notes; the sheet itself keeps it.
#[test]
fn presentation_consumes_the_talk_line() {
    let content = "talk: 5:00\n# Opening\n\nSay this slowly.";
    let source = WritingApp::present_source(content);
    assert!(!source.to_lowercase().contains("talk:"));
    assert!(source.contains("# Opening"));
    assert!(content.contains("talk: 5:00"), "the sheet is untouched");
    assert_eq!(WritingApp::present_source("# No meta\n"), "# No meta\n");
    assert_eq!(WritingApp::parse_clock("5:00"), Some(300.0));
    assert_eq!(WritingApp::parse_clock("1:05:30"), Some(3930.0));
    assert_eq!(WritingApp::parse_clock("5"), None);
}
