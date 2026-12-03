//! Export tests.

use super::*;

#[test]
fn pdf_embedded_font_uses_attached_family() {
    let _storage = isolate_storage();
    let Some(path) = test_font_file() else {
        return;
    };
    let path = path.to_string_lossy().to_string();
    let Some((family, _)) = WritingApp::probe_font_file(&path) else {
        return;
    };
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\nBody text.\n".to_string();
    app.export_css = format!("body {{ font-family: {family}; }}\n");
    app.attached_fonts = vec![path];
    let (pdf, warnings) = app.export_pdf_bytes(&[0]);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("FontFile2"), "expected an embedded subset");
    assert!(
        !text.contains("/BaseFont /Helvetica"),
        "krilla output has no base-14 fonts"
    );
}

#[test]
fn pdf_missing_attached_font_falls_back_with_warning() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.attached_fonts = vec!["/nonexistent/font.ttf".to_string()];
    let (pdf, warnings) = app.export_pdf_bytes(&[0]);
    assert!(!warnings.is_empty());
    assert!(warnings.iter().any(|w| w.contains("font.ttf")));
    // Legacy writer: base-14 output with a valid xref table.
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/F2 18 Tf"));
    assert!(!text.contains("FontFile2"));
    assert!(check_pdf_xref(&pdf));
}

#[test]
fn indents_and_breaks_reach_all_formats() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\nFirst para wraps onto a second line because it keeps going and going and going.\n\nSecond para.\n".to_string();
    app.export_css =
        "p { text-indent: 36pt; margin-left: 72pt; }\nh2 { break-before: always; }\n".to_string();
    let idxs = vec![0];
    let (pdf, warnings) = app.export_pdf_bytes(&idxs);
    assert!(warnings.is_empty());
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    // 56pt page margin + 72pt block indent + 36pt first-line indent.
    assert!(text.contains("1 0 0 1 164.0"), "first lines indented");
    assert!(
        text.contains("1 0 0 1 128.0"),
        "wrapped line block-indented"
    );
    let docx = app.export_docx_bytes(&idxs);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let doc = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let _doc_text = String::from_utf8_lossy(&doc);
    let styles = entries
        .iter()
        .find(|(n, _)| n == "word/styles.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("styles part");
    assert!(
        styles.contains("<w:ind") && styles.contains("left=\"1440\""),
        "indent reaches docx"
    );
    assert!(
        styles.contains("firstLine=\"720\""),
        "first-line indent reaches docx"
    );
    let rtf = app.export_rtf(&idxs);
    assert!(rtf.contains("\\li1440 \\fi720 "));
    // Unstyled output carries no indent or break words at all.
    let mut plain = sample_app();
    let rtf = plain.export_rtf(&[0]);
    assert!(!rtf.contains("\\li") && !rtf.contains("\\fi") && !rtf.contains("\\pagebb"));
    assert!(!rtf.contains("\\ri"));
    let docx = plain.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let found = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let doc_text = String::from_utf8_lossy(&found);
    assert!(!doc_text.contains("<w:ind"));
    assert!(!doc_text.contains("pageBreakBefore"));
    // Page breaks: h2 forces a second page, colophon stays with it.
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\n## Part Two\n\nBody.\n".to_string();
    app.export_css = "h2 { break-before: always; }\n".to_string();
    let (pdf, _) = app.export_pdf_bytes(&[0]);
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page ").count(), 2);
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let found = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let doc_text = String::from_utf8_lossy(&found);
    assert!(
        doc_text.contains("w:val=\"Heading2\""),
        "the h2 paragraph is styled"
    );
    // Word keeps the break on the style: every Heading 2 starts a page,
    // which is what `h2 { break-before: always }` means.
    let styles = entries
        .iter()
        .find(|(n, _)| n == "word/styles.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("styles part");
    assert!(
        styles.contains("<w:pageBreakBefore/>"),
        "the break reaches the h2 style"
    );
    let rtf = app.export_rtf(&[0]);
    assert!(rtf.contains("\\pagebb "));
}

#[test]
fn page_size_and_margins_parse() {
    let _storage = isolate_storage();
    // Named sizes, orientation, explicit lengths, unit conversion.
    let t = ExportTheme::from_css("@page { size: A4 landscape; margin: 2cm; }");
    let (w, h) = t.page_dims();
    assert!((w - 841.89).abs() < 0.01 && (h - 595.28).abs() < 0.01);
    assert!((t.page_margin(0).unwrap() - 56.6929).abs() < 0.01);
    assert!((t.page_margin(1).unwrap() - 56.6929).abs() < 0.01);
    let t = ExportTheme::from_css("@page { size: 8.5in 11in; margin: 1in 2cm 3cm 4mm; }");
    assert_eq!(t.page_dims(), (612.0, 792.0));
    assert_eq!(t.page_margin(0), Some(72.0));
    assert!((t.page_margin(1).unwrap() - 56.6929).abs() < 0.01);
    assert!((t.page_margin(2).unwrap() - 85.0395).abs() < 0.01);
    assert!((t.page_margin(3).unwrap() - 11.33866).abs() < 0.01);
    // Longhands override the shorthand; portrait is a no-op swap.
    let t =
        ExportTheme::from_css("@page { margin: 1in; margin-top: 12pt; size: letter portrait; }");
    assert_eq!(t.page_margin(0), Some(12.0));
    assert_eq!(t.page_margin(1), Some(72.0));
    assert_eq!(t.page_dims(), (612.0, 792.0));
    // Junk is ignored: unknown sizes, relative units, named pages.
    let t = ExportTheme::from_css("@page :first { margin-top: 5cm; }");
    assert!(t.page.is_none());
    let t = ExportTheme::from_css("@page { size: huge; margin: 10%; }");
    assert!(t.page.as_ref().and_then(|p| p.size).is_none());
    assert_eq!(t.page_margin(0), None);
    // No @page at all: built-in A4 geometry.
    let t = ExportTheme::from_css("p { color: red; }");
    assert_eq!(t.page_dims(), (595.0, 842.0));
    assert_eq!(t.page_margin(0), None);
}

/// Layout measures real advances when a face resolved: three narrow
/// glyphs must not be guessed as half an em each.
#[test]
fn pdf_layout_breaks_on_measured_advances() {
    use crate::{PdfBlock, PdfFontWidths, PdfMetrics};
    use std::collections::HashMap;
    let widths = HashMap::from([('i', 0.25f32)]);
    let metrics = PdfMetrics {
        fonts: HashMap::from([(
            ("test".to_string(), false, false),
            PdfFontWidths {
                widths,
                missing: 0.5,
            },
        )]),
    };
    // "iii iii" is 0.25×3 + 0.5 + 0.25×3 = 2.0 em = 20 pt at 10 pt.
    assert_eq!(
        metrics.width("iii iii", 10.0, Some("Test"), false, false),
        Some(20.0)
    );
    let item = PdfBlock::Text((
        "iii iii".to_string(),
        10.0,
        false,
        None,
        ExportAlign::Left,
        1.2,
        0.0,
        Some("Test".to_string()),
        PdfFamily::Serif,
        0.0,
        0.0,
        0.0,
        false,
        false,
    ));
    // 28 pt of usable width fits the 20 pt line; the old 0.5-em guess
    // called it 35 pt and wrapped.
    let pages = WritingApp::layout_pdf_pages(
        vec![item],
        (48.0, 200.0),
        [10.0; 4],
        Some(&metrics),
        craft_text::hyphen::Lang::English,
    );
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].len(), 1, "one measured line, not two guesses");
}

