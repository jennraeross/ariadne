//! Export style tests: the style-guide sheets, CSS style files, built-in
//! templates, and the CSS that reaches each format.

use super::*;

#[test]
fn style_guide_migrates_exactly_once() {
    let _storage = isolate_storage();
    // sample_app predates the guide, like a real saved library.
    let mut app = sample_app();
    assert!(!app.style_guide_added);
    assert_eq!(app.sheets.len(), 2);
    assert!(app.ensure_style_guide());
    assert!(app.style_guide_added);
    assert_eq!(app.sheets.len(), 3);
    assert_eq!(
        WritingApp::inferred_title(&app.sheets[2].content),
        "Export Style Guide"
    );
    // Deleting the guide afterwards is respected: no resurrection.
    app.sheets.pop();
    assert!(!app.ensure_style_guide());
    assert_eq!(app.sheets.len(), 2);
}

#[test]
fn style_guide_v2_refresh_is_surgical() {
    let _storage = isolate_storage();
    // A v1 guide with a personal note: only the known lines change.
    let mut app = sample_app();
    let v1 = "# Export Style Guide\n\nMY NOTE stays.\n\nPDF notes: Those formats always use Helvetica (code in Courier), so `font-family` is ignored there.\n\n- `font-style` — `italic` (or `oblique`).\n\n```css\nbody {\n  color: #222233;\n  font-size: 14px;\n  line-height: 1.7;\n}\n```\n".to_string();
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: v1,
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v2());
    assert_eq!(app.style_guide_version, 2);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("MY NOTE stays."));
    assert!(guide.contains("Word and Rich Text use the named font directly"));
    assert!(!guide.contains("so `font-family` is ignored there."));
    assert!(guide.contains("font-family: Georgia, serif;"));
    // Second run is a no-op.
    assert!(!app.ensure_style_guide_v2());
}

#[test]
fn style_guide_example_css_parses() {
    // The CSS fenced in the guide must work exactly as documented:
    // extract the style example (marked in a comment) and run it
    // through the real parser.
    let guide = WritingApp::EXPORT_STYLE_GUIDE;
    let marker = guide
        .find("/* My export style")
        .expect("guide has the style example");
    let fence = guide[..marker]
        .rfind("```css")
        .expect("example opens a css fence");
    let after = &guide[fence + 6..];
    let end = after.find("```").expect("fence closes");
    let theme = ExportTheme::from_css(&after[..end]);
    assert_eq!(theme.h1.color, Some((176, 0, 32)));
    assert_eq!(theme.h1.align, ExportAlign::Center);
    assert_eq!(theme.h2.color, Some((51, 51, 102)));
    assert_eq!(theme.link_color, Some((0, 102, 204)));
    assert!(theme.quote.italic);
    // And the prose claims hold: all named selectors/properties exist.
    for name in [
        "body",
        "p",
        "li",
        "ul",
        "ol",
        "h1",
        "h2",
        "h3",
        "blockquote",
        "pre",
        "code",
        "a",
        "font-size",
        "font-weight",
        "font-style",
        "font-family",
        "text-align",
        "line-height",
        "margin-bottom",
        "format grid",
        "Preview",
        "Save…",
        "Open",
        "Copy",
        "Where export fonts come from",
        "Page size and margins",
        "@page :first",
        "text-indent",
        "margin-left",
        "break-before",
        "Managing styles",
        "Professional (a clean, sans-serif theme)",
        "opens as a copy",
        "Create New Style",
        "## Images",
        "attachment:",
    ] {
        assert!(guide.contains(name), "guide mentions {name}");
    }
    // The documented example uses Georgia: body and (inherited) title pick it up.
    assert_eq!(theme.body.family.as_deref(), Some("Georgia"));
    assert_eq!(theme.title.family.as_deref(), Some("Georgia"));
}

#[test]
fn style_guide_v3_refresh_adds_fonts_section() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 2;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# Export Style Guide\n\nThe loaded style is saved with your library and stays active across restarts.\n\nMY NOTE.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),});
    assert!(app.ensure_style_guide_v3());
    assert_eq!(app.style_guide_version, 3);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("## Where export fonts come from"));
    assert!(guide.contains("MY NOTE."));
    assert!(!app.ensure_style_guide_v3());
}

