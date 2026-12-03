//! Editor tests.

use super::*;

#[test]
fn list_tab_nests_item() {
    let (next, cursor) = WritingApp::handle_list_tab("- item", 6, false).unwrap();
    assert_eq!(next, "  - item");
    assert_eq!(cursor, 8);
}

#[test]
fn list_tab_mid_line_indents_whole_line() {
    // Caret between 'b' and 'c': the whole line indents, caret shifts.
    let (next, cursor) = WritingApp::handle_list_tab("- abc", 3, false).unwrap();
    assert_eq!(next, "  - abc");
    assert_eq!(cursor, 5);
}

#[test]
fn list_tab_ignores_plain_lines() {
    assert!(WritingApp::handle_list_tab("plain", 5, false).is_none());
}

#[test]
fn list_shift_tab_unnests() {
    let (next, cursor) = WritingApp::handle_list_tab("  - item", 8, true).unwrap();
    assert_eq!(next, "- item");
    assert_eq!(cursor, 6);
}

#[test]
fn list_shift_tab_clamps_caret_into_removed_indent() {
    // Caret inside the removed indent lands at the line start.
    let (next, cursor) = WritingApp::handle_list_tab("  - x", 1, true).unwrap();
    assert_eq!(next, "- x");
    assert_eq!(cursor, 0);
}

#[test]
fn list_shift_tab_top_level_is_none() {
    assert!(WritingApp::handle_list_tab("- item", 3, true).is_none());
}

#[test]
fn list_shift_tab_outdents_plain_indent_and_tabs() {
    let (next, cursor) = WritingApp::handle_list_tab("  foo", 5, true).unwrap();
    assert_eq!(next, "foo");
    assert_eq!(cursor, 3);
    let (next, cursor) = WritingApp::handle_list_tab("\t- item", 7, true).unwrap();
    assert_eq!(next, "- item");
    assert_eq!(cursor, 6);
}

#[test]
fn list_enter_continues_bullets() {
    // "- item" + Return at end → new "- " item.
    let (next, cursor) = WritingApp::handle_list_enter("- item", 6).unwrap();
    assert_eq!(next, "- item\n- ");
    assert_eq!(cursor, "- item\n- ".chars().count());
}

#[test]
fn list_enter_splits_mid_line() {
    // Cursor after "b" in "- abc" → "- ab" + "- c".
    let (next, cursor) = WritingApp::handle_list_enter("- abc", 4).unwrap();
    assert_eq!(next, "- ab\n- c");
    assert_eq!(cursor, "- ab\n- ".chars().count());
}

#[test]
fn list_enter_on_empty_item_ends_list() {
    // Empty "- " + Return → plain new line, marker dropped.
    let (next, cursor) = WritingApp::handle_list_enter("- ", 2).unwrap();
    assert_eq!(next, "\n");
    assert_eq!(cursor, 1);
}

#[test]
fn list_enter_unchecks_tasks() {
    let (next, _) = WritingApp::handle_list_enter("- [x] done", 10).unwrap();
    assert_eq!(next, "- [x] done\n- [ ] ");
}

#[test]
fn list_enter_increments_numbers() {
    let (next, _) = WritingApp::handle_list_enter("12. one", 7).unwrap();
    assert_eq!(next, "12. one\n13. ");
}

#[test]
fn list_enter_ignores_plain_lines() {
    assert!(WritingApp::handle_list_enter("plain", 5).is_none());
}

#[test]
fn numbered_marker_splits_known_forms() {
    assert_eq!(WritingApp::numbered_marker("1. item"), Some("1. "));
    assert_eq!(WritingApp::numbered_marker("12. item"), Some("12. "));
    assert_eq!(WritingApp::numbered_marker("1.item"), None);
    assert_eq!(WritingApp::numbered_marker("1. "), Some("1. "));
    assert_eq!(WritingApp::numbered_marker("- item"), None);
    assert_eq!(WritingApp::numbered_marker(""), None);
}