/// A word that does not fit is broken at a hyphenation point instead of
/// moving whole to the next line.
#[test]
fn pdf_layout_hyphenates_a_long_word() {
    use crate::{PdfBlock, PdfFontWidths, PdfMetrics, PdfPlaced};
    use std::collections::HashMap;
    let metrics = PdfMetrics {
        fonts: HashMap::from([(
            ("test".to_string(), false, false),
            PdfFontWidths {
                widths: HashMap::new(),
                missing: 0.5,
            },
        )]),
    };
    let item = PdfBlock::Text((
        "x hyphenation".to_string(),
        10.0,
        false,
        None,
        ExportAlign::Left,
        1.2,
        0.0,
        Some("Test".to_string()),
        PdfFamily::Serif,
        0.0,
        0.0,
        0.0,
        false,
        false,
    ));
    // 30 pt fits six half-em characters: "x hy-" (5) but not
    // "x hyphen-" (9).
    let pages = WritingApp::layout_pdf_pages(
        vec![item],
        (50.0, 200.0),
        [10.0; 4],
        Some(&metrics),
        craft_text::hyphen::Lang::English,
    );
    let first = pages[0]
        .iter()
        .find_map(|p| match p {
            PdfPlaced::Text(t) => Some(t.0.clone()),
            PdfPlaced::Image(_) => None,
        })
        .expect("a line");
    assert!(
        first.ends_with('-'),
        "broken word keeps its hyphen: {first:?}"
    );
}

/// In a justified paragraph every line but the last keeps Justify (the
/// renderer stretches those); the last is marked Left so it sits flush.
#[test]
fn pdf_justify_marks_only_the_last_line_left() {
    use crate::{PdfBlock, PdfLine, PdfPlaced};
    let text = "one two three four five six seven eight nine ten".to_string();
    let item = PdfBlock::Text((
        text,
        10.0,
        false,
        None,
        ExportAlign::Justify,
        1.2,
        0.0,
        None,
        PdfFamily::Serif,
        0.0,
        0.0,
        0.0,
        false,
        false,
    ));
    let pages = WritingApp::layout_pdf_pages(
        vec![item],
        (120.0, 400.0),
        [10.0; 4],
        None,
        craft_text::hyphen::Lang::English,
    );
    let lines: Vec<&PdfLine> = pages[0]
        .iter()
        .filter_map(|p| match p {
            PdfPlaced::Text(t) => Some(t),
            PdfPlaced::Image(_) => None,
        })
        .collect();
    assert!(lines.len() > 1, "the text must wrap");
    for line in &lines[..lines.len() - 1] {
        assert_eq!(line.4, ExportAlign::Justify, "body lines stay justified");
    }
    assert_eq!(
        lines.last().expect("a line").4,
        ExportAlign::Left,
        "the last line is flush left"
    );
}

