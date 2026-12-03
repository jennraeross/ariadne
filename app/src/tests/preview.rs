//! Live preview tests: pagination, page geometry, and the text laid out
//! into a preview page.

use super::*;

#[test]
fn live_preview_docs_follow_selection() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Hello\n\nWorld".to_string();
    app.selected_sheets = vec![0];
    let docs = app.live_preview_docs(&[0]);
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].title, "Hello");
    assert!(!docs[0].blocks.is_empty());
    assert!(app.live_preview_docs(&[]).is_empty());
}

#[test]
fn preview_cache_key_tracks_inputs() {
    let _storage = isolate_storage();
    // Same inputs hash the same; content, style, format, and layout
    // width each change the key, so the cache rebuilds exactly when
    // the visible output could differ.
    let docs = vec![PreviewDoc {
        title: "Hello".to_string(),
        blocks: vec![Block::Para("World".to_string())],
    }];
    let base = WritingApp::preview_cache_key(ExportFormat::Pdf, "p {}", &docs, 400.0);
    assert_eq!(
        base,
        WritingApp::preview_cache_key(ExportFormat::Pdf, "p {}", &docs, 400.0)
    );
    assert_ne!(
        base,
        WritingApp::preview_cache_key(ExportFormat::Html, "p {}", &docs, 400.0)
    );
    assert_ne!(
        base,
        WritingApp::preview_cache_key(ExportFormat::Pdf, "p { color: red; }", &docs, 400.0)
    );
    assert_ne!(
        base,
        WritingApp::preview_cache_key(ExportFormat::Pdf, "p {}", &docs, 401.0)
    );
    let mut edited = docs.clone();
    edited[0].blocks.push(Block::Para("More".to_string()));
    assert_ne!(
        base,
        WritingApp::preview_cache_key(ExportFormat::Pdf, "p {}", &edited, 400.0)
    );
}

#[test]
fn preview_page_geometry_uses_format_defaults() {
    let _storage = isolate_storage();
    let plain = ExportTheme::from_css("");
    let ((w, h), m) = WritingApp::preview_page_geometry(&plain, ExportFormat::Pdf);
    assert_eq!((w, h), (595.0, 842.0));
    assert_eq!(m, [56.0, 56.0, 56.0, 56.0]);
    let ((w, h), m) = WritingApp::preview_page_geometry(&plain, ExportFormat::Docx);
    assert_eq!((w, h), (612.0, 792.0));
    assert_eq!(m, [72.0, 72.0, 72.0, 72.0]);
    // An explicit @page wins for both formats.
    let styled = ExportTheme::from_css("@page { size: letter; margin: 1in; }");
    let ((w, h), m) = WritingApp::preview_page_geometry(&styled, ExportFormat::Pdf);
    assert_eq!((w, h), (612.0, 792.0));
    assert_eq!(m, [72.0, 72.0, 72.0, 72.0]);
}

#[test]
fn paginate_splits_and_honors_breaks() {
    let _storage = isolate_storage();
    // Three 100pt blocks on a 250pt page: the third flows over.
    let pages = WritingApp::paginate(
        &[100.0, 100.0, 100.0],
        &[0.0, 0.0, 0.0],
        &[false, false, false],
        250.0,
    );
    assert_eq!(pages, vec![0, 0, 1]);
    // A forced break starts a fresh page even when there is room.
    let pages = WritingApp::paginate(&[100.0, 100.0], &[0.0, 0.0], &[false, true], 250.0);
    assert_eq!(pages, vec![0, 1]);
    // ...but never before the first block.
    let pages = WritingApp::paginate(&[100.0], &[0.0], &[true], 250.0);
    assert_eq!(pages, vec![0]);
    // An oversized block keeps its page; the next block flows over.
    let pages = WritingApp::paginate(&[400.0, 100.0], &[0.0, 0.0], &[false, false], 250.0);
    assert_eq!(pages, vec![0, 1]);
    // Gaps count against the remaining space.
    let pages = WritingApp::paginate(
        &[100.0, 100.0, 100.0],
        &[60.0, 60.0, 60.0],
        &[false, false, false],
        250.0,
    );
    assert_eq!(pages, vec![0, 1, 2]);
}

#[test]
fn preview_centered_text_lays_out_centered() {
    // Centered rows come out of egui layout centered on x=0 (right
    // rows end at 0); the paint path offsets them into the wrap width
    // using the job's halign/max_width, which are pinned here along
    // with the symmetric row rect.
    // NOTE: __run_test_* empties fonts (zero-width glyphs), so this
    // drives a real context with the embedded default fonts instead.
    let ctx = egui::Context::default();
    run_frame(&ctx, Default::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let mut el = ExportTheme::builtin().body.clone();
            el.align = ExportAlign::Center;
            let spans = WritingApp::parse_spans("Hi");
            let job = WritingApp::preview_text_job(
                &spans,
                &el,
                None,
                400.0,
                1.0,
                0.0,
                ExportFormat::Pdf,
                &egui::FontFamily::Proportional,
            );
            assert_eq!(job.wrap.max_width, 400.0);
            assert_eq!(job.halign, egui::Align::Center);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            assert!(!galley.rows.is_empty());
            let rect = galley.rows[0].rect();
            assert!(
                rect.min.x < 0.0 && rect.max.x > 0.0,
                "centered row straddles x=0, got {rect:?}",
            );
            assert!(
                (rect.min.x + rect.max.x).abs() < 1.0,
                "centered row is symmetric about x=0, got {rect:?}",
            );
        });
    });
}