#[test]
fn style_guide_v6_refresh_adds_images_section() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 5;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# Export Style Guide\n\n- **Attached by you.** In the export menu, `Attach font file…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.\n\nMY NOTE.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),});
    assert!(app.ensure_style_guide_v6());
    assert_eq!(app.style_guide_version, 6);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("## Images"));
    assert!(guide.contains("attachment:abc123"));
    assert!(guide.contains("MY NOTE."));
    assert!(!app.ensure_style_guide_v6());
}

#[test]
fn style_guide_v5_refresh_adds_indent_breaks() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 4;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# Export Style Guide\n\n- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.\n\nMY NOTE.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),});
    assert!(app.ensure_style_guide_v5());
    assert_eq!(app.style_guide_version, 5);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("- `text-indent`"));
    assert!(guide.contains("- `break-before`"));
    assert!(guide.contains("MY NOTE."));
    assert!(!app.ensure_style_guide_v5());
}

#[test]
fn style_guide_v4_refresh_adds_page_section() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 3;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# Export Style Guide\n\nAnything else you write still applies to HTML and ePub exports.\n\nMY NOTE.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),});
    assert!(app.ensure_style_guide_v4());
    assert_eq!(app.style_guide_version, 4);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("## Page size and margins"));
    assert!(guide.contains("MY NOTE."));
    assert!(!app.ensure_style_guide_v4());
}

#[test]
fn style_guide_v9_rewrites_steps_for_popover() {
    let _storage = isolate_storage();
    // v8 wording with numbered steps and the old fonts line.
    let old = "# Export Style Guide\n\n## Managing styles\n\nExport styles live as files.\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style.\n3. Two styles are always available: Built-in and Professional.\n4. `＋ New style…` starts one.\n5. `Load style (.css)…` imports a file.\n6. `Remove` deletes a style file for good.\n7. Export as usual.\n\n- **Attached by you.** In the export menu, `Attach font file…` picks a file.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 8;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v9());
    assert_eq!(app.style_guide_version, 9);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("to open the Export popover"));
    assert!(guide.contains("Format dropdown"));
    assert!(guide.contains("`Share` opens it with the default app"));
    assert!(guide.contains("In the export popover, `Attach…` picks"));
    assert!(!guide.contains("2. The menu shows the active style."));
    assert!(!guide.contains("7. Export as usual."));
    assert!(!app.ensure_style_guide_v9());
}

#[test]
fn style_guide_v12_documents_live_window() {
    let _storage = isolate_storage();
    // Exact v11 wording: the head, the per-format sentence, and the
    // Save/Share tail. v12 rewrites the head and tail, keeping the rest.
    let old = "# Export Style Guide\n\n5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). The preview follows each format: web pages show quote borders. Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 11;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v12());
    assert_eq!(app.style_guide_version, 12);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("separate live window"));
    assert!(guide.contains("`Save…`, `Open`, and `Copy` act on the current content"));
    assert!(!guide.contains("renders the styled document as it will look"));
    assert!(!app.ensure_style_guide_v12());
}

#[test]
fn style_guide_v13_describes_list_and_grid() {
    let _storage = isolate_storage();
    // Exact v12 wording: dropdown steps. v13 rewrites them for the
    // two-pane popover, keeping everything else.
    let old = "# Export Style Guide\n\n2. Pick a style from the Style dropdown — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n3. Manage styles under the dropdown: `＋ New` starts one from a starter template (name it, write CSS, Save); `Edit` opens the active style in the same editor (Professional opens as a copy under a new name, ready to customize); `Import…` copies a `.css` file from anywhere into the styles folder; `Remove` deletes the active style file for good, returning to Built-in.\n4. Pick a file format from the Format dropdown.\n\nMY NOTE stays.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 12;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v13());
    assert_eq!(app.style_guide_version, 13);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("style list on the left"));
    assert!(guide.contains("`Create New Style`"));
    assert!(guide.contains("format grid on the right"));
    assert!(guide.contains("MY NOTE stays."));
    assert!(!guide.contains("Style dropdown"));
    assert!(!guide.contains("Format dropdown"));
    assert!(!guide.contains("`＋ New`"));
    assert!(!app.ensure_style_guide_v13());
}