#[test]
fn page_geometry_reaches_pdf_docx_rtf() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_css = "@page { size: letter; margin: 72pt; }\n".to_string();
    let idxs = vec![0];
    let (pdf, warnings) = app.export_pdf_bytes(&idxs);
    assert!(warnings.is_empty());
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 612 792]"), "letter page");
    assert!(
        text.contains("1 0 0 1 72.0"),
        "1in left margin positions text at x=72"
    );
    let docx = app.export_docx_bytes(&idxs);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let doc = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let doc_text = String::from_utf8_lossy(&doc);
    assert!(doc_text.contains("<w:pgSz") && doc_text.contains("w:w=\"12240\""));
    assert!(doc_text.contains("<w:pgMar"));
    for side in ["top", "right", "bottom", "left"] {
        assert!(
            doc_text.contains(&format!("{side}=\"1440\"")),
            "{side} margin reaches docx"
        );
    }
    let rtf = app.export_rtf(&idxs);
    assert!(rtf.contains("\\paperw12240 \\paperh15840"));
    assert!(rtf.contains("\\margt1440 \\margr1440 \\margb1440 \\margl1440 "));
    // And without @page, the RTF has no paper words and the DOCX keeps
    // its historic Letter/1in section properties.
    let mut plain = sample_app();
    let rtf = plain.export_rtf(&[0]);
    assert!(!rtf.contains("\\paperw"));
    let docx = plain.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let found = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let doc_text = String::from_utf8_lossy(&found);
    assert!(doc_text.contains("<w:pgSz w:w=\"12240\" w:h=\"15840\"/>"));
}

#[test]
fn pdf_embeds_attached_image_with_font() {
    let _storage = isolate_storage();
    let Some(path) = test_font_file() else {
        return;
    };
    let path = path.to_string_lossy().to_string();
    let Some((family, _)) = WritingApp::probe_font_file(&path) else {
        return;
    };
    let mut app = sample_app();
    app.attached_fonts = vec![path];
    app.export_css = format!("body {{ font-family: {family}; }}\n");
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!("# A\n\nBody text.\n\n![Red](attachment:{id})\n");
    let (pdf, warnings) = app.export_pdf_bytes(&[0]);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("FontFile2"), "fonts still embedded");
    assert!(text.contains("/Subtype/Image"), "image XObject embedded");
}

#[test]
fn pdf_missing_image_warns_and_placeholders() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\n![Gone](attachment:missing)\n".to_string();
    let (pdf, warnings) = app.export_pdf_bytes(&[0]);
    assert!(warnings.iter().any(|w| w.contains("attachment:missing")));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("image: Gone"));
    assert!(!text.contains("FontFile2"));
    assert!(check_pdf_xref(&pdf));
}

#[test]
fn rtf_embeds_image_as_pict() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!("# A\n\n![Red](attachment:{id})\n");
    let rtf = app.export_rtf(&[0]);
    assert!(rtf.contains("\\pngblip"), "PNG stored as pict");
    assert!(rtf.contains("\\picw8\\pich6"), "native dimensions kept");
    // Unstyled image-free output has no pict at all.
    let plain = sample_app();
    assert!(!plain.export_rtf(&[0]).contains("\\pict"));
}

#[test]
fn rtf_transcodes_gif_to_png() {
    let _storage = isolate_storage();
    // A real GIF, encoded in-memory.
    let mut img = image::RgbImage::new(4, 4);
    for p in img.pixels_mut() {
        *p = image::Rgb([10, 20, 30]);
    }
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut buf, image::ImageFormat::Gif)
        .unwrap();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &buf.into_inner(), "anim", "gif");
    app.sheets[0].content = format!("# A\n\n![Anim](attachment:{id})\n");
    let rtf = app.export_rtf(&[0]);
    assert!(rtf.contains("\\pngblip"), "gif transcoded to png");
    assert!(!rtf.contains("\\gifblip"));
}

#[test]
fn epub_embeds_image_with_manifest() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!("# A\n\n![Red](attachment:{id})\n");
    let epub = app.export_epub_bytes(&[0]);
    let entries = parse_zip_deflate(&epub).expect("valid epub");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"OEBPS/images/img0.png"));
    let opf = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/content.opf")
        .map(|(_, d)| d.clone())
        .unwrap();
    let opf_text = String::from_utf8_lossy(&opf);
    assert!(opf_text.contains("images/img0.png"));
    assert!(opf_text.contains("image/png"));
    let chapter = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/chapter0.xhtml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let chapter_text = String::from_utf8_lossy(&chapter);
    assert!(chapter_text.contains("<img src=\"images/img0.png\""));
}

#[test]
fn html_embeds_image_as_data_uri() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!("# A\n\n![Red](attachment:{id})\n");
    let html = app.export_html(&[0]);
    assert!(html.contains("<img src=\"data:image/png;base64,"));
    assert!(html.contains("alt=\"Red\""));
    // Remote images stay remote so pages keep working offline-first.
    let mut remote = sample_app();
    remote.sheets[0].content = "# A\n\n![R](https://example.com/a.png)\n".to_string();
    let html = remote.export_html(&[0]);
    assert!(html.contains("src=\"https://example.com/a.png\""));
}