#[test]
fn list_body_and_continuation_share_left_edge() {
    // Top-level markers hang in the margin: body text and wrapped
    // continuation rows all start at x = 0, and the laid-out job text
    // stays byte-identical to the source (cursor mapping invariant).
    // Needs real fonts (__run_test_ui loads none), so the context is
    // built directly with the embedded defaults.
    let text = "- lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua\n1. lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod\n> lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod\n";
    let ctx = egui::Context::default();
    run_frame(&ctx, Default::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let galley = WritingApp::markdown_layouter(
                ui,
                text,
                150.0,
                17.0,
                ResolvedTheme::default(),
                egui::FontId::proportional(17.0),
                None,
            );
            assert_eq!(galley.job.text, text);
            assert!(galley.rows.len() >= 6, "expected wrapped rows");
            // First row of each item paragraph: marker glyphs hang left
            // of zero, body glyphs start at (essentially) zero.
            let mut first_rows = 0;
            let mut idx = 0;
            while idx < galley.rows.len() {
                let start = idx;
                loop {
                    let ends = galley.rows[idx].ends_with_newline;
                    idx += 1;
                    if ends || idx >= galley.rows.len() {
                        break;
                    }
                }
                let first = &galley.rows[start];
                if first.glyphs.is_empty() {
                    continue;
                }
                first_rows += 1;
                assert!(
                    first.glyphs[0].pos.x < 0.0,
                    "marker should hang in the margin"
                );
            }
            assert_eq!(first_rows, 3, "one paragraph per item");
            // Every row's body (first glyph at/after x = 0) starts at ~0.
            for row in &galley.rows {
                if let Some(body) = row.glyphs.iter().find(|g| g.pos.x >= 0.0) {
                    assert!(
                        body.pos.x.abs() < 1.0,
                        "body should start at x = 0, got {}",
                        body.pos.x
                    );
                }
            }
        });
    });
}

#[test]
fn indents_and_breaks_parse() {
    let _storage = isolate_storage();
    let t = ExportTheme::from_css(
        "p { text-indent: 2em; margin-left: 72pt; margin-right: 1in; }\n\
         h2 { break-before: always; }\n\
         pre { break-after: page; text-indent: -18pt; }\n",
    );
    // 2em at the 11pt body size.
    assert_eq!(t.body.text_indent, Some(22.0));
    assert_eq!(t.body.margin_left, Some(72.0));
    assert_eq!(t.body.margin_right, Some(72.0));
    assert!(t.h2.break_before);
    assert!(!t.h2.break_after);
    assert!(t.code.break_after);
    assert_eq!(t.code.text_indent, Some(-18.0));
    // Aliases and junk.
    let t = ExportTheme::from_css("p { page-break-before: always; margin-left: huge; }");
    assert!(t.body.break_before);
    assert_eq!(t.body.margin_left, None);
}

#[test]
fn image_ref_parses_whole_lines_only() {
    let _storage = isolate_storage();
    assert_eq!(
        WritingApp::parse_image_ref("![Alt](attachment:img-1)"),
        Some(("Alt".to_string(), "attachment:img-1".to_string()))
    );
    assert_eq!(
        WritingApp::parse_image_ref("  ![A b](pic.png)  "),
        Some(("A b".to_string(), "pic.png".to_string()))
    );
    // Inline images stay plain text; code-fence lookalikes are untouched.
    assert_eq!(WritingApp::parse_image_ref("see ![A](b.png) here"), None);
    assert_eq!(WritingApp::parse_image_ref("![unclosed](x.png"), None);
    assert_eq!(WritingApp::parse_image_ref("![empty]()"), None);
    assert_eq!(WritingApp::parse_image_ref("# Title"), None);
    // Image lines never become titles or previews.
    assert_eq!(
        WritingApp::inferred_title("# A\n\n![Pic](attachment:img-1)\n"),
        "A"
    );
    let app = sample_app();
    let _ = app;
    let preview =
        WritingApp::sheet_preview("A", "# A\n\n![Pic](attachment:img-1)\n\nSome words here.\n");
    assert!(
        !preview.contains("Pic]("),
        "no image markup leaks: {preview}"
    );
    assert!(preview.contains("Some words"));
}

#[test]
fn image_attach_dedups_and_roundtrips() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let bytes = test_png_bytes();
    let id1 = attach_test_image(&mut app, &bytes, "red", "png");
    let id2 = attach_test_image(&mut app, &bytes, "red-copy", "png");
    assert_eq!(id1, id2, "identical bytes reuse one attachment");
    assert_eq!(app.attached_images.len(), 1);
    let resolved = app
        .resolve_image_bytes(&format!("attachment:{id1}"))
        .expect("attached image resolves");
    assert_eq!(resolved.0, bytes);
    assert_eq!(resolved.1, "png");
    assert_eq!(WritingApp::image_dimensions(&bytes), Some((8, 6)));
    // Unknown ids and remote URLs do not resolve.
    assert!(app.resolve_image_bytes("attachment:nope").is_none());
    assert!(app
        .resolve_image_bytes("https://example.com/a.png")
        .is_none());
}

#[test]
fn attach_one_image_inserts_reference() {
    let _storage = isolate_storage();
    let ctx = egui::Context::default();
    let mut app = sample_app();
    assert!(app.attach_one_image(&ctx, &test_png_bytes(), "red"));
    assert_eq!(app.attached_images.len(), 1);
    assert!(
        app.sheets[0].content.contains("![red](attachment:"),
        "reference inserted: {}",
        app.sheets[0].content
    );
    // Identical bytes reuse the attachment and insert again.
    assert!(app.attach_one_image(&ctx, &test_png_bytes(), "red"));
    assert_eq!(app.attached_images.len(), 1);
}