#[test]
fn style_guide_v11_documents_per_format_preview() {
    let _storage = isolate_storage();
    // v10 wording without the per-format sentence.
    let old = "# Export Style Guide\n\n5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 10;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v11());
    assert_eq!(app.style_guide_version, 11);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("within the true page margins"));
    assert!(!app.ensure_style_guide_v11());
}

#[test]
fn style_guide_v10_rewrites_preview_step() {
    let _storage = isolate_storage();
    // v9 wording with the source-text/summary Preview description.
    let old = "# Export Style Guide\n\n5. `Preview` shows the output before saving (full text for Markdown, web pages, and Rich Text; a summary for PDF, Word, and ePub) with Save, Open, and Copy actions. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 9;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v10());
    assert_eq!(app.style_guide_version, 10);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("renders the styled document as it will look"));
    assert!(guide.contains("estimated breaks for PDF and Word"));
    assert!(!guide.contains("shows the output before saving"));
    assert!(!app.ensure_style_guide_v10());
}

#[test]
fn style_guide_v8_documents_builtin_styles() {
    let _storage = isolate_storage();
    // v7 wording, without the Professional paragraph or fixed tip.
    let old = "# Export Style Guide\n\n## Managing styles\n\nExport styles live as files.\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n3. `＋ New style…` starts one.\n4. `Load style (.css)…` imports a file.\n5. `Remove` deletes a style file for good.\n6. Export as usual.\n\n- If an export looks unstyled, check the menu shows your style name — `Use built-in style` resets it.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 7;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v8());
    assert_eq!(app.style_guide_version, 8);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("Professional (a clean, sans-serif theme)"));
    assert!(guide.contains("7. Export as usual."));
    assert!(!guide.contains("Use built-in style` resets it"));
    assert!(!app.ensure_style_guide_v8());
}

#[test]
fn style_guide_v7_refresh_replaces_loading_section() {
    let _storage = isolate_storage();
    // Exact revision-6 wording: only this block is rewritten.
    let old = "# Export Style Guide\n\n## Loading a stylesheet\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you load one.\n3. Choose `Load style (.css)…` and pick a `.css` file.\n4. Export as usual. The style applies to every export until you change it.\n5. Choose `Use built-in style` to go back to the default look.\n\nThe loaded style is saved with your library and stays active across restarts.\n\n## Where export fonts come from\n\nMY NOTE.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 6;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v7());
    assert_eq!(app.style_guide_version, 7);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("## Managing styles"));
    assert!(!guide.contains("## Loading a stylesheet"));
    assert!(guide.contains("MY NOTE."));
    assert!(guide.contains("## Where export fonts come from"));
    assert!(!app.ensure_style_guide_v7());
}