#[test]
fn export_format_persists_across_save_load() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_format = ExportFormat::Epub;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.export_format, ExportFormat::Epub);
}

#[test]
fn export_blocks_skips_title_duplicate_heading() {
    let _storage = isolate_storage();
    // Leading H1 matching the inferred title is already emitted as the
    // sheet title by every exporter, so it is dropped here.
    let blocks = WritingApp::export_blocks("# Hello\n\nWorld");
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], Block::Para(t) if t == "World"));
    // Formatting-insensitive: `# **Hi**` still matches title "Hi".
    let blocks = WritingApp::export_blocks("# **Hi**\n\nBody");
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], Block::Para(t) if t == "Body"));
    // Only the first block goes: a repeated H1 later is real content.
    let blocks = WritingApp::export_blocks("# Same\n\n# Same");
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], Block::Heading(1, t) if t == "Same"));
    // H2-first and title-less sheets are untouched.
    let blocks = WritingApp::export_blocks("## Sub\n\nText");
    assert!(matches!(&blocks[0], Block::Heading(2, _)));
    let blocks = WritingApp::export_blocks("Just text");
    assert!(matches!(&blocks[0], Block::Para(_)));
    // Truncated titles keep the full heading rather than losing text.
    let long = format!("# {}", "x".repeat(70));
    let blocks = WritingApp::export_blocks(&long);
    assert!(matches!(&blocks[0], Block::Heading(1, _)));
}

#[test]
fn exports_emit_sheet_title_once() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Hello\n\nWorld".to_string();
    let html = app.export_html(&[0]);
    assert_eq!(html.matches("Hello</h1>").count(), 1);
    assert!(html.contains("World"));
    let rtf = app.export_rtf(&[0]);
    assert_eq!(rtf.matches("Hello").count(), 1);
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let doc = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let doc_text = String::from_utf8_lossy(&doc);
    assert_eq!(doc_text.matches(">Hello</w:t>").count(), 1);
    assert!(doc_text.contains("World"));
    let epub = app.export_epub_bytes(&[0]);
    let entries = parse_zip_deflate(&epub).expect("valid epub");
    let chapter = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/chapter0.xhtml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let chapter_text = String::from_utf8_lossy(&chapter);
    assert_eq!(chapter_text.matches("Hello</h1>").count(), 1);
    // The live preview model agrees: no leftover title heading.
    let docs = app.live_preview_docs(&[0]);
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].title, "Hello");
    assert!(docs[0]
        .blocks
        .iter()
        .all(|b| !matches!(b, Block::Heading(1, _))));
}

#[test]
fn export_font_family_parses_and_maps() {
    let _storage = isolate_storage();
    // First family wins; quotes are stripped; junk keywords are ignored.
    let t = ExportTheme::from_css("p { font-family: \"Helvetica Neue\", Arial, sans-serif; }");
    assert_eq!(t.body.family.as_deref(), Some("Helvetica Neue"));
    let t = ExportTheme::from_css("p { font-family: 'Courier New', monospace; }");
    assert_eq!(t.body.family.as_deref(), Some("Courier New"));
    let t = ExportTheme::from_css("p { font-family: inherit; }");
    assert_eq!(t.body.family, None);
    // PDF mapping to the closest built-in font.
    assert_eq!(pdf_family_for("Georgia"), PdfFamily::Serif);
    assert_eq!(pdf_family_for("Times New Roman"), PdfFamily::Serif);
    assert_eq!(pdf_family_for("sans-serif"), PdfFamily::Sans);
    assert_eq!(pdf_family_for("Arial"), PdfFamily::Sans);
    assert_eq!(pdf_family_for("Menlo"), PdfFamily::Mono);
    assert_eq!(pdf_family_for("Zapf Chancery"), PdfFamily::Sans);
    // Code stays monospace unless the CSS says otherwise.
    assert_eq!(ExportTheme::builtin().code.pdf_family(), PdfFamily::Mono);
    let t = ExportTheme::from_css("pre { font-family: Arial; }");
    assert_eq!(t.code.pdf_family(), PdfFamily::Sans);
}