#[test]
fn attach_one_image_rejects_bad_bytes() {
    let _storage = isolate_storage();
    let ctx = egui::Context::default();
    let mut app = sample_app();
    // Not an image at all.
    assert!(!app.attach_one_image(&ctx, b"hello world", "note"));
    assert!(app.attached_images.is_empty());
    assert!(!app.sheets[0].content.contains("attachment:"));
    assert!(app.status.contains("Could not read"));
    // PNG magic but truncated: validation passes, decode fails.
    let mut truncated = test_png_bytes();
    truncated.truncate(40);
    assert!(!app.attach_one_image(&ctx, &truncated, "cut"));
    assert!(app.attached_images.is_empty());
    assert!(app.status.contains("Could not decode"));
}

#[test]
fn encode_png_rgba_roundtrips() {
    // 2x1 solid red, RGBA.
    let rgba = vec![255, 0, 0, 255, 255, 0, 0, 255];
    let png = WritingApp::encode_png_rgba(2, 1, rgba).expect("encodes");
    let decoded = image::load_from_memory(&png).expect("valid PNG").to_rgba8();
    assert_eq!((decoded.width(), decoded.height()), (2, 1));
    assert!(decoded.pixels().all(|p| p.0 == [255, 0, 0, 255]));
    // Buffer length disagreeing with dimensions is rejected.
    assert!(WritingApp::encode_png_rgba(2, 1, vec![0, 1, 2]).is_none());
}

#[test]
fn insert_at_cursor_splices_text() {
    let _storage = isolate_storage();
    let ctx = egui::Context::default();
    let mut app = sample_app();
    app.sheets[0].content = "Hello world".to_string();
    // Place the cursor after "Hello".
    let edit_id = app.editor_widget_id(0);
    let mut state = egui::TextEdit::load_state(&ctx, edit_id).unwrap_or_default();
    let mut cc = egui::text::CCursor::new(5);
    cc.index = 5.into();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(cc)));
    egui::TextEdit::store_state(&ctx, edit_id, state);
    // Focusing the editor is faked by the stored cursor alone: the
    // insert helper treats a stored cursor as the caret.
    app.selected_sheets = vec![0];
    app.insert_at_cursor(&ctx, "![X](attachment:y)\n");
    assert_eq!(app.sheets[0].content, "Hello![X](attachment:y)\n world");
}

#[test]
fn markup_actions_wrap_and_toggle() {
    let (out, a, b) = WritingApp::apply_markup("hello world", 0, 5, MarkupKind::Bold);
    assert_eq!(out, "**hello** world");
    assert_eq!((a, b), (2, 7));
    let (back, _, _) = WritingApp::apply_markup(&out, 2, 7, MarkupKind::Bold);
    assert_eq!(back, "hello world");
    let (link, a, b) = WritingApp::apply_markup("hello", 0, 5, MarkupKind::Link);
    assert_eq!(link, "[hello](https://)");
    assert_eq!(&link[link.char_indices().nth(a).unwrap().0..], "https://)");
    assert_eq!(b - a, 8);
    let (quote, _, _) = WritingApp::apply_markup("one\ntwo", 0, 7, MarkupKind::Quote);
    assert_eq!(quote, "> one\n> two");
    let (plain, _, _) =
        WritingApp::apply_markup(&quote, 0, quote.chars().count(), MarkupKind::Quote);
    assert_eq!(plain, "one\ntwo");
    let (heading, _, _) = WritingApp::apply_markup("Title", 0, 5, MarkupKind::Heading);
    assert_eq!(heading, "# Title");
}

#[test]
fn material_sheets_edit_but_do_not_export() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selected_sheets = vec![0, 1];
    app.sheets[1].material = true;
    assert_eq!(app.editor_targets(), vec![0, 1]);
    assert_eq!(app.export_targets(), vec![0]);
    app.selected_sheets = vec![1];
    assert_eq!(app.editor_targets(), vec![1]);
    assert!(app.export_targets().is_empty());
}