#[test]
fn style_files_roundtrip_on_disk() {
    let _storage = isolate_storage();
    // Names are sanitized for the filesystem.
    assert_eq!(
        WritingApp::sanitize_style_name("  My Style! v2  "),
        "My Style v2"
    );
    assert_eq!(WritingApp::sanitize_style_name("///"), "");
    assert_eq!(WritingApp::sanitize_style_name("Built-in"), "Built-in");
    // Unique stem: the temp styles dir is shared across test runs.
    let stem = format!("Ariadne Style Import {}", std::process::id());
    // Importing copies the file in and activates it.
    let mut app = sample_app();
    let outside_named = std::env::temp_dir().join(format!("{stem}.css"));
    std::fs::write(&outside_named, "p { color: red; }\n").unwrap();
    app.import_style_file(&outside_named);
    let _ = std::fs::remove_file(&outside_named);
    assert_eq!(app.export_css_name, stem);
    assert!(app.export_css.contains("color: red"));
    // Listing sees it; applying re-reads the file.
    let names = WritingApp::list_styles();
    assert!(names.contains(&stem));
    std::fs::write(
        WritingApp::styles_dir()
            .unwrap()
            .join(format!("{stem}.css")),
        "p { color: blue; }\n",
    )
    .unwrap();
    app.export_css = "stale".to_string();
    app.refresh_active_style();
    assert!(app.export_css.contains("color: blue"));
    // Removing falls back to built-in when active.
    app.remove_style(&stem);
    assert_eq!(app.export_css_name, "Built-in");
    assert_eq!(app.export_css, "");
    assert!(!WritingApp::list_styles().contains(&stem));
    // Dedup: importing the same stem twice keeps both files.
    let outside_named = std::env::temp_dir().join(format!("{stem}.css"));
    std::fs::write(&outside_named, "p { color: green; }\n").unwrap();
    app.import_style_file(&outside_named);
    let _ = std::fs::remove_file(&outside_named);
    assert_eq!(app.export_css_name, stem);
    std::fs::write(&outside_named, "p { color: yellow; }\n").unwrap();
    app.import_style_file(&outside_named);
    let _ = std::fs::remove_file(&outside_named);
    assert_eq!(app.export_css_name, format!("{stem} 2"));
    app.remove_style(&stem);
    app.remove_style(&format!("{stem} 2"));
}

#[test]
fn style_editor_save_and_edit_roundtrip() {
    let _storage = isolate_storage();
    // Unique name: the temp styles dir is shared across test runs.
    let base = format!("My Style {}", std::process::id());
    let mut app = sample_app();
    // Empty names are rejected and keep the dialog alive.
    assert!(!app.save_style_from_editor("///", "p {}", true));
    assert!(app.export_css_name == "Built-in");
    // New styles are saved to disk and activated.
    assert!(app.save_style_from_editor(&base, "p { color: red; }\n", true));
    assert_eq!(app.export_css_name, base);
    assert!(WritingApp::list_styles().contains(&base));
    // Saving again as new dedupes instead of overwriting.
    assert!(app.save_style_from_editor(&base, "p { color: blue; }\n", true));
    assert_eq!(app.export_css_name, format!("{base} 2"));
    // Editing overwrites the same file in place.
    let ed = StyleEditState {
        name: format!("{base} 2"),
        content: "p { color: green; }\n".to_string(),
        is_new: false,
    };
    assert!(app.save_style_from_editor(&ed.name, &ed.content, ed.is_new));
    assert!(app.export_css.contains("color: green"));
    app.remove_style(&base);
    app.remove_style(&format!("{base} 2"));
    assert!(!WritingApp::list_styles()
        .iter()
        .any(|n| n.starts_with(&base)));
}

#[test]
fn export_uses_active_style_file() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# A\n\nBody.\n".to_string();
    // A style file beats the cached text: outside edits apply.
    let dir = WritingApp::styles_dir().expect("temp styles dir");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("live.css"), "p { color: #112233; }\n").unwrap();
    app.export_css_name = "live".to_string();
    app.export_css = "p { color: #445566; }\n".to_string();
    // do_export refreshes from disk first; do the same here.
    app.refresh_active_style();
    let html = app.export_html(&[0]);
    assert!(
        html.contains("#112233"),
        "active file wins over cached text"
    );
    assert!(!html.contains("#445566"));
}

#[test]
fn professional_template_parses_and_applies() {
    let _storage = isolate_storage();
    let theme = ExportTheme::from_css(PROFESSIONAL_STYLE);
    assert_eq!(theme.body.family.as_deref(), Some("Helvetica Neue"));
    assert_eq!(theme.h1.size_pt, 24.0);
    assert_eq!(theme.code.family.as_deref(), Some("SF Mono"));
    let mut app = sample_app();
    app.apply_named_style("Professional");
    assert_eq!(app.export_css_name, "Professional");
    assert!(app.export_css.contains("font-family"));
    app.apply_named_style("Built-in");
    assert_eq!(app.export_css_name, "Built-in");
    assert!(app.export_css.is_empty());
}