#[test]
fn export_font_family_reaches_all_formats() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\nBody text.\n\n```\ncode line\n```\n".to_string();
    app.export_css =
        "body { font-family: Georgia, serif; }\npre { font-family: Consolas, monospace; }\n"
            .to_string();
    let idxs = vec![0];
    let docx = app.export_docx_bytes(&idxs);
    let entries = parse_zip_deflate(&docx).expect("docx stays valid");
    let doc = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d.clone())
        .unwrap();
    let _doc_text = String::from_utf8_lossy(&doc);
    let styles = entries
        .iter()
        .find(|(n, _)| n == "word/styles.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("styles part");
    assert!(styles.contains("Georgia") && styles.contains("<w:rFonts"));
    assert!(styles.contains("Consolas"), "code font reaches the styles");
    let rtf = app.export_rtf(&idxs);
    assert!(rtf.contains("{\\f2 Georgia;}"));
    assert!(rtf.contains("{\\f3 Consolas;}"));
    assert!(rtf.contains("\\f2 "));
    let (pdf, warnings) = app.export_pdf_bytes(&idxs);
    assert!(warnings.is_empty());
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    // Body and title in Times (F3/F4), code in Courier (F5).
    assert!(text.contains("/F3 11 Tf"), "body uses Times");
    assert!(text.contains("/F4 18 Tf"), "title inherits serif + bold");
    assert!(text.contains("/F5 10 Tf"), "code uses Courier");
    // Without a style, streams only ever use Helvetica (F1/F2).
    let mut plain = sample_app();
    plain.sheets[0].content = "# A\n\nBody text.\n".to_string();
    let (pdf, _) = plain.export_pdf_bytes(&[0]);
    let mut used = std::collections::BTreeSet::new();
    for line in String::from_utf8_lossy(&pdf).lines() {
        if line.contains(" Tf ") {
            used.insert(line.split_whitespace().next().unwrap_or("").to_string());
        }
    }
    assert_eq!(
        used,
        ["/F1".to_string(), "/F2".to_string()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
    );
}

/// ODT is a real OpenDocument package: the mimetype every reader looks
/// for first, heading paragraphs, and tables.
#[test]
fn odt_export_is_a_package_with_headings_and_tables() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# Book\n\n## Part\n\n| Name | Qty |\n| --- | ---: |\n| A | 2 |\n".to_string();
    let odt = app.export_odt_bytes(&[0]);
    assert_eq!(&odt[0..2], b"PK");
    let entries = parse_zip_deflate(&odt).expect("valid odt");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"mimetype"), "mimetype first or present");
    assert!(names.contains(&"content.xml"), "document body");
    let part = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| String::from_utf8_lossy(d).to_string())
            .unwrap_or_default()
    };
    assert_eq!(
        part("mimetype").trim(),
        "application/vnd.oasis.opendocument.text"
    );
    let content = part("content.xml");
    assert!(content.contains("<text:h"), "the heading is a heading");
    assert!(content.contains("Part"), "heading text");
    assert!(content.contains("<table:table"), "the table is a table");
    assert!(content.contains("Name") && content.contains("Qty"));
}

/// LaTeX from the same document model: an article with the title,
/// sectioning, a table, links and the equation.
#[test]
fn latex_export_has_sections_tables_and_links() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Book\n\n## Part\n\nA **bold** paragraph with [link](https://example.com).\n\n| Name | Qty |\n| --- | ---: |\n| A | 2 |\n\n$$E = mc^2$$\n".to_string();
    let tex = app.export_latex(&[0]);
    assert!(tex.contains("\\documentclass{article}"), "an article");
    assert!(tex.contains("\\title{Book}"), "the sheet title");
    assert!(
        tex.contains("\\subsection*{Part}"),
        "heading 2 is a subsection: {tex}"
    );
    assert!(tex.contains("\\textbf{bold}"), "bold text");
    assert!(
        tex.contains("\\href{https://example.com}"),
        "the link is a hyperlink"
    );
    assert!(tex.contains("\\begin{tabular}"), "the table");
    assert!(tex.contains("\\["), "the equation");
}

#[test]
fn export_builders_produce_output() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let idxs = vec![0, 1];
    let md = app.export_markdown(&idxs);
    assert!(md.contains("# A") && md.contains("# B"));
    assert!(md.contains("---"));
    let html = app.export_html(&idxs);
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("<h1") && html.contains("</h1>"));
    assert!(html.contains("sheet-title"));
    let rtf = app.export_rtf(&idxs);
    assert!(rtf.starts_with("{\\rtf1"));
    assert!(rtf.ends_with('}'));
    assert!(rtf.contains("\\b"));
    let (pdf, warnings) = app.export_pdf_bytes(&idxs);
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
    assert!(check_pdf_xref(&pdf), "PDF xref offsets must be valid");
    assert!(warnings.is_empty());
    let docx = app.export_docx_bytes(&idxs);
    assert_eq!(&docx[0..2], b"PK");
    let entries = parse_zip_deflate(&docx).expect("docx must be a valid stored zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    for required in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/styles.xml",
    ] {
        assert!(names.contains(&required), "package has {required}");
    }
    let doc = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| d)
        .unwrap();
    let doc_text = String::from_utf8_lossy(doc);
    assert!(doc_text.contains("<w:body>") && doc_text.ends_with("</w:document>"));
    let epub = app.export_epub_bytes(&idxs);
    assert_eq!(&epub[0..2], b"PK");
    let entries = parse_zip_deflate(&epub).expect("epub must be a valid stored zip");
    // ePub requires the mimetype entry first, stored uncompressed.
    assert_eq!(entries[0].0, "mimetype");
    assert_eq!(entries[0].1, b"application/epub+zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"META-INF/container.xml"));
    assert!(names.contains(&"OEBPS/content.opf"));
    assert!(names.contains(&"OEBPS/toc.ncx"));
    assert!(names.contains(&"OEBPS/chapter0.xhtml"));
    assert!(names.contains(&"OEBPS/chapter1.xhtml"));
}