#[test]
fn outline_entries_lists_headings_with_offsets() {
    let _storage = isolate_storage();
    let entries = WritingApp::outline_entries("# Title\n\nText\n\n## Sub\n\n### Deep\n\nMore");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].level, 1);
    assert_eq!(entries[0].title, "Title");
    assert_eq!(entries[0].offset, 0);
    assert_eq!(entries[1].level, 2);
    assert_eq!(entries[1].title, "Sub");
    assert_eq!(entries[2].level, 3);
    // Offsets are char indices into the content.
    let content = "# Title\n\nText\n\n## Sub\n\n### Deep\n\nMore";
    for e in &entries {
        assert!(content.chars().count() > e.offset);
    }
    // Headings inside fenced code are not outline entries.
    let entries = WritingApp::outline_entries("```\n# Not a heading\n```\n\n# Real\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Real");
    // Inline markdown is stripped for display.
    let entries = WritingApp::outline_entries("# **Bold** title\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Bold title");
    // Indented and empty headings behave like the parser.
    let entries = WritingApp::outline_entries("   ##  Spaced\n\n# \n\nok");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Spaced");
}

#[test]
fn outline_jump_moves_editor_cursor() {
    let _storage = isolate_storage();
    let ctx = egui::Context::default();
    let mut app = sample_app();
    app.sheets[0].content = "# Top\n\nBody\n\n## Lower\n\nMore".to_string();
    let entries = WritingApp::outline_entries(&app.sheets[0].content);
    assert_eq!(entries.len(), 2);
    let target = entries[1].offset;
    app.jump_to_offset(&ctx, 0, target);
    let edit_id = app.editor_widget_id(0);
    let state = egui::TextEdit::load_state(&ctx, edit_id).expect("cursor stored");
    let range = state.cursor.char_range().expect("cursor set");
    assert_eq!(range.primary.index.0, target);
    // Oversized offsets clamp to the end instead of panicking.
    app.jump_to_offset(&ctx, 0, usize::MAX);
    let state = egui::TextEdit::load_state(&ctx, edit_id).expect("cursor stored");
    let range = state.cursor.char_range().expect("cursor set");
    assert_eq!(range.primary.index.0, app.sheets[0].content.chars().count());
}

#[test]
fn clean_line_breaks_strips_markers_but_keeps_lines() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "one\\\ntwo\\\n\\\n\nthree".to_string();
    app.selection = SidebarSelection::Sheet(0);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    app.strip_hard_breaks_from_selection();
    assert_eq!(app.sheets[0].content, "one\ntwo\n\nthree");
    assert!(app.status.contains("3 line-break markers"));
}

/// The squiggle overlay maps Harper's source char offsets through the
/// editor galley, so the layouter must preserve every source char
/// exactly once, in order. Dropped or duplicated chars shift every
/// squiggle after them on that line.
#[test]
fn focus_mode_fades_text_outside_active_paragraph() {
    egui::__run_test_ui(|ui| {
        let text = "First line.\n\nSecond block here.\n";
        let full = WritingApp::markdown_layouter(
            ui,
            &text.to_string(),
            600.0,
            17.0,
            AppTheme::Dark.resolved(),
            egui::FontId::proportional(17.0),
            None,
        );
        let dimmed = WritingApp::markdown_layouter(
            ui,
            &text.to_string(),
            600.0,
            17.0,
            AppTheme::Dark.resolved(),
            egui::FontId::proportional(17.0),
            Some((0, 12)),
        );
        // Same shape, same text.
        assert_eq!(full.job.text, dimmed.job.text);
        assert_eq!(full.job.sections.len(), dimmed.job.sections.len());
        let starts: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let to_char = |b: usize| match starts.binary_search(&b) {
            Ok(i) => i,
            Err(i) => i.min(starts.len().saturating_sub(1)),
        };
        // Find a section fully inside the second paragraph.
        let mut checked = 0;
        for (a, b) in full.job.sections.iter().zip(dimmed.job.sections.iter()) {
            assert_eq!(a.byte_range, b.byte_range);
            let s = to_char(a.byte_range.start.0);
            let e = to_char(a.byte_range.end.0);
            // Mirror of the implementation's overlap rule.
            if s < 12 && 0 < e {
                // Inside the active range (or the trailing newline):
                // untouched.
                assert_eq!(a.format.color, b.format.color);
            } else if s < e {
                // Outside it: faded.
                assert!(
                    b.format.color != a.format.color,
                    "expected faded color for {a:?}"
                );
                checked += 1;
            }
        }
        assert!(checked > 0, "no second-paragraph sections found");
    });
}