#[test]
fn builtin_templates_parse_and_apply() {
    let _storage = isolate_storage();
    for (name, css) in crate::export::styles::VIRTUAL_STYLES {
        let theme = ExportTheme::from_css(css);
        match name {
            "Manuscript" => {
                assert_eq!(theme.body.family.as_deref(), Some("Courier New"));
                assert_eq!(theme.body.size_pt, 11.0);
                assert_eq!(theme.body.line_height, Some(2.0));
                assert_eq!(theme.body.text_indent, Some(36.0));
                assert_eq!(theme.title.text_indent, Some(0.0));
                assert!(theme.h1.break_before);
                assert_eq!(theme.page_dims(), (612.0, 792.0));
            }
            "Student" => {
                assert_eq!(theme.body.family.as_deref(), Some("Times New Roman"));
                assert_eq!(theme.body.size_pt, 12.0);
                assert_eq!(theme.body.line_height, Some(2.0));
                assert_eq!(theme.body.text_indent, Some(36.0));
                assert!(!theme.h1.break_before);
                assert_eq!(theme.page_dims(), (612.0, 792.0));
            }
            "Paperback Novel" => {
                assert_eq!(theme.body.align, ExportAlign::Justify);
                assert_eq!(theme.body.text_indent, Some(18.0));
                assert_eq!(theme.title.text_indent, Some(0.0));
                assert!(theme.h1.break_before);
                assert_eq!(theme.page_dims(), (396.0, 612.0));
            }
            "Professional" => {
                assert_eq!(theme.body.family.as_deref(), Some("Helvetica Neue"));
            }
            other => panic!("unexpected built-in style {other}"),
        }
        let mut app = sample_app();
        app.apply_named_style(name);
        assert_eq!(app.export_css_name, name);
        assert_eq!(app.export_css, css);
        // Reserved names can never become files.
        assert!(!app.save_style_from_editor(name, "p {}", true));
    }
}

#[test]
fn style_guide_v14_lists_new_templates() {
    let _storage = isolate_storage();
    // Exact v13 wording: v14 lists the new built-ins and generalizes the
    // editing note to built-in styles, keeping everything else.
    let old = "# Export Style Guide\n\n2. Pick a style from the style list on the left — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (Professional opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n\nMY NOTE stays.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 13;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v14());
    assert_eq!(app.style_guide_version, 14);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("Manuscript (11pt Courier, double-spaced)"));
    assert!(guide.contains("Student (12pt Times, double-spaced)"));
    assert!(guide.contains("Paperback Novel (justified serif for print)"));
    assert!(guide.contains("built-in style opens as a copy"));
    assert!(!guide.contains("(Professional opens as a copy"));
    assert!(guide.contains("MY NOTE stays."));
    assert!(!app.ensure_style_guide_v14());
}

#[test]
fn style_guide_v15_updates_image_instructions() {
    let _storage = isolate_storage();
    // Exact v14 wording: v15 drops the removed paperclip button for
    // drag and drop, keeping everything else.
    let old = "# Export Style Guide\n\nPut an image on its own line like this:\n\n`![A red sunset](attachment:abc123)`\n\n- Click the paperclip button in the top bar and pick a file to attach it. The app copies the file into its library folder and inserts the reference for you.\n\nMY NOTE stays.\n";
    let mut app = sample_app();
    app.style_guide_added = true;
    app.style_guide_version = 14;
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: old.to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    assert!(app.ensure_style_guide_v15());
    assert_eq!(app.style_guide_version, 15);
    let guide = &app.sheets[2].content;
    assert!(guide.contains("Drag and drop image files onto the window"));
    assert!(!guide.contains("paperclip"));
    assert!(guide.contains("MY NOTE stays."));
    assert!(!app.ensure_style_guide_v15());
}