/// Not part of the gate: the suite runs without system fonts, so this
/// checks the embedding path (and writes a PDF to look at) only when run
/// by hand: `cargo test pdf_with_system_fonts -- --ignored`.
#[test]
#[ignore]
fn pdf_with_system_fonts() {
    let _storage = isolate_storage();
    std::env::remove_var("ARIADNE_NO_SYSTEM_FONTS");
    let mut app = sample_app();
    // Load the system fonts synchronously: a background scan would
    // still be running and the exporter would keep the legacy path.
    app.font_db = None;
    app.font_db_rx = None;
    app.export_css = crate::PAPERBACK_STYLE.to_string();
    app.sheets[0].content = format!(
        "# Justified\n\n{}\n",
        "The quick brown fox jumps over the lazy dog, and the paragraph keeps \
         going so that several full lines have to be broken and justified across \
         the measure. Typography rewards patience: a line with narrow letters \
         needs different breaks from one with wide capitals, and only measured \
         advances can tell the difference."
    );
    let (pdf, warnings) = app.export_pdf_bytes(&[0]);
    assert!(warnings.is_empty(), "{warnings:?}");
    let path = std::env::temp_dir().join("ariadne-pdf-fonts.pdf");
    std::fs::write(&path, &pdf).expect("write pdf");
    assert!(pdf.len() > 5_000, "embedded fonts make a real PDF");
    eprintln!(
        "pdf: {} ({} bytes, {warnings:?})",
        path.display(),
        pdf.len()
    );
}

/// The corpus gate for the switch: both writers must keep the same words,
/// so flipping the flag cannot lose content. Links are the intended
/// Writes a showcase of every block kind through the craft-docx path, for
/// opening in Word by hand: `cargo test write_docx_showcase -- --ignored`.
#[test]
#[ignore]
fn write_docx_showcase() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!(
        "# Ariadne DOCX showcase\n\n\
         ## Typography\n\n\
         A paragraph with **bold**, *italic*, `inline code` and a [link](https://example.com).\n\n\
         ### A third-level heading\n\n\
         > A quotation that should sit in the Quote style.\n\n\
         - first bullet\n- second bullet\n- third bullet\n\n\
         1. first numbered\n2. second numbered\n\n\
         - [x] a finished task\n- [ ] an open task\n\n\
         ```\nfn main() {{\n    println!(\"code block\");\n}}\n```\n\n\
         ---\n\n\
         $$E = mc^2$$\n\n\
         | Left | Centre | Right |\n| :--- | :---: | ---: |\n| one | two | three |\n| four | five | six |\n\n\
         ![A red square](attachment:{id})\n"
    );
    let dir = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    // One file per stylesheet, so the same content can be compared in Word.
    let styles: [(&str, &str); 5] = [
        ("builtin", ""),
        ("manuscript", crate::MANUSCRIPT_STYLE),
        ("paperback", crate::PAPERBACK_STYLE),
        ("professional", PROFESSIONAL_STYLE),
        ("student", crate::STUDENT_STYLE),
    ];
    for (name, css) in styles {
        app.export_css = css.to_string();
        let bytes = app.export_docx_bytes(&[0]);
        let path = dir.join(format!("ariadne-craft-{name}.docx"));
        std::fs::write(&path, &bytes).expect("showcase writes");
        eprintln!("showcase: {} ({} bytes)", path.display(), bytes.len());
        let epub = app.export_epub_bytes(&[0]);
        let epub_path = dir.join(format!("ariadne-craft-{name}.epub"));
        std::fs::write(&epub_path, &epub).expect("showcase epub writes");
        let (pdf, _) = app.export_pdf_bytes(&[0]);
        let pdf_path = dir.join(format!("ariadne-craft-{name}.pdf"));
        std::fs::write(&pdf_path, &pdf).expect("showcase pdf writes");
    }
}

#[test]
fn craft_docx_opens_on_the_title_without_a_break() {
    // The Manuscript and Paperback stylesheets set `h1 { break-before:
    // always }`; applied to the first paragraph that is a blank page in
    // front of the document. The title must open it instead.
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_css = crate::MANUSCRIPT_STYLE.to_string();
    app.sheets[0].content = "# A heading\n\n## Section".to_string();
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("document part");
    assert_eq!(document.matches("pageBreakBefore").count(), 0);
    let body = document.split("<w:body>").nth(1).unwrap_or_default();
    assert!(
        body.trim_start()
            .starts_with("<w:p><w:pPr><w:pStyle w:val=\"Title\"/>"),
        "the body opens on the title, got: {}",
        &body[..body.len().min(160)]
    );
}

#[test]
fn craft_docx_embeds_an_attached_image() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = attach_test_image(&mut app, &test_png_bytes(), "red", "png");
    app.sheets[0].content = format!("# A heading\n\n![Red](attachment:{id})");
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(
        names.iter().any(|n| n.starts_with("word/media/")),
        "image stored in the package, got: {names:?}"
    );
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("document part");
    assert!(document.contains("<w:drawing>"), "picture drawn");
    assert!(document.contains("Red"), "alt text kept");
}

#[test]
fn craft_docx_table_is_a_real_table() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# A heading\n\n| Left | Right |\n| :--- | ---: |\n| one | two |".to_string();
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("document part");
    assert!(document.contains("<w:tbl>"), "table element written");
    assert!(document.contains("Left") && document.contains("Right"));
    assert!(document.contains("one") && document.contains("two"));
}