#[test]
fn preview_text_job_builds_styled_sections() {
    let _storage = isolate_storage();
    // Job construction is pure (no fonts needed): sections, indents,
    // alignment, and per-format link/code styling are all pinned here.
    // Height measuring itself needs a running context, so it stays
    // untested.
    let mut el = ExportTheme::builtin().body;
    el.align = ExportAlign::Center;
    let spans =
        WritingApp::parse_spans("Hello **bold** and [link](https://example.com) plus `code`.");
    // "Hello ", "bold", " and ", link, " plus ", "code", ".".
    assert_eq!(spans.len(), 7);
    // Html: links underline in the link color, code is monospace.
    let job = WritingApp::preview_text_job(
        &spans,
        &el,
        None,
        200.0,
        1.0,
        12.0,
        ExportFormat::Html,
        &egui::FontFamily::Proportional,
    );
    assert_eq!(job.wrap.max_width, 200.0);
    assert_eq!(job.halign, egui::Align::Center);
    assert!(!job.justify);
    // 0.37 merges adjacent runs with the same format, so the count is not
    // the contract; the spans are. Check the styles by what they are.
    assert!(!job.sections.is_empty());
    assert_eq!(job.sections[0].leading_space, 12.0);
    assert!(job.sections[1..].iter().all(|s| s.leading_space == 0.0));
    assert!(
        job.sections
            .iter()
            .any(|s| s.format.underline != egui::Stroke::NONE),
        "html link section underlines"
    );
    assert!(
        job.sections
            .iter()
            .any(|s| s.format.font_id.family == egui::FontFamily::Monospace),
        "code section is monospace"
    );
    assert_eq!(
        job.text, "Hello bold and link plus code.",
        "html keeps link text verbatim"
    );
    // Pdf flattens links and inline code to plain element text.
    let job = WritingApp::preview_text_job(
        &spans,
        &el,
        None,
        200.0,
        1.0,
        0.0,
        ExportFormat::Pdf,
        &egui::FontFamily::Proportional,
    );
    // Pdf flattens every run to one format, so 0.37 merges them into a
    // single section (0.31 kept them apart).
    assert!(job
        .sections
        .iter()
        .all(|s| s.format.underline == egui::Stroke::NONE));
    assert!(
        job.sections
            .iter()
            .all(|s| s.format.font_id.family == egui::FontFamily::Proportional),
        "pdf inline code is not distinguished"
    );
    // Docx colors links without underlining and appends the URL, as the
    // export does; code stays monospace (Courier in the document).
    let job = WritingApp::preview_text_job(
        &spans,
        &el,
        None,
        200.0,
        1.0,
        0.0,
        ExportFormat::Docx,
        &egui::FontFamily::Proportional,
    );
    assert!(
        job.sections
            .iter()
            .all(|s| s.format.underline == egui::Stroke::NONE),
        "docx colours links instead of underlining them"
    );
    assert!(
        job.text.contains("link (https://example.com)"),
        "docx appends the link target, got: {}",
        job.text
    );
    assert!(
        job.sections
            .iter()
            .any(|s| s.format.font_id.family == egui::FontFamily::Monospace),
        "docx keeps code monospace"
    );
    // A blank block still occupies one row (sheet separators in Pdf).
    let job = WritingApp::preview_text_job(
        &[],
        &el,
        None,
        200.0,
        1.0,
        0.0,
        ExportFormat::Pdf,
        &egui::FontFamily::Proportional,
    );
    assert_eq!(job.text, " ");
}

#[test]
fn preview_quote_chrome_is_html_only() {
    let _storage = isolate_storage();
    // Html quotes get the border gutter and bar; paged quotes render as
    // plain indented paragraphs, like the exports do.
    let el = ExportTheme::builtin().quote;
    let ctx = egui::Context::default();
    let mut app = sample_app();
    let mut items = Vec::new();
    let mut pending = false;
    app.push_preview_text(
        &ctx,
        &mut items,
        WritingApp::parse_spans("quoted"),
        &el,
        None,
        400.0,
        1.0,
        true,
        0.0,
        &mut pending,
        ExportFormat::Html,
    );
    let (quote, indent) = match &items[0] {
        PreviewItem::Text {
            quote, indent_left, ..
        } => (*quote, *indent_left),
        _ => panic!("expected a text item"),
    };
    assert!(quote);
    assert_eq!(indent, 9.0);
    let mut items = Vec::new();
    app.push_preview_text(
        &ctx,
        &mut items,
        WritingApp::parse_spans("quoted"),
        &el,
        None,
        400.0,
        1.0,
        true,
        0.0,
        &mut pending,
        ExportFormat::Pdf,
    );
    let (quote, indent) = match &items[0] {
        PreviewItem::Text {
            quote, indent_left, ..
        } => (*quote, *indent_left),
        _ => panic!("expected a text item"),
    };
    assert!(!quote);
    assert_eq!(indent, 0.0);
}