#[test]
fn export_popover_helpers_build_previews() {
    let _storage = isolate_storage();
    // Sizes render in B / KB / MB.
    assert_eq!(WritingApp::human_size(512), "512 B");
    assert_eq!(WritingApp::human_size(2048), "2.0 KB");
    assert_eq!(WritingApp::human_size(3 * 1024 * 1024), "3.0 MB");
    // Opening the live preview needs a selection and closes popover.
    let mut app = sample_app();
    app.sheets[0].content = "# Hello".to_string();
    app.selected_sheets = vec![0];
    app.open_preview_window(ExportFormat::Pdf);
    assert!(app.preview_window_open);
    assert!(!app.show_export_popover);
    // ...but stays shut with nothing selected.
    let mut app = sample_app();
    app.sheets.clear();
    app.selected_sheets = vec![];
    app.open_preview_window(ExportFormat::Pdf);
    assert!(!app.preview_window_open);
    assert_eq!(app.status, "Nothing to export");
    // Temp helper writes bytes where share/open expect them.
    let path = app
        .write_temp_export(b"hello", "preview-test.txt")
        .expect("temp write");
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn css_rules_parse_and_style_theme() {
    let _storage = isolate_storage();
    // Comments, multiple selectors, and odd spacing must not break parsing.
    let css = "/* a comment */\nh1, h2 { color: #f00; font-size: 24px; text-align: center; }\nbody { color: rgb(0, 0, 255); line-height: 2; }\np { font-weight: bold; font-style: italic; margin-bottom: 6pt; }\na { color: green; }\npre { font-size: 150%; }\n@media print { h1 { color: black; } }\n";
    let theme = ExportTheme::from_css(css);
    assert_eq!(theme.h1.color, Some((255, 0, 0)));
    assert!((theme.h1.size_pt - 18.0).abs() < 0.01);
    assert_eq!(theme.h1.align, ExportAlign::Center);
    // Titles follow h1; h2 shares the multi-selector rule.
    assert_eq!(theme.title.color, Some((255, 0, 0)));
    assert_eq!(theme.h2.color, Some((255, 0, 0)));
    assert_eq!(theme.body.color, Some((0, 0, 255)));
    assert_eq!(theme.body.line_height, Some(2.0));
    assert!(theme.body.bold && theme.body.italic);
    assert_eq!(theme.body.space_after_pt, Some(6.0));
    assert_eq!(theme.link_color, Some((0, 128, 0)));
    assert!((theme.code.size_pt - 16.5).abs() < 0.01);
    // Unset colors inherit the body color; the raw CSS is kept for HTML.
    assert_eq!(theme.quote.color, Some((0, 0, 255)));
    assert!(theme.raw_css.contains("text-align"));
    // Unknown selectors and junk values are ignored, not fatal.
    let plain = ExportTheme::from_css("h9 { color: nope; } p { font-size: huge; }");
    assert_eq!(plain.h1.color, None);
    assert!((plain.body.size_pt - 11.0).abs() < 0.01);
}

#[test]
fn export_style_reaches_all_formats() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_css =
        "h1 { color: #ff0000; text-align: center; }\nbody { font-size: 14px; }\na { color: #0000ff; }\n".to_string();
    let idxs = vec![0];
    let html = app.export_html(&idxs);
    assert!(html.contains("h1 { color: #ff0000;"));
    let epub = app.export_epub_bytes(&idxs);
    let entries = parse_zip_deflate(&epub).expect("epub must stay valid with a style");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"OEBPS/stylesheet.css"));
    let css = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/stylesheet.css")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap();
    assert!(css.contains("#ff0000"));
    let chapter = entries
        .iter()
        .find(|(n, _)| n == "OEBPS/chapter0.xhtml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap();
    assert!(chapter.contains("stylesheet.css"));
    let docx = app.export_docx_bytes(&idxs);
    let entries = parse_zip_deflate(&docx).expect("docx must stay valid with a style");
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
    assert!(styles.contains("FF0000"), "colour reaches docx");
    assert!(
        styles.contains("<w:jc w:val=\"center\"/>"),
        "alignment reaches docx"
    );
    let rtf = app.export_rtf(&idxs);
    assert!(rtf.contains("colortbl"));
    assert!(rtf.contains("\\red255\\green0\\blue0;"));
    assert!(rtf.contains("\\qc "));
    let (pdf, warnings) = app.export_pdf_bytes(&idxs);
    assert!(warnings.is_empty());
    assert!(check_pdf_xref(&pdf));
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("1.000 0.000 0.000 rg"));
}
