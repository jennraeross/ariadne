//! Proofing tests.

use super::*;

/// The sheet's LaTeX survives parsing, and the exports use it: Word gets
/// a real fraction, HTML/EPUB get MathML, while the readable text stays
/// for PDF and Markdown.
/// English (any regional tag) stays on Harper; another language goes to
/// craft-proof, and a tag with no proofing language is harmless.
#[test]
fn proofing_language_routes_to_the_right_checker() {
    use std::collections::BTreeSet;
    let words = BTreeSet::new();
    for tag in ["", "en", "en-GB", "EN-us"] {
        assert!(
            matches!(
                WritingApp::grammar_checker(&words, crate::SpellDialect::American, tag),
                grammar::Checker::English { .. }
            ),
            "{tag:?} uses Harper"
        );
        assert_eq!(crate::proof_language_tag(tag), "en");
    }
    for tag in ["es", "pl", "es-MX"] {
        assert!(
            matches!(
                WritingApp::grammar_checker(&words, crate::SpellDialect::American, tag),
                grammar::Checker::Proof { .. }
            ),
            "{tag:?} uses craft-proof"
        );
    }
    assert_eq!(crate::proof_language_label("en-GB"), "English");
    assert_eq!(crate::proof_language_label("es"), "Spanish");

    // A language craft-proof has no module for must not panic when the
    // sheet is linted; it simply finds nothing.
    let mut checker = WritingApp::grammar_checker(&words, crate::SpellDialect::American, "x-none");
    let issues = checker.lint("Anything at all.", &std::collections::HashSet::new());
    assert!(issues.is_empty(), "no checker, no issues");
}

#[test]
fn dialect_changes_which_spellings_are_flagged() {
    use std::collections::BTreeSet;
    let words = BTreeSet::new();
    let text = "The colour of the theater is grey.";
    let flagged = |dialect| {
        let mut checker = grammar::Checker::new(&words, dialect);
        checker
            .lint(text, &std::collections::HashSet::new())
            .into_iter()
            .map(|i| i.covered)
            .collect::<Vec<_>>()
    };
    let us = flagged(harper_core::Dialect::American);
    assert!(us.contains(&"colour".to_string()), "US flags colour");
    assert!(us.contains(&"grey".to_string()), "US flags grey");
    assert!(!us.contains(&"theater".to_string()), "US accepts theater");
    let gb = flagged(harper_core::Dialect::British);
    assert!(gb.contains(&"theater".to_string()), "GB flags theater");
    assert!(!gb.contains(&"colour".to_string()), "GB accepts colour");
    assert!(!gb.contains(&"grey".to_string()), "GB accepts grey");

    let json = serde_json::to_string(&crate::SpellDialect::British).expect("serialises");
    assert_eq!(json, "\"British\"");
    assert_eq!(
        serde_json::from_str::<crate::SpellDialect>(&json).expect("reads"),
        crate::SpellDialect::British
    );
    assert_eq!(
        crate::SpellDialect::default(),
        crate::SpellDialect::American
    );
}

#[test]
fn grammar_refresh_caches_and_respects_toggle() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "Teh test.\n".to_string();
    // Disabled: nothing cached.
    app.grammar.enabled = false;
    WritingApp::lint_grammar_for_tests(&app.sheets, &mut app.grammar, 0);
    assert!(app.grammar.cache.get(&0).is_none());
    // Enabled: spelling issue appears and sticks in cache.
    app.grammar.enabled = true;
    WritingApp::lint_grammar_for_tests(&app.sheets, &mut app.grammar, 0);
    let cached = app.grammar.cache.get(&0).expect("lint cached");
    assert!(cached
        .issues
        .iter()
        .any(|i| i.kind == grammar::IssueKind::Spelling && i.covered == "Teh"));
    // Same content: cache entry reused, no recompute needed.
    let hash_before = cached.hash;
    WritingApp::lint_grammar_for_tests(&app.sheets, &mut app.grammar, 0);
    assert_eq!(app.grammar.cache.get(&0).unwrap().hash, hash_before);
    // New content: recomputed.
    app.sheets[0].content = "All clean here.\n".to_string();
    WritingApp::lint_grammar_for_tests(&app.sheets, &mut app.grammar, 0);
    assert!(app.grammar.cache.get(&0).unwrap().issues.is_empty());
}

#[test]
fn grammar_apply_moves_caret_and_saves() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "Teh test.\n".to_string();
    app.grammar.enabled = true;
    WritingApp::lint_grammar_for_tests(&app.sheets, &mut app.grammar, 0);
    let issue = app
        .grammar
        .cache
        .get(&0)
        .unwrap()
        .issues
        .iter()
        .find(|i| i.covered == "Teh")
        .unwrap()
        .clone();
    let suggestion = issue
        .suggestions
        .into_iter()
        .find(|s| {
            matches!(
                s,
                grammar::AppliedSuggestion::Replace(t) if t == "The"
            )
        })
        .expect("a 'The' fix");
    let ctx = egui::Context::default();
    assert!(app.apply_grammar_suggestion(&ctx, 0, issue.start, issue.end, &suggestion));
    assert_eq!(app.sheets[0].content, "The test.\n");
}