#[test]
fn markdown_layouter_preserves_source_chars() {
    egui::__run_test_ui(|ui| {
        let lines = [
            "plain Teh here",
            "# Heading Teh",
            "## Sub Teh head",
            "### Deep Teh head",
            "> quote Teh here",
            "- item Teh here",
            "* star Teh here",
            "1. numbered Teh here",
            "12. numbered Teh here",
            "- [ ] task Teh here",
            "- [x] done Teh here",
            "inline `code Teh` here",
            "**bold Teh** here",
            "__bold Teh__ here",
            "*italic Teh* here",
            "_italic Teh_ here",
            "~~strike Teh~~ here",
            "[link Teh](https://example.com) here",
            "bare https://example.com Teh here",
            "mixed **bold** and *italic* and `code` Teh here",
            "```",
            "code Teh block",
            "```",
            "",
            "   ",
            "after blank Teh here",
        ];
        let text = lines.join("\n") + "\n";
        let galley = WritingApp::markdown_layouter(
            ui,
            &text,
            600.0,
            17.0,
            AppTheme::Light.resolved(),
            egui::FontId::proportional(17.0),
            None,
        );
        assert_eq!(
            galley.job.text, text,
            "layouter must preserve every source char in order"
        );
    });
}

#[test]
fn find_matches_case_and_overlap() {
    assert!(WritingApp::find_matches("hello", "", false).is_empty());
    assert_eq!(
        WritingApp::find_matches("Hello hello", "hello", false),
        vec![(0, 5), (6, 11)]
    );
    assert_eq!(
        WritingApp::find_matches("Hello hello", "hello", true),
        vec![(6, 11)]
    );
    // Non-overlapping: "aa" in "aaa" matches once.
    assert_eq!(WritingApp::find_matches("aaa", "aa", false), vec![(0, 2)]);
    assert!(WritingApp::find_matches("hi", "hello", false).is_empty());
}

/// The find toggles: whole words, linear-time expressions (with a clear
/// error for a bad one), and plain searches that stay literal.
#[test]
fn find_options_cover_whole_words_and_expressions() {
    let whole = WritingApp::find_options(false, true, false);
    assert_eq!(
        WritingApp::find_matches_with("cat scatter cat", "cat", &whole).unwrap(),
        vec![(0, 3), (12, 15)],
        "whole words skip the cat inside scatter"
    );
    let regex = WritingApp::find_options(false, false, true);
    assert_eq!(
        WritingApp::find_matches_with("a1 b2", r"\d", &regex).unwrap(),
        vec![(1, 2), (4, 5)]
    );
    assert!(WritingApp::find_matches_with("x", "(", &regex).is_err());
    let plain = WritingApp::find_options(false, false, false);
    assert_eq!(
        WritingApp::find_matches_with("a^b", "^b", &plain).unwrap(),
        vec![(1, 3)],
        "a plain search takes ^ literally"
    );
}

/// Replace expands `$1` for an expression and honours "current match
/// only"; the plain path behaves exactly as before.
#[test]
fn replace_expands_regex_groups_and_one_match() {
    let regex = WritingApp::find_options(false, false, true);
    let (out, n) =
        WritingApp::replace_matching("Doe, John", r"(\w+), (\w+)", "$2 $1", &regex, None);
    assert_eq!(out, "John Doe");
    assert_eq!(n, 1);

    let whole = WritingApp::find_options(false, true, false);
    let (out, n) = WritingApp::replace_matching("cat scatter cat", "cat", "dog", &whole, Some(1));
    assert_eq!(out, "cat scatter dog");
    assert_eq!(n, 1);
}

#[test]
fn replace_all_in_replaces_every_non_overlapping_hit() {
    // Basic replacement plus count.
    assert_eq!(
        WritingApp::replace_all_in("foo bar foo", "foo", "baz", false),
        ("baz bar baz".to_string(), 2)
    );
    // Case handling follows find_matches.
    assert_eq!(
        WritingApp::replace_all_in("Foo foo", "foo", "x", true),
        ("Foo x".to_string(), 1)
    );
    // Non-overlapping left to right.
    assert_eq!(
        WritingApp::replace_all_in("aaa", "aa", "b", false),
        ("ba".to_string(), 1)
    );
    // Replacements containing the query must not loop or re-match.
    assert_eq!(
        WritingApp::replace_all_in("a", "a", "aa", false),
        ("aa".to_string(), 1)
    );
    // Empty query or no hits: text untouched, count zero.
    assert_eq!(
        WritingApp::replace_all_in("abc", "", "x", false),
        ("abc".to_string(), 0)
    );
    assert_eq!(
        WritingApp::replace_all_in("abc", "z", "x", false),
        ("abc".to_string(), 0)
    );
}

#[test]
fn apply_replace_at_targets_one_match() {
    let content = "aaa";
    let matches = WritingApp::find_matches(content, "a", false);
    assert_eq!(matches, vec![(0, 1), (1, 2), (2, 3)]);
    // Replacing the middle match leaves the others intact.
    let (out, next) = WritingApp::apply_replace_at(content, &matches, 1, "b");
    assert_eq!(out, "aba");
    assert_eq!(next, 1);
    // Clamped when the index is stale.
    let (out, _) = WritingApp::apply_replace_at(content, &matches, 99, "b");
    assert_eq!(out, "aab");
}