#[test]
fn preview_font_falls_back_without_a_bound_family() {
    egui::__run_test_ctx(|ctx| {
        let mut app = sample_app();
        // No CSS family: built-in, without touching system fonts.
        let builtin = ExportTheme::builtin();
        assert_eq!(
            app.preview_font(ctx, &builtin.body),
            egui::FontFamily::Proportional
        );
        // Unknown family: falls back instead of panicking (system
        // fonts are disabled in tests, so nothing can load).
        let mut el = builtin.body.clone();
        el.family = Some("No Such Family XYZ".to_string());
        assert_eq!(app.preview_font(ctx, &el), egui::FontFamily::Proportional);
    });
    // The reported case parses as expected: Student asks for Times.
    let student = ExportTheme::from_css(crate::STUDENT_STYLE);
    assert_eq!(student.body.family.as_deref(), Some("Times New Roman"));
}

#[test]
fn preview_font_uses_system_family_once_bound() {
    // Real database (tests disable the app's own index, not fontdb
    // itself): the first installed family's regular face must resolve.
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let family = db
        .faces()
        .next()
        .and_then(|f| f.families.first().map(|(n, _)| n.clone()));
    let Some(family) = family else {
        return;
    };
    let slot = format!("Preview {family}");
    let named = egui::FontFamily::Name(slot.clone().into());
    let ctx = egui::Context::default();
    run_frame(&ctx, Default::default(), |ui| {
        let ctx = ui.ctx();
        assert!(!WritingApp::preview_family_bound(ctx, &named));
        let (bytes, index) =
            WritingApp::query_regular_face(&db, &family).expect("installed family resolves");
        WritingApp::merge_font_into_egui(ctx, &slot, bytes, index);
        // 0.37 applies a font insert within the pass, unlike 0.31 where it
        // landed on the next one.
        assert!(WritingApp::preview_family_bound(ctx, &named));
    });
    run_frame(&ctx, Default::default(), |ui| {
        let ctx = ui.ctx();
        assert!(
            WritingApp::preview_family_bound(ctx, &named),
            "queued family binds on the following pass"
        );
        // And the resolver now returns it for a matching style.
        let mut app = sample_app();
        let mut el = ExportTheme::builtin().body.clone();
        el.family = Some(family.clone());
        let got = app.preview_font(ctx, &el);
        assert!(
            matches!(got, egui::FontFamily::Name(_)),
            "bound CSS family is used for preview runs"
        );
    });
}

#[test]
fn preview_page_scale_fills_width() {
    let _storage = isolate_storage();
    // Narrow windows shrink the page; wide windows zoom in (egui text
    // stays crisp, so no 1:1 cap).
    assert!((WritingApp::preview_page_scale(300.0, 600.0) - 0.5).abs() < 1e-6);
    assert!((WritingApp::preview_page_scale(600.0, 600.0) - 1.0).abs() < 1e-6);
    assert!((WritingApp::preview_page_scale(1200.0, 600.0) - 2.0).abs() < 1e-6);
    // Absurd sizes stay bounded; degenerate page widths don't divide by zero.
    assert!((WritingApp::preview_page_scale(6000.0, 600.0) - 4.0).abs() < 1e-6);
    assert!(WritingApp::preview_page_scale(600.0, 0.0).is_finite());
}

#[test]
fn preview_image_size_matches_print_scale() {
    let _storage = isolate_storage();
    // Paged exports print at 96dpi: 1000px -> 750pt at full scale.
    assert_eq!(
        WritingApp::preview_image_size(1000, 500, 2000.0, 1.0, ExportFormat::Pdf),
        (750.0, 375.0)
    );
    // ...scaled to the preview and capped at the content width.
    let (w, h) = WritingApp::preview_image_size(1000, 500, 400.0, 1.0, ExportFormat::Pdf);
    assert_eq!(w, 400.0);
    assert!((h - 200.0).abs() < 0.01, "height keeps aspect, got {h}");
    // Html shows pixels 1:1, still capped at the content.
    assert_eq!(
        WritingApp::preview_image_size(100, 50, 400.0, 1.0, ExportFormat::Html),
        (100.0, 50.0)
    );
    assert_eq!(
        WritingApp::preview_image_size(1000, 500, 400.0, 1.0, ExportFormat::Html),
        (400.0, 200.0)
    );
}