#[test]
fn grammar_dictionary_merges_across_stores() {
    let _storage = isolate_storage();
    let dir = std::env::temp_dir().join("ariadne-grammar-merge-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("library.json");
    let store = SavedLibrary {
        version: 1,
        groups: Vec::new(),
        sheets: Vec::new(),
        selection: SidebarSelection::Filter(SmartFilter::All),
        selected_sheet: 0,
        selected_sheets: Vec::new(),
        group_material: true,
        export_css: String::new(),
        export_css_name: String::new(),
        export_author: String::new(),
        export_language: "en".to_string(),
        export_cover: None,
        smart_quotes: false,
        style_guide_added: true,
        present_demo_added: true,
        style_guide_version: 0,
        attached_fonts: Vec::new(),
        attached_images: Vec::new(),
        export_format: ExportFormat::default(),
        editor_font_size: default_editor_font_size(),
        sidebars_visible: true,
        library_visible: None,
        sheets_visible: None,
        word_goal: 0,
        daily_goal: 0,
        deadline: None,
        deadline_target: 0,
        daily_words: std::collections::HashMap::new(),
        app_theme: AppTheme::default(),
        editor_font_family: None,
        present_colors: Vec::new(),
        present_font_family: None,
        present_header_font: None,
        present_body_font: None,
        present_aspect: PresentAspect::default(),
        tombstones: Vec::new(),
        sheet_order: Vec::new(),
        selection_id: None,
        selected_sheet_id: None,
        selected_sheets_ids: Vec::new(),
        icloud_dir: None,
        grammar_enabled: true,
        spell_dialect: crate::SpellDialect::American,
        proof_language: "en".to_string(),
        typewriter: false,
        focus_mode: false,
        focus_scope: FocusScope::default(),
        style_visible: false,
        created_dates: std::collections::HashMap::new(),
        group_styles: std::collections::HashMap::new(),
        keyword_styles: std::collections::HashMap::new(),
        dictionary_adds: vec!["bort".to_string()],
        dictionary_removes: vec![" Wort ".to_string()],
        dirty: false,
    };
    std::fs::write(&path, serde_json::to_string(&store).unwrap()).unwrap();
    let mut groups = Vec::new();
    let mut sheets = Vec::new();
    let mut tombs = Vec::new();
    let mut adds = std::collections::BTreeSet::from(["alpha".to_string()]);
    let mut removes = std::collections::BTreeSet::new();
    let mut created = std::collections::HashMap::new();
    let mut gstyles = std::collections::HashMap::new();
    let mut kstyles = std::collections::HashMap::new();
    let mut daily = std::collections::HashMap::new();
    let mut hashes = std::collections::HashMap::new();
    // Dictionary-only merges report no structural change but still union.
    WritingApp::merge_store_file(
        &mut groups,
        &mut sheets,
        &mut tombs,
        &mut adds,
        &mut removes,
        &mut created,
        &mut gstyles,
        &mut kstyles,
        &mut daily,
        &path,
        &mut hashes,
        "gdrive",
    );
    assert!(adds.contains("alpha") && adds.contains("bort"));
    assert!(removes.contains(" Wort "));
    assert!(!WritingApp::merge_store_file(
        &mut groups,
        &mut sheets,
        &mut tombs,
        &mut adds,
        &mut removes,
        &mut created,
        &mut gstyles,
        &mut kstyles,
        &mut daily,
        &path,
        &mut hashes,
        "gdrive",
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

/// End-to-end fix flow: type a typo, put the caret inside it, take the
/// popup's suggestion, and land on fixed text.
#[test]
fn grammar_fix_popup_repairs_typo() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();

    // Focus the editor and append a typo at the end; the caret lands
    // right after it (the flagged span's edge), which opens the fix
    // popup. Nodes are re-queried per step: holding one borrows the
    // harness.
    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .focus();
    harness.step();
    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text(" Teh");
    harness.step();

    // The lint runs on a background worker (never blocking typing),
    // so wait for the typo to be flagged before querying the popup.
    let mut flagged = false;
    for _ in 0..200 {
        harness.step();
        let st = harness.state();
        let sel = st.selected_sheet;
        if st
            .grammar
            .cache
            .get(&sel)
            .map(|c| !c.issues.is_empty())
            .unwrap_or(false)
        {
            flagged = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(flagged, "background lint never flagged the typo");

    // The fix popup offers the correction; taking it fixes the sheet.
    // The AccessKit node can lag the lint cache by a frame or two, and the
    // worker's wake can arrive late on a loaded runner.
    std::thread::sleep(std::time::Duration::from_millis(50));
    harness.run();
    wait_for_label(&mut harness, "→ The");
    let fix = harness.get_by_label("→ The");
    fix.click();
    harness.step();
    harness.step();

    let content = harness.state().sheets[harness.state().selected_sheet]
        .content
        .clone();
    assert!(
        content.ends_with("The"),
        "fix did not apply, content ends with: {content:?}",
    );
}