#[test]
fn find_replace_then_undo_restores_content() {
    use egui::Modifiers;
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();

    // Seed known content in the selected sheet.
    let sel = harness.state().selected_sheet;
    harness.state_mut().sheets[sel].content = "aa bb aa".to_string();
    harness.run();

    // Open the bar and set the query + replacement directly, the
    // way typing them would.
    harness.state_mut().find_open = true;
    harness.state_mut().find_query = "aa".to_string();
    harness.state_mut().find_replace = "cc".to_string();
    harness.run();
    harness.run();

    // The replace row opens on demand; Replace applies to the first
    // match and moves on.
    harness.get_by_label("Replace…").click();
    harness.run();
    harness.get_by_label("Replace").click();
    harness.run();
    harness.run();
    let content = harness.state().sheets[sel].content.clone();
    assert_eq!(content, "cc bb aa", "replace did not apply");

    // Cmd+Z restores the pre-replace content. The bar matches the raw
    // key event, so no global modifier state is needed.
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            command: true,
            ..Default::default()
        },
    });
    harness.run();
    harness.run();
    let restored = harness.state().sheets[sel].content.clone();
    assert_eq!(
        harness.state().sheets[sel].content.clone(),
        "aa bb aa",
        "undo did not restore content"
    );
}

#[test]
fn fuzzy_score_ranks_better_matches_first() {
    // Non-matches and empty queries score nothing.
    assert_eq!(WritingApp::fuzzy_score("New sheet", ""), None);
    assert_eq!(WritingApp::fuzzy_score("New sheet", "xyz"), None);
    assert_eq!(WritingApp::fuzzy_score("", "a"), None);
    // Exact-case beats case-folded.
    let exact = WritingApp::fuzzy_score("Ab", "Ab").unwrap();
    let folded = WritingApp::fuzzy_score("Ab", "ab").unwrap();
    assert!(exact > folded, "exact {exact} vs folded {folded}");
    // Word starts beat mid-word matches.
    let head = WritingApp::fuzzy_score("New sheet", "ns").unwrap();
    let mid = WritingApp::fuzzy_score("Sync settings", "ns").unwrap();
    assert!(head > mid, "head {head} vs mid {mid}");
    // Consecutive runs beat scattered letters.
    let run = WritingApp::fuzzy_score("abc", "ab").unwrap();
    let scattered = WritingApp::fuzzy_score("aXb", "ab").unwrap();
    assert!(run > scattered, "run {run} vs scattered {scattered}");
    // The motivating case: "st" prefers a style entry over a
    // mid-word scatter in a longer title.
    let style = WritingApp::fuzzy_score("Style suggestions", "st").unwrap();
    let scattered_title = WritingApp::fuzzy_score("Export Style Guide", "st").unwrap();
    assert!(
        style > scattered_title,
        "style {style} vs scattered {scattered_title}"
    );
}

#[test]
fn paragraph_at_selects_blank_line_blocks() {
    // Two paragraphs plus a trailing blank line.
    let text = "First.\nStill first.\n\nSecond.";
    // Inside the first block.
    assert_eq!(WritingApp::paragraph_at(text, 0), (0, 19));
    assert_eq!(WritingApp::paragraph_at(text, 10), (0, 19));
    // On the blank line: just that line.
    assert_eq!(WritingApp::paragraph_at(text, 20), (20, 20));
    // Second block to end of text (clamped).
    assert_eq!(WritingApp::paragraph_at(text, 21), (21, 28));
    assert_eq!(WritingApp::paragraph_at(text, 100), (21, 28));
}

#[test]
fn toc_marker_expands_to_linked_headings() {
    let content = "# Book\n\n(toc)\n\n## One\n\nBody\n\n## Two Words\n\nMore\n";
    let blocks = WritingApp::parse_blocks(content);
    assert!(blocks
        .iter()
        .any(|b| matches!(b, Block::Heading(1, t) if t == "Contents")));
    assert!(blocks.iter().any(|b| matches!(
        b,
        Block::Bullet(t) if t == "[One](#one)"
    )));
    assert!(blocks.iter().any(|b| matches!(
        b,
        Block::Bullet(t) if t == "[Two Words](#two-words)"
    )));

    let md = WritingApp::expand_toc_markdown(content);
    assert!(md.contains("## Contents"));
    assert!(md.contains("- [One](#one)"));
    assert!(md.contains("- [Two Words](#two-words)"));
    // The leading sheet title is not repeated in its own contents.
    assert!(!md.contains("[Book](#book)"));
}