/// A task item is a Word content control with a check-box state, not
/// just a glyph: clicking it in Word flips the stored state.
#[test]
fn craft_docx_task_is_a_real_check_box() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Tasks\n\n- [x] Done\n- [ ] Open".to_string();
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap_or_default();
    assert!(
        document.contains("<w:sdt>"),
        "content control in the paragraph"
    );
    assert!(document.contains("<w14:checkbox>"), "Word check box");
    assert!(
        document.contains("w14:checked w14:val=\"1\""),
        "the done task is checked"
    );
    assert!(
        document.contains("w14:checked w14:val=\"0\""),
        "the open task is unchecked"
    );
    assert!(
        document.contains("\\u{2612}") || document.contains('\u{2612}'),
        "the state glyph stays as visible content"
    );
}

#[test]
fn craft_docx_carries_styles_and_inline_markup() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# A heading\n\n## Section\n\nA **bold** and *italic* [link](https://example.com).\n\n> quoted"
            .to_string();
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let part = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| String::from_utf8_lossy(d).to_string())
            .unwrap_or_default()
    };
    let document = part("word/document.xml");
    // The stylesheet became named styles, and the markup became runs.
    assert!(document.contains("Heading2"), "heading style applied");
    assert!(document.contains("<w:b"), "bold run");
    assert!(document.contains("<w:i"), "italic run");
    assert!(
        document.contains("hyperlink") || document.contains("r:id"),
        "link is a hyperlink"
    );
    let styles = part("word/styles.xml");
    assert!(styles.contains("Quote"), "quote style defined");
    assert!(styles.contains("Title"), "title style defined");
}

#[test]
fn equations_keep_their_latex_for_word_and_mathml() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let content = "$$\\frac{a}{b}$$";
    let blocks = app.content_blocks(content);
    assert!(
        matches!(&blocks[0], Block::Math { text, latex }
            if text == "a/b" && latex.as_deref() == Some("\\frac{a}{b}")),
        "parse keeps both the readable form and the LaTeX"
    );

    app.sheets[0].content = format!("# Math\n\n{content}");
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap_or_default();
    assert!(document.contains("<m:oMath"), "Word equation object");
    assert!(
        document.contains("<m:f>") && document.contains("<m:num>"),
        "the fraction is a structure, not the linear text 'a/b'"
    );

    let html = app.export_html(&[0]);
    assert!(html.contains("<math"), "MathML in the HTML export");
    assert!(html.contains("display=\"block\""), "as a display equation");

    let epub = app.export_epub_bytes(&[0]);
    let epub_entries = parse_zip_deflate(&epub).expect("valid epub");
    let chapter = epub_entries
        .iter()
        .find(|(n, _)| n.starts_with("OEBPS/chapter") && n.ends_with(".xhtml"))
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap_or_default();
    assert!(chapter.contains("<math"), "MathML in the EPUB chapter");
}

/// An equation with no LaTeX (plain text, e.g. one an importer could not
/// structure) still renders as readable text rather than breaking.
#[test]
fn equation_without_latex_falls_back_to_text() {
    let _storage = isolate_storage();
    let app = sample_app();
    let blocks = vec![Block::Math {
        text: "x + 1".to_string(),
        latex: None,
    }];
    let mut images = crate::ImageStore::default();
    let html = app.blocks_html_fragment(&blocks, &mut images, false);
    assert!(html.contains("x + 1"), "readable equation text");
    assert!(!html.contains("<math"), "no MathML without a tree");
}

#[test]
fn tables_reach_html_docx_rtf_and_preview_text() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Table\n\n| Name | Qty |\n| --- | ---: |\n| A | 2 |\n".to_string();
    let blocks = WritingApp::parse_blocks(&app.sheets[0].content);
    let mut images = crate::ImageStore::default();
    let html = app.blocks_html_fragment(&blocks, &mut images, false);
    assert!(html.contains("<table>"));
    assert!(html.contains("<th style=\"text-align:left\">Name</th>"));
    assert!(html.contains("<td style=\"text-align:right\">2</td>"));

    let rtf = app.export_rtf(&[0]);
    assert!(rtf.contains("| Name | Qty |"));
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("document part");
    assert!(document.contains("<w:tbl>"), "table reaches docx");
    let rows = WritingApp::table_text_rows(
        &["Name".to_string(), "Qty".to_string()],
        &[vec!["A".to_string(), "2".to_string()]],
        &[ExportAlign::Left, ExportAlign::Right],
    );
    assert!(rows[0].contains("Name"));
    assert!(rows.last().unwrap().contains('2'));
    let markdown = app.export_markdown(&[0]);
    assert!(markdown.contains("| Name | Qty |"));
}

#[test]
/// PNG/JPEG/GIF are kept byte for byte; a format only craft-image-codecs
/// reads is transcoded to PNG so preview and every exporter handle it.
/// Smart quotes apply to exports only, and never inside code or a link
/// destination.
#[test]
fn smart_quotes_follow_export_rules() {
    let style = craft_text::quotes::QuoteStyle::ENGLISH;
    let quoted = WritingApp::smart_quote_text("He said \"hello\" and 'bye', don't stop.", style);
    assert_eq!(
        quoted,
        "He said \u{201C}hello\u{201D} and \u{2018}bye\u{2019}, don\u{2019}t stop."
    );
    let guarded = WritingApp::smart_quote_text(
        "A `code \"span\"` and [a link](https://example.com/?q=\"x\").",
        style,
    );
    assert!(
        guarded.contains("`code \"span\"`"),
        "inline code is untouched: {guarded}"
    );
    assert!(
        guarded.contains("?q=\"x\""),
        "a link destination is untouched: {guarded}"
    );
}