#[test]
fn toc_marker_ignored_inside_code_fences() {
    let content = "```\n(toc)\n```\n## Real\n";
    let md = WritingApp::expand_toc_markdown(content);
    assert!(md.contains("(toc)"));
    assert!(!md.contains("## Contents"));
    assert!(!WritingApp::parse_blocks(content)
        .iter()
        .any(|b| matches!(b, Block::Bullet(_))));
}

// ---- Creation dates (H3) ------------------------------------------

#[test]
fn markdown_tables_parse_with_alignment_and_rows() {
    let content = "# Doc\n\n| Name | Qty |\n| :--- | ---: |\n| A | 2 |\n| B | 3 |\n";
    let blocks = WritingApp::parse_blocks(content);
    let table = blocks
        .iter()
        .find_map(|b| match b {
            Block::Table {
                headers,
                rows,
                aligns,
            } => Some((headers, rows, aligns)),
            _ => None,
        })
        .expect("table block");
    assert_eq!(table.0, &vec!["Name".to_string(), "Qty".to_string()]);
    assert_eq!(table.1.len(), 2);
    assert_eq!(table.1[0], vec!["A".to_string(), "2".to_string()]);
    assert_eq!(table.2, &vec![ExportAlign::Left, ExportAlign::Right]);
}

#[test]
fn table_at_finds_the_table_under_the_caret_and_roundtrips() {
    let content = "# T\n\n| A | B |\n| :--- | ---: |\n| 1 | 2 |\n\nafter\n";
    let caret = content.find("1 | 2").unwrap() + 1;
    let (start, end, headers, rows, aligns) =
        WritingApp::table_at(content, caret).expect("table under caret");
    assert_eq!(headers, vec!["A".to_string(), "B".to_string()]);
    assert_eq!(rows, vec![vec!["1".to_string(), "2".to_string()]]);
    assert_eq!(aligns, vec![ExportAlign::Left, ExportAlign::Right]);
    let md = WritingApp::table_markdown(&headers, &rows, &aligns);
    assert!(md.contains("| --- | ---: |"));
    assert_eq!(
        &content[start..end],
        "| A | B |\n| :--- | ---: |\n| 1 | 2 |\n"
    );
}

#[test]
fn table_insert_command_edits_the_sheet() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let ctx = egui::Context::default();
    app.run_palette_command(&ctx, PaletteCommand::InsertTable);
    let state = app.table_editor.as_mut().expect("table editor opened");
    assert_eq!(state.headers.len(), 3);
    state.headers[0] = "Name".to_string();
    state.rows[0][0] = "A".to_string();
    app.apply_table_editor();
    let content = &app.sheets[app.selected_sheet].content;
    assert!(content.contains("| Name |"));
    assert!(content.contains("| A |"));
}

// ---- LaTeX equations (L7) -----------------------------------------

#[test]
fn latex_to_unicode_converts_common_notation() {
    assert_eq!(WritingApp::latex_to_unicode("\\frac{1}{2}"), "1/2");
    assert_eq!(WritingApp::latex_to_unicode("\\sqrt{x^2+y^2}"), "√(x²+y²)");
    assert_eq!(
        WritingApp::latex_to_unicode("\\alpha \\leq \\beta"),
        "α ≤ β"
    );
    assert_eq!(WritingApp::latex_to_unicode("\\sum_{i=1}^{n} i"), "∑ᵢ₌₁ⁿ i");
    assert_eq!(WritingApp::latex_to_unicode("\\infty"), "∞");
}

#[test]
fn display_and_inline_math_reach_blocks_and_exports() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content =
        "# Math\n\nInline $\\alpha^2 + \\beta$ text.\n\n$$\n\\frac{a}{b} \\leq \\infty\n$$\n"
            .to_string();
    let blocks = WritingApp::parse_blocks(&app.sheets[0].content);
    assert!(blocks
        .iter()
        .any(|b| matches!(b, Block::Math { text, .. } if text == "a/b ≤ ∞")));
    let para = blocks
        .iter()
        .find_map(|b| match b {
            Block::Para(t) if t.contains("Inline") => Some(t),
            _ => None,
        })
        .expect("inline paragraph");
    let plain = WritingApp::spans_plain(&WritingApp::parse_spans(para));
    assert!(plain.contains("α² + β"));

    let html = app.export_html(&[0]);
    assert!(html.contains("α² + β"));
    assert!(html.contains("class=\"math\""));
    // Markdown keeps the editable LaTeX source.
    let md = app.export_markdown(&[0]);
    assert!(md.contains("$\\alpha^2 + \\beta$"));
    // The display equation also reaches the other exporters.
    assert!(app.export_rtf(&[0]).contains("a/b"));
    let docx = app.export_docx_bytes(&[0]);
    let entries = parse_zip_deflate(&docx).expect("valid docx");
    let document = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .expect("document part");
    assert!(
        document.contains("<m:oMath"),
        "display equation reaches docx as an equation object"
    );
    assert!(document.contains("<m:f>"), "the fraction is structured");
}

// ---- Revision mode (H7) -------------------------------------------

#[test]
fn revision_mode_sets_focus_and_restores_previous_state() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.library_visible = true;
    app.sheets_visible = true;
    app.focus_mode = false;
    app.goals_visible = true;
    app.grammar.style_visible = false;
    app.history_open = false;
    app.set_revision_mode(true);
    assert!(app.revision_mode);
    assert!(!app.library_visible);
    assert!(app.sheets_visible);
    assert!(app.focus_mode);
    assert!(app.grammar.style_visible);
    assert!(!app.goals_visible);
    assert_eq!(app.pane_focus, PaneFocus::Sheets);
    app.set_revision_mode(false);
    assert!(!app.revision_mode);
    assert!(app.library_visible);
    assert!(!app.focus_mode);
    assert!(app.goals_visible);
    assert!(!app.grammar.style_visible);
}

// ---- Keyword manager (H8) -----------------------------------------

#[test]
fn focus_scope_ranges_cover_line_and_sentence() {
    let content = "First sentence. Second one!\nSecond line here.";
    let chars: Vec<char> = content.chars().collect();
    let second_start = content.find("Second one").unwrap();
    let second_char = content[..second_start].chars().count();
    let (start, end) = WritingApp::sentence_at(content, second_char + 3);
    let sentence: String = chars[start..end].iter().collect();
    assert_eq!(sentence, "Second one!");
    let (ls, le) = WritingApp::line_at(content, chars.len() - 2);
    let line: String = chars[ls..le].iter().collect();
    assert_eq!(line, "Second line here.");

    let line_range = WritingApp::focus_scope_range(content, second_char + 3, FocusScope::Line);
    let sentence_range =
        WritingApp::focus_scope_range(content, second_char + 3, FocusScope::Sentence);
    assert_eq!(line_range, (0, content.find('\n').unwrap()));
    assert_eq!(sentence_range, (start, end));
}

#[test]
fn focus_scope_persists_across_save_load() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    assert_eq!(app.focus_scope, FocusScope::Paragraph);
    app.focus_scope = FocusScope::Sentence;
    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert_eq!(loaded.focus_scope, FocusScope::Sentence);
}

// ---- Internal links and backlinks (L3/L4) -------------------------

#[test]
fn internal_links_resolve_headings_and_backlinks() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let target = app.sheets[1].id.clone();
    app.sheets[0].content =
        format!("# A\n\n## Details\n\n[go deeper](ariadne://{target}#details)\n");
    app.sheets[0].modified = SystemTime::now();
    let links = WritingApp::internal_links_in(&app.sheets[0].content);
    assert_eq!(
        links,
        vec![(
            "go deeper".to_string(),
            format!("ariadne://{target}#details")
        )]
    );
    let offset = app
        .heading_offset_in(0, "details")
        .expect("heading slug resolves");
    assert!(offset > 0);
    assert!(app.heading_offset_in(0, "missing").is_none());
    assert_eq!(app.backlinks_for(1), vec![(0, "go deeper".to_string())]);
    assert!(app.backlinks_for(0).is_empty());
    // Short form links also count.
    app.sheets[1].content = format!("# B\n\n[back](sheet:{})\n", app.sheets[0].id);
    app.sheets[1].modified = SystemTime::now();
    assert_eq!(app.backlinks_for(0), vec![(1, "back".to_string())]);
}

#[test]
fn word_count_ignores_markdown_markers() {
    let text = "# Heading\n\n- item\n\n---\n| a | b |\n|---|---|\n";
    assert_eq!(
        WritingApp::counts(text).0,
        4,
        "heading/list/table text only, no markers"
    );
    assert_eq!(WritingApp::count_line_words("##"), 0);
    assert_eq!(WritingApp::count_line_words("- [ ] task"), 1);
    assert_eq!(WritingApp::count_line_words("1. ordered"), 1);
}

#[test]
fn sheet_stats_cache_tracks_modified() {
    let mut app = sample_app();
    assert_eq!(app.sheet_metrics(0).0, 1, "# A");
    app.sheets[0].content.push_str("\n\ntwo words");
    app.sheets[0].modified = SystemTime::now();
    assert_eq!(app.sheet_metrics(0).0, 3);
    app.sheets[0].content = "# New title\n\nBody".to_string();
    app.sheets[0].modified = SystemTime::now();
    assert_eq!(app.sheet_title(0), "New title");
}