#[test]
fn smart_quotes_reach_exports_but_not_markdown() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_language = "en".to_string();
    app.sheets[0].content = "# Quotes\n\nHe said \"hello\".\n".to_string();

    app.smart_quotes = false;
    let plain = app.export_html(&[0]);
    assert!(plain.contains("hello"));
    assert!(
        !plain.contains('\u{201C}'),
        "straight quotes stay straight when the setting is off"
    );

    app.smart_quotes = true;
    let md = app.export_markdown(&[0]);
    assert!(md.contains("\"hello\""), "the sheet stays straight");
    let html = app.export_html(&[0]);
    assert!(
        html.contains("\u{201C}hello\u{201D}"),
        "HTML gets typographic quotes"
    );
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap_or_default();
    assert!(
        document.contains("\u{201C}hello\u{201D}"),
        "DOCX gets them too"
    );
}

#[test]
fn attachments_take_formats_beyond_the_web_three() {
    let png = test_png_bytes();
    let (same, kind) = WritingApp::prepare_image(&png).expect("png passes through");
    assert_eq!(kind, "png");
    assert_eq!(same, png, "no needless re-encode");

    let img = craft_image_codecs::decode(&png).expect("decode the fixture");
    let bmp = craft_image_codecs::encode(
        &img,
        craft_image_codecs::Format::Bmp,
        &craft_image_codecs::EncodeOptions::default(),
    )
    .expect("encode a bmp");
    let (stored, kind) = WritingApp::prepare_image(&bmp).expect("bmp converts");
    assert_eq!(kind, "png");
    assert_eq!(&stored[..4], &[0x89, b'P', b'N', b'G']);
    assert!(
        WritingApp::image_dimensions(&stored).is_some(),
        "the transcoded bytes decode"
    );
    assert!(WritingApp::prepare_image(b"not an image at all").is_none());
}

#[test]
fn epub_carries_author_language_and_optional_cover() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A book\n\nBody.".to_string();
    app.export_author = "Ada Lovelace".to_string();
    app.export_language = "en-GB".to_string();
    let id = attach_test_image(&mut app, &test_png_bytes(), "cover", "png");
    app.export_cover = Some(id);
    let epub = app.export_epub_bytes(&[0]);
    let entries = parse_zip_deflate(&epub).expect("valid epub");
    let part = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| String::from_utf8_lossy(d).to_string())
            .unwrap_or_default()
    };
    let opf = part("OEBPS/content.opf");
    assert!(opf.contains("Ada Lovelace"), "creator in the OPF");
    assert!(opf.contains("en-GB"), "language in the OPF");
    assert!(opf.contains("cover-image"), "cover image in the manifest");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"OEBPS/cover.xhtml"), "cover page written");
    assert!(
        opf.contains("<itemref idref=\"cover\"/>"),
        "the cover opens the spine"
    );
}

/// No author, no cover: the package still has a language and no creator.
#[test]
fn epub_without_metadata_stays_plain() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Plain".to_string();
    app.export_author.clear();
    app.export_cover = None;
    let epub = app.export_epub_bytes(&[0]);
    let entries = parse_zip_deflate(&epub).expect("valid epub");
    let opf = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/content.opf")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap_or_default();
    assert!(!opf.contains("dc:creator"), "no empty creator element");
    assert!(opf.contains("en"), "language defaults to English");
    assert!(!opf.contains("cover-image"), "no cover without one");
}

#[test]
fn export_worker_app_matches_ui_bytes() {
    let app = sample_app();
    let idxs = vec![0];
    let mut ui_app = sample_app();
    let ui_docx = ui_app.export_docx_bytes(&idxs);
    let ui_epub = ui_app.export_epub_bytes(&idxs);
    let mut worker = WritingApp::export_worker_app(
        app.sheets.clone(),
        app.export_css.clone(),
        app.attached_fonts.clone(),
        app.attached_images.clone(),
        app.export_author.clone(),
        app.export_language.clone(),
        app.export_cover.clone(),
        app.smart_quotes,
    );
    assert_eq!(worker.export_docx_bytes(&idxs), ui_docx);
    // The EPUB writes when it was made, so compare everything except the
    // package document and the NCX, which carry that timestamp.
    let ui_entries = parse_zip_deflate(&ui_epub).expect("ui epub");
    let worker_entries = parse_zip_deflate(&worker.export_epub_bytes(&idxs)).expect("worker epub");
    let names = |e: &[(String, Vec<u8>)]| e.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&worker_entries), names(&ui_entries));
    for ((name, worker_bytes), (_, ui_bytes)) in worker_entries.iter().zip(ui_entries.iter()) {
        if name == "OEBPS/content.opf" || name == "OEBPS/toc.ncx" {
            continue;
        }
        assert_eq!(
            worker_bytes, ui_bytes,
            "{name} matches between ui and worker"
        );
    }
}
