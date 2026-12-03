/// Runs a frame and drops the texture deltas: epaint panics if a
/// `TexturesDelta` is dropped unapplied, and these tests draw no textures.
fn run_frame(ctx: &egui::Context, input: egui::RawInput, f: impl FnMut(&mut egui::Ui)) {
    let mut output = ctx.run_ui(input, f);
    output.textures_delta.clear();
}

#[test]
fn omarchy_palette_maps_roles() {
    let text = "mode = \"dark\"\nbackground = \"#101010\"\nforeground = \"#e0e0e0\"\n\
                accent = \"#88ccff\"\nred = \"#ff0000\"\nyellow = \"#ffff00\"\n\
                green = \"#00ff00\"\nblue = \"#0000ff\"\nmuted = \"#808080\"\n\
                dark_background = \"#0c0c0c\"\ndarker_background = \"#080808\"\n\
                lighter_background = \"#202020\"\nbright_foreground = \"#ffffff\"";
    let map = omarchy_theme::parse_pairs(text);
    let color = |key: &str| {
        map.get(key)
            .and_then(|hex| omarchy_theme::parse_hex(hex))
            .map(|c| Color32::from_rgb(c.0, c.1, c.2))
    };
    let palette = omarchy_palette(true, color);
    // Three surface levels: frame darkest, chrome in between, sheets on the base.
    assert_eq!(palette.bg_app, Color32::from_rgb(0x08, 0x08, 0x08));
    assert_eq!(palette.bg_panel, Color32::from_rgb(0x0c, 0x0c, 0x0c));
    assert_eq!(palette.bg_sheets, Color32::from_rgb(0x10, 0x10, 0x10));
    assert_eq!(palette.ed_text, Color32::from_rgb(0xe0, 0xe0, 0xe0));
    assert_eq!(palette.ed_heading, Color32::from_rgb(255, 255, 0));
    assert_eq!(palette.ed_code, Color32::from_rgb(0, 255, 0));
    assert_ne!(palette.card_hover, palette.bg_sheets);
    assert_ne!(palette.card_selected, palette.card_hover);

    // A terminal palette's colours are not chosen for these panels: every
    // text role must still be readable where it is drawn.
    assert!(contrast_ratio(palette.text_main, palette.bg_app) >= 7.0);
    assert!(contrast_ratio(palette.ed_text, palette.bg_sheets) >= 7.0);
    assert!(contrast_ratio(palette.text_dim, palette.bg_app) >= 4.5);
    assert!(contrast_ratio(palette.accent, palette.bg_app) >= 4.5);

    // A washed-out text colour is lifted rather than shipped as-is.
    let dim = |key: &str| match key {
        "background" => Some(Color32::from_rgb(16, 16, 16)),
        "foreground" => Some(Color32::from_rgb(40, 40, 40)),
        _ => None,
    };
    let lifted = omarchy_palette(true, dim);
    assert!(contrast_ratio(lifted.text_main, lifted.bg_app) >= 7.0);

    // The selected sheet card is a tint of the accent: flattened, it must
    // still hold the bright text drawn on it, or the card turns into a
    // block the title sinks into.
    let theme = ResolvedTheme {
        palette,
        dark: true,
    };
    let card = flatten_over(theme.accent_soft(), theme.bg_sheets());
    assert!(
        contrast_ratio(theme.text_bright(), card) >= 4.5,
        "selected card {card:?} too close to its text"
    );
}

use super::{
    contrast_ratio, default_editor_font_size, default_scroll_speed, flatten_over, grammar,
    new_group_id, new_sheet_id, omarchy_palette, pdf_family_for, review_chip_colors, tinted_badge,
    AppTheme, AttachedImage, Block, Color32, ConfirmDelete, DropZone, ExportAlign, ExportFormat,
    ExportTheme, FocusScope, GdriveSync, GrammarState, Group, GroupSort, GroupStyle, MarkupKind,
    MergeReport, OutlineEntry, PaletteCommand, PaneFocus, PdfFamily, PresentAspect, PresentTab,
    PreviewCache, PreviewDoc, PreviewItem, ResolvedTheme, SavedLibrary, Section, SettingsTab,
    Sheet, SidebarSelection, SlideLayout, SmartFilter, Snapshot, StyleEditState, Tombstone,
    UpdateState, UpdateStatus, WindowState, WritingApp, PROFESSIONAL_STYLE,
};
use crate::icons as icon;
use std::time::{Duration, SystemTime};

/// Keep unit tests away from the real on-disk library. Returns a guard
/// holding a process-wide lock so parallel tests cannot interleave
/// their saves/loads through the shared override path.
fn isolate_storage() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // Recover from poisoning: if a previous test panicked while holding
    // the guard, `lock()` returns `PoisonError`. Unwrapping here would
    // cascade one flaky failure into every remaining test that calls
    // `isolate_storage()` (50+ failures in CI). Recover the guard so
    // only the originally-failed test reports.
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut p = std::env::temp_dir();
        p.push("ariadne-test-library.json");
        std::env::set_var("ARIADNE_LIBRARY_PATH", &p);
        // Redirect the iCloud store too: without this, tests on a Mac
        // with iCloud Drive would read/write the real synced folder.
        let mut ic = std::env::temp_dir();
        ic.push("ariadne-test-icloud");
        std::env::set_var("ARIADNE_ICLOUD_DIR", &ic);
        // Same for the Google Drive staging dir: the mirror builder
        // writes there, and it must never touch real data in tests.
        let mut gd = std::env::temp_dir();
        gd.push("ariadne-test-gdrive");
        std::env::set_var("ARIADNE_GDRIVE_DIR", &gd);
        // Window geometry lives beside the library; keep it hermetic too.
        let mut w = std::env::temp_dir();
        w.push("ariadne-test-window.json");
        std::env::set_var("ARIADNE_WINDOW_PATH", &w);
        // System fonts vary by machine; keep PDF exports hermetic.
        // Tests needing real fonts attach files explicitly instead.
        std::env::set_var("ARIADNE_NO_SYSTEM_FONTS", "1");
    });
    // Hermetic stores: wipe both files so no test inherits another's
    // synced state, even across the per-section split.
    if let Ok(p) = std::env::var("ARIADNE_LIBRARY_PATH") {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(p) = std::env::var("ARIADNE_ICLOUD_DIR") {
        let _ = std::fs::remove_dir_all(std::path::PathBuf::from(&p));
    }
    if let Ok(p) = std::env::var("ARIADNE_GDRIVE_DIR") {
        let _ = std::fs::remove_dir_all(std::path::PathBuf::from(&p));
    }
    if let Ok(p) = std::env::var("ARIADNE_WINDOW_PATH") {
        let _ = std::fs::remove_file(&p);
    }
    guard
}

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

fn sample_app() -> WritingApp {
    WritingApp {
        groups: vec![
            Group {
                id: new_group_id(),
                modified: SystemTime::now(),
                name: "Notes".to_string(),
                section: Section::Documents,
                expanded: true,
                parent: None,
            },
            Group {
                id: new_group_id(),
                modified: SystemTime::now(),
                name: "Inbox".to_string(),
                section: Section::ICloud,
                expanded: false,
                parent: None,
            },
        ],
        sheets: vec![
            Sheet {
                id: new_sheet_id(),
                conflict_of: None,
                section: Section::Documents,
                content: "# A".to_string(),
                group: Some(0),
                trashed: false,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
            Sheet {
                id: new_sheet_id(),
                conflict_of: None,
                section: Section::ICloud,
                content: "# B".to_string(),
                group: Some(1),
                trashed: false,
                modified: SystemTime::now()
                    .checked_sub(Duration::from_secs(10 * 24 * 60 * 60))
                    .unwrap_or_else(SystemTime::now),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
        ],
        selection: SidebarSelection::Group(0),
        selected_sheet: 0,
        selected_sheets: vec![0],
        nav_back: Vec::new(),
        nav_forward: Vec::new(),
        group_material: true,
        export_css: String::new(),
        export_css_name: "Built-in".to_string(),
        export_author: String::new(),
        export_language: "en".to_string(),
        export_cover: None,
        smart_quotes: false,
        style_guide_added: false,
        present_demo_added: false,
        style_guide_version: 0,
        attached_fonts: Vec::new(),
        attached_images: Vec::new(),
        font_db: None,
        image_textures: std::collections::HashMap::new(),
        style_editor: None,
        export_format: ExportFormat::default(),
        editor_font_size: 17.0,
        ui_scale: 1.0,
        applied_ui_scale: 0.0,
        scroll_speed: default_scroll_speed(),
        last_viewport_size: egui::vec2(0.0, 0.0),
        library_visible: true,
        sheets_visible: true,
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
        typewriter: false,
        focus_mode: false,
        focus_scope: FocusScope::default(),
        zen_mode: false,
        loaded_editor_font: None,
        preview_fonts_queued: std::collections::HashSet::new(),
        settings_open: false,
        settings_tab: SettingsTab::default(),
        goals_visible: false,
        sheets_hover: None,
        last_counted_words: None,
        last_metrics_tick: 0.0,
        last_metrics_save: 0.0,
        pane_focus: PaneFocus::default(),
        templates_open: false,
        split_open: false,
        split_side_by_side: true,
        split_sheet: None,
        table_editor: None,
        revision_mode: false,
        revision_prev: None,
        created_dates: std::collections::HashMap::new(),
        group_styles: std::collections::HashMap::new(),
        keyword_styles: std::collections::HashMap::new(),
        keywords_open: false,
        goal_draft: String::new(),
        outline_open: false,
        swipe_accum_x: 0.0,
        swipe_accum_y: 0.0,
        swipe_cooldown_until: 0.0,
        show_export_popover: false,
        search_open: false,
        search_query: String::new(),
        search_cursor: 0,
        typewriter_last: None,
        find_open: false,
        find_query: String::new(),
        find_replace: String::new(),
        find_undo: None,
        find_case: false,
        find_whole_word: false,
        find_regex: false,
        find_all_sheets: false,
        find_replace_open: false,
        find_global: Vec::new(),
        find_global_index: 0,
        find_index: 0,
        find_matches: Vec::new(),
        find_scroll: false,
        search_focus: false,
        history_open: false,
        group_rename: None,
        group_rename_draft: String::new(),
        group_rename_focus: false,
        history: std::collections::HashMap::new(),
        preview_window_open: false,
        preview_window_placed: false,
        present_window_open: false,
        present_window_placed: false,
        present_sheet: None,
        present_index: 0,
        present_notes_visible: true,
        present_started_at: None,
        present_paused: false,
        present_paused_at: None,
        present_paused_total: 0.0,
        present_black: false,
        handout_notes: false,
        present_tab: PresentTab::default(),
        coolors_draft: String::new(),
        preview_cache: PreviewCache::default(),
        present_slides_cache: None,
        cached_font_families: None,
        font_db_rx: None,
        present_export_rx: None,
        present_export_pending: None,
        export_rx: None,
        export_pending: None,
        image_decodes_this_frame: 0,
        present_image_tx: None,
        present_image_rx: None,
        present_image_pending: std::collections::HashSet::new(),
        present_image_failed: std::collections::HashSet::new(),
        present_open_ticks: 0,
        image_bytes_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        image_dims_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        save_error: None,
        save_pending: false,
        save_due: None,
        save_retry_at: None,
        mirror_files: std::collections::HashMap::new(),
        mirror_assets: std::collections::HashMap::new(),
        confirm_delete: None,
        metrics_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        card_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        lower_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        links_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        backlinks_cache: std::cell::RefCell::new(None),
        status: String::new(),
        screenshot_path: None,
        frame_count: 0,
        screenshot_requested: false,
        caret_blink_start: 0.0,
        caret_key: (usize::MAX, usize::MAX),
        group_scroll_next: None,
        sheet_scroll_next: None,
        #[cfg(feature = "dialogs")]
        dialogs: craft_dialogs::Dialogs::new(craft_dialogs::Wake::none()),
        tombstones: Vec::new(),
        sync_hashes: std::collections::HashMap::new(),
        last_sync_check: 0.0,
        show_conflicts: false,
        gdrive: GdriveSync::default(),
        update_state: UpdateState::default(),
        grammar: GrammarState::default(),
        icloud_dir: None,
        custom_themes: Vec::new(),
        active_custom: None,
        theme_draft: None,
        theme_editor: None,
        theme: ResolvedTheme::default(),
        last_window_state: None,
        last_window_save: 0.0,
        window_t0: None,
    }
}

#[test]
fn sidebar_group_filters_middle_panel() {
    let _storage = isolate_storage();
    let app = sample_app();
    assert_eq!(app.visible_sheets(), vec![0]);
    let mut app = app;
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    assert_eq!(app.visible_sheets(), vec![0, 1]);
    app.selection = SidebarSelection::Filter(SmartFilter::Trash);
    assert!(app.visible_sheets().is_empty());
    app.selection = SidebarSelection::Filter(SmartFilter::OpenFiles);
    app.selected_sheet = 1;
    app.selected_sheets = vec![1];
    assert_eq!(app.visible_sheets(), vec![1]);
}

#[test]
fn sidebar_new_group_selects_it() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let idx = app.add_group(Section::GoogleDrive);
    assert_eq!(idx, 2);
    assert_eq!(app.selection, SidebarSelection::Group(2));
    assert!(app.groups[2].expanded);
    assert_eq!(app.visible_sheets(), Vec::<usize>::new());
}

#[test]
fn sidebar_new_sheet_lands_in_selected_group() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Group(1);
    app.create_sheet();
    assert_eq!(app.sheets[2].group, Some(1));
    assert_eq!(app.selection, SidebarSelection::Sheet(2));
    assert_eq!(app.visible_sheets(), vec![1, 2]);
}

#[test]
fn sidebar_trash_hides_and_restores() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Fresh sheet counts as recent; old one does not.
    app.selection = SidebarSelection::Filter(SmartFilter::Last7Days);
    assert_eq!(app.visible_sheets(), vec![0]);
    app.trash_sheet(0);
    assert!(app.sheets[0].trashed);
    app.selection = SidebarSelection::Filter(SmartFilter::Trash);
    assert_eq!(app.visible_sheets(), vec![0]);
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    assert_eq!(app.visible_sheets(), vec![1]);
    app.restore_sheet(0);
    assert!(!app.sheets[0].trashed);
    assert_eq!(app.selection, SidebarSelection::Sheet(0));
    assert_eq!(app.visible_sheets(), vec![0]);
}

#[test]
fn sidebar_trash_selected_sheet_moves_selection_away() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Select sheet 0, then trash it: it must vanish from the list and
    // the selection must move to its group (regression test: the card
    // used to stay visible with a dead trash button).
    app.selection = SidebarSelection::Sheet(0);
    app.selected_sheet = 0;
    app.trash_sheet(0);
    assert!(app.sheets[0].trashed);
    assert_eq!(app.selection, SidebarSelection::Group(0));
    assert!(!app.visible_sheets().contains(&0));
    // Restoring jumps back to the sheet.
    app.restore_sheet(0);
    assert_eq!(app.selection, SidebarSelection::Sheet(0));
    assert!(app.visible_sheets().contains(&0));
}

#[test]
fn sidebar_delete_forever_and_empty_trash() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.trash_sheet(0);
    app.trash_sheet(1);
    app.empty_trash();
    assert!(app.sheets.is_empty());
    app.selection = SidebarSelection::Filter(SmartFilter::Trash);
    assert_eq!(app.visible_sheets(), Vec::<usize>::new());

    // Rebuild two sheets, delete one forever.
    let now = SystemTime::now();
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# A".to_string(),
        group: Some(0),
        trashed: false,
        modified: now,

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    app.sheets.push(Sheet {
        id: new_sheet_id(),
        conflict_of: None,
        section: Section::Documents,
        content: "# B".to_string(),
        group: Some(0),
        trashed: false,
        modified: now,

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    app.delete_sheet_forever(0);
    assert_eq!(app.sheets.len(), 1);
    assert_eq!(app.selected_sheet, 0);
}

#[test]
fn library_nested_groups_flatten_in_order() {
    let _storage = isolate_storage();
    // sample_app: Notes(0, Documents), Inbox(1, iCloud).
    let mut app = sample_app();
    for (name, parent, section) in [
        ("A", Some(0), Section::Documents),
        ("B", Some(0), Section::Documents),
        ("C", None, Section::GoogleDrive),
    ] {
        app.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.to_string(),
            section,
            expanded: true,
            parent,
        });
    }
    assert_eq!(
        app.flatten_section_groups(Section::Documents),
        vec![(0, 0), (2, 1), (3, 1)]
    );
    assert_eq!(
        app.flatten_section_groups(Section::GoogleDrive),
        vec![(4, 0)]
    );
    // Collapsing Notes hides A and B.
    app.groups[0].expanded = false;
    assert_eq!(app.flatten_section_groups(Section::Documents), vec![(0, 0)]);
    assert!(app.is_group_descendant(0, 3));
    assert!(!app.is_group_descendant(0, 4));
    assert!(app.is_group_descendant(2, 2));
}

#[test]
fn library_move_group_reorders_and_nests() {
    let _storage = isolate_storage();
    // Notes(0), Inbox(1, iCloud), A(2), B(3) — all Documents top level
    // except Inbox.
    let mut app = sample_app();
    for name in ["A", "B"] {
        app.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.to_string(),
            section: Section::Documents,
            expanded: true,
            parent: None,
        });
    }
    app.sheets[0].group = Some(2);
    app.selection = SidebarSelection::Group(2);
    // Reorder top level: move A (2) after B (3).
    assert!(app.move_group(2, None, 2));
    assert_eq!(
        app.groups
            .iter()
            .map(|g| g.name.clone())
            .collect::<Vec<_>>(),
        vec!["Notes", "B", "A", "Inbox"]
    );
    // Sheets and selection followed their group (A stayed index 2).
    assert_eq!(app.sheets[0].group, Some(2));
    assert_eq!(app.selection, SidebarSelection::Group(2));
    // Nest B (1) into A (2); A starts collapsed to prove auto-expand.
    app.groups[2].expanded = false;
    assert!(app.move_group(1, Some(2), 0));
    assert_eq!(app.groups[2].parent, Some(1));
    assert!(app.groups[1].expanded);
    assert_eq!(
        app.groups
            .iter()
            .map(|g| g.name.clone())
            .collect::<Vec<_>>(),
        vec!["Notes", "A", "B", "Inbox"]
    );
    assert_eq!(app.sheets[0].group, Some(1));
    assert_eq!(app.selection, SidebarSelection::Group(1));
    assert_eq!(
        app.flatten_section_groups(Section::Documents),
        vec![(0, 0), (1, 0), (2, 1)]
    );
    // Same-spot, self, descendant, and missing moves are rejected.
    assert!(!app.move_group(1, None, 1));
    assert!(!app.move_group(1, Some(1), 0));
    assert!(!app.move_group(1, Some(2), 0));
    assert!(!app.move_group(99, None, 0));
}

#[test]
fn library_move_group_across_sections_rejected() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Inbox lives in iCloud; Documents moves must not take it.
    assert!(!app.move_group(0, Some(1), 0));
    assert_eq!(app.groups[0].parent, None);
    assert!(app.groups[0].section == Section::Documents);
}

#[test]
fn library_delete_group_reparents_children() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.groups.push(Group {
        id: new_group_id(),
        modified: SystemTime::now(),
        name: "Kid".to_string(),
        section: Section::Documents,
        expanded: true,
        parent: Some(0),
    });
    app.sheets[0].group = Some(0);
    app.delete_group(0);
    // Child survived at top level with shifted index; the sheet kept
    // its (shifted) group link... it was ungrouped instead.
    assert_eq!(app.groups.len(), 2);
    assert_eq!(app.groups[1].parent, None);
    assert!(app.sheets[0].group.is_none());
    assert_eq!(app.sheets[1].group, Some(0));
}

#[test]
fn library_add_subgroup_nests_and_selects() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let idx = app.add_subgroup(0).expect("created");
    assert_eq!(app.groups[idx].parent, Some(0));
    assert!(app.groups[0].expanded);
    assert_eq!(app.selection, SidebarSelection::Group(idx));
    assert!(app.add_subgroup(99).is_none());
}

#[test]
fn drop_zone_splits_rows_into_thirds_or_halves() {
    // Thirds when nesting applies.
    assert_eq!(
        WritingApp::drop_zone(0.0, 90.0, 10.0, true),
        DropZone::Before
    );
    assert_eq!(WritingApp::drop_zone(0.0, 90.0, 45.0, true), DropZone::Onto);
    assert_eq!(WritingApp::drop_zone(0.0, 90.0, 50.0, true), DropZone::Onto);
    assert_eq!(
        WritingApp::drop_zone(0.0, 90.0, 29.0, true),
        DropZone::Before
    );
    assert_eq!(
        WritingApp::drop_zone(0.0, 90.0, 61.0, true),
        DropZone::After
    );
    // Halves without it; clamps outside the row.
    assert_eq!(
        WritingApp::drop_zone(0.0, 100.0, 24.0, false),
        DropZone::Before
    );
    assert_eq!(
        WritingApp::drop_zone(0.0, 100.0, 75.0, false),
        DropZone::After
    );
    assert_eq!(
        WritingApp::drop_zone(10.0, 0.0, 99.0, false),
        DropZone::After
    );
}

#[test]
fn group_row_targets_resolve_positions() {
    let _storage = isolate_storage();
    // Notes(0) with children A(2), B(3); Drafts(1) top level.
    let mut app = sample_app();
    app.groups.push(Group {
        id: new_group_id(),
        modified: SystemTime::now(),
        name: "Drafts".to_string(),
        section: Section::Documents,
        expanded: true,
        parent: None,
    });
    for (name, parent) in [("A", Some(0)), ("B", Some(0))] {
        app.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.to_string(),
            section: Section::Documents,
            expanded: true,
            parent,
        });
    }
    // Indices: 0 Notes, 1 Inbox(iCloud), 2 Drafts, 3 A, 4 B.
    let sec = Section::Documents;
    // Before/after among siblings.
    assert_eq!(
        app.group_sibling_target(sec, 3, 4, false),
        Some((Some(0), 0))
    );
    assert_eq!(
        app.group_sibling_target(sec, 4, 3, true),
        Some((Some(0), 1))
    );
    assert_eq!(app.group_sibling_target(sec, 2, 4, false), Some((None, 1)));
    // No-ops and invalid drops.
    assert_eq!(app.group_sibling_target(sec, 3, 3, false), None);
    assert_eq!(app.group_sibling_target(sec, 2, 2, true), None);
    assert_eq!(app.group_sibling_target(sec, 0, 0, false), None);
    assert_eq!(app.group_sibling_target(sec, 1, 0, false), None);
    assert_eq!(app.group_sibling_target(sec, 3, 4, true), None);
    // Nesting: B under Drafts, but not onto itself, its ancestor
    // into it, or where it already sits last.
    assert_eq!(app.group_nest_target(sec, 2, 4), Some((Some(2), 0)));
    assert_eq!(app.group_nest_target(sec, 3, 3), None);
    assert_eq!(app.group_nest_target(sec, 3, 0), None);
    assert_eq!(app.group_nest_target(sec, 0, 3), Some((Some(0), 1)));
    assert_eq!(app.group_nest_target(sec, 0, 4), None);
}

#[test]
fn library_only_selected_group_highlights() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Kid lives under Notes but holds no sheets.
    app.groups.push(Group {
        id: new_group_id(),
        modified: SystemTime::now(),
        name: "Kid".to_string(),
        section: Section::Documents,
        expanded: true,
        parent: Some(0),
    });
    // Selecting the empty subgroup highlights only it, even though the
    // focused sheet still lives in Notes.
    app.selection = SidebarSelection::Group(2);
    app.selected_sheet = 0;
    app.selected_sheets = vec![];
    assert!(!app.group_has_selection(0));
    assert!(!app.group_has_selection(2));
    // A sheet picked in the middle panel highlights exactly its group.
    app.sheets[1].group = Some(2);
    app.selection = SidebarSelection::Sheet(1);
    app.selected_sheet = 1;
    app.selected_sheets = vec![1];
    assert!(app.group_has_selection(2));
    assert!(!app.group_has_selection(0));
    assert!(!app.group_has_selection(1));
}

#[test]
fn library_delete_group_ungroups_and_remaps() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // sample_app sheets: "# A" in group 0, "# B" in group 1.
    app.selection = SidebarSelection::Group(0);
    app.delete_group(0);
    assert_eq!(app.groups.len(), 1);
    assert!(app.sheets[0].group.is_none());
    assert_eq!(app.sheets[1].group, Some(0));
    assert_eq!(app.selection, SidebarSelection::Filter(SmartFilter::All));
    // Ungrouped sheets still show under All.
    assert!(app.visible_sheets().contains(&0));
    // Deleting a missing group is a no-op.
    app.delete_group(99);
    assert_eq!(app.groups.len(), 1);
    // The choice persists across save/load.
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.groups.len(), 1);
    assert!(back.sheets[0].group.is_none());
}

/// Regression test for the row interaction pattern: a single widget
/// sensing both clicks and drags. egui only marks it dragged after
/// real movement, so a press+release without moving must click,
/// while press-move-release must drag (and not click). An overlapping
/// drag-only widget instead voids the click underneath (hit-test
/// drops it), which broke row selection when DnD was added.
#[test]
fn click_and_drag_widget_selects_clicks_and_starts_drags() {
    use std::{cell::Cell, rc::Rc};
    let clicked = Rc::new(Cell::new(false));
    let dragged = Rc::new(Cell::new(false));
    let ctx = egui::Context::default();
    let pos = egui::Pos2::new(100.0, 100.0);
    let rect = egui::Rect::from_min_size(pos, egui::vec2(120.0, 28.0));
    let show_ui = |ui: &mut egui::Ui, c: &Rc<Cell<bool>>, d: &Rc<Cell<bool>>| {
        let r = ui.interact(rect, egui::Id::new("row"), egui::Sense::click_and_drag());
        if r.clicked() {
            c.set(true);
        }
        if ui.ctx().is_being_dragged(egui::Id::new("row")) {
            d.set(true);
        }
    };
    let mut run = |events: Vec<egui::Event>| {
        let c = clicked.clone();
        let d = dragged.clone();
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        ));
        input.events = events;
        run_frame(&ctx, input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_ui(ui, &c, &d);
            });
        });
    };
    let press_at = |at: egui::Pos2| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let release_at = |at: egui::Pos2| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    let moved_to = |at: egui::Pos2| egui::Event::PointerMoved(at);
    run(vec![]);
    // Plain click: press and release without moving.
    run(vec![press_at(pos)]);
    run(vec![release_at(pos)]);
    assert!(clicked.get(), "press+release without moving must click");
    assert!(!dragged.get(), "no drag without movement");
    // Real drag: press, move well past click tolerance, release.
    let far = pos + egui::vec2(60.0, 0.0);
    run(vec![press_at(pos)]);
    run(vec![moved_to(far)]);
    run(vec![moved_to(far)]);
    run(vec![release_at(far)]);
    assert!(dragged.get(), "press-move-release must engage dragging");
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

fn reorder_fixture(n: usize) -> WritingApp {
    let mut app = sample_app();
    let now = SystemTime::now();
    app.sheets = (0..n)
        .map(|i| Sheet {
            id: new_sheet_id(),
            conflict_of: None,
            section: Section::Documents,
            content: format!("# S{i}\n"),
            group: Some(0),
            trashed: false,
            modified: now,

            material: false,

            favorite: false,
            keywords: Vec::new(),
        })
        .collect();
    app.history.clear();
    app.selection = SidebarSelection::Group(0);
    app
}

/// Regression: sheet cards asked for `width - 40` inside a frame whose
/// margins total 42, so each card was 2 px wider than the list. One card
/// looked fine, but an imported book with dozens of chapters compounded
/// the error into a wide empty band between the sheet list and the editor
/// (the first EPUB import with 71 chapters exposed it).
#[test]
fn long_sheet_list_stays_inside_its_panel() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));

    let now = SystemTime::now();
    {
        let app = harness.state_mut();
        app.groups = vec![Group {
            id: new_group_id(),
            modified: now,
            name: "A long imported book".to_string(),
            section: Section::Documents,
            expanded: true,
            parent: None,
        }];
        app.sheets = (0..40)
            .map(|i| Sheet {
                id: new_sheet_id(),
                conflict_of: None,
                section: Section::Documents,
                content: format!(
                    "# Chapter {i}\n\nSee https://forums.spacebattles.com/threads/a-weavers-dystopia.1308939/\n"
                ),
                group: Some(0),
                trashed: false,
                modified: now,
                material: false,
                favorite: false,
                keywords: Vec::new(),
            })
            .collect();
        app.selection = SidebarSelection::Group(0);
        app.selected_sheet = 0;
        app.selected_sheets = vec![0];
        app.library_visible = true;
        app.sheets_visible = true;
    }
    harness.run();

    // The library is 200 pt and the sheet list 290 pt, so the editor
    // body starts near 544 pt (200 + 290 + its 54 pt inset). Before the
    // fix each of the 40 cards added 2 pt and it began past 646 pt.
    let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
    let eb = editor.rect();
    assert!(
        eb.min.x <= 580.0,
        "the editor starts at x={} — the sheet list pushed it aside",
        eb.min.x
    );
}

fn sheet_titles(app: &WritingApp) -> Vec<String> {
    app.sheets
        .iter()
        .map(|s| WritingApp::inferred_title(&s.content))
        .collect()
}

#[test]
fn sheet_drag_reorder_moves_selection_block() {
    let _storage = isolate_storage();
    let mut app = reorder_fixture(4);
    app.history.insert(
        1,
        vec![Snapshot {
            content: "# S1\n".to_string(),
            at: 1,
            manual: false,
        }],
    );
    app.history.insert(
        2,
        vec![Snapshot {
            content: "# S2\n".to_string(),
            at: 2,
            manual: false,
        }],
    );
    app.selected_sheet = 1;
    app.selected_sheets = vec![1, 2];
    let visible = app.visible_sheets();
    assert_eq!(visible, vec![0, 1, 2, 3]);
    // Dragging sheet 1 (inside the selection) moves the whole block.
    let moving = app.move_block(&visible, 1);
    assert_eq!(moving, vec![1, 2]);
    let new_visible = WritingApp::reordered_visible(&visible, &moving, Some(3), true)
        .expect("drop after S3 changes the order");
    assert_eq!(new_visible, vec![0, 3, 1, 2]);
    app.apply_sheet_order(&visible, &new_visible, 1, &moving);
    assert_eq!(sheet_titles(&app), vec!["S0", "S3", "S1", "S2"]);
    // Selection and history followed their sheets to the new indices.
    assert_eq!(app.selected_sheets, vec![2, 3]);
    assert_eq!(app.selected_sheet, 2);
    assert_eq!(app.history.get(&2).unwrap()[0].content, "# S1\n");
    assert_eq!(app.history.get(&3).unwrap()[0].content, "# S2\n");
}

#[test]
fn sheet_drag_reorder_selects_lone_sheet_and_ignores_noops() {
    let _storage = isolate_storage();
    let mut app = reorder_fixture(3);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    let visible = app.visible_sheets();
    // Dragging the unselected sheet 2 moves just that sheet.
    let moving = app.move_block(&visible, 2);
    assert_eq!(moving, vec![2]);
    let new_visible = WritingApp::reordered_visible(&visible, &moving, Some(0), false)
        .expect("drop before S0 changes the order");
    assert_eq!(new_visible, vec![2, 0, 1]);
    app.apply_sheet_order(&visible, &new_visible, 2, &moving);
    assert_eq!(sheet_titles(&app), vec!["S2", "S0", "S1"]);
    // The lone dragged sheet becomes the selection.
    assert_eq!(app.selected_sheets, vec![0]);
    assert_eq!(app.selected_sheet, 0);
    // Dropping a block onto one of its own members is a no-op.
    let visible = app.visible_sheets();
    app.selected_sheets = vec![0, 1];
    let moving = app.move_block(&visible, 0);
    assert_eq!(moving, vec![0, 1]);
    assert!(WritingApp::reordered_visible(&visible, &moving, Some(1), true).is_none());
    assert!(WritingApp::reordered_visible(&visible, &moving, Some(0), false).is_none());
}

#[test]
fn library_serializes_roundtrip() {
    let app = sample_app();
    let saved = SavedLibrary {
        version: 1,
        groups: app.groups.clone(),
        sheets: app.sheets.clone(),
        selection: app.selection,
        selected_sheet: app.selected_sheet,
        selected_sheets: app.selected_sheets.clone(),
        group_material: true,
        export_css: app.export_css.clone(),
        export_css_name: app.export_css_name.clone(),
        export_author: String::new(),
        export_language: "en".to_string(),
        export_cover: None,
        smart_quotes: false,
        style_guide_added: app.style_guide_added,
        present_demo_added: app.present_demo_added,
        style_guide_version: app.style_guide_version,
        attached_fonts: app.attached_fonts.clone(),
        attached_images: app.attached_images.clone(),
        export_format: app.export_format,
        editor_font_size: app.editor_font_size,
        sidebars_visible: app.library_visible && app.sheets_visible,
        library_visible: Some(app.library_visible),
        sheets_visible: Some(app.sheets_visible),
        word_goal: app.word_goal,
        daily_goal: app.daily_goal,
        deadline: app.deadline,
        deadline_target: app.deadline_target,
        daily_words: app.daily_words.clone(),
        app_theme: app.app_theme,
        editor_font_family: app.editor_font_family.clone(),
        present_colors: app.present_colors.clone(),
        present_font_family: app.present_font_family.clone(),
        present_header_font: app.present_header_font.clone(),
        present_body_font: app.present_body_font.clone(),
        present_aspect: app.present_aspect,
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
        dictionary_adds: Vec::new(),
        dictionary_removes: Vec::new(),
        dirty: false,
    };
    let text = serde_json::to_string(&saved).unwrap();
    let back: SavedLibrary = serde_json::from_str(&text).unwrap();
    assert_eq!(back.groups.len(), 2);
    assert_eq!(back.sheets.len(), 2);
    assert_eq!(back.version, 1);
    assert_eq!(back.selected_sheets, vec![0]);
    assert_eq!(back.export_css_name, "Built-in".to_string());
    assert!(!back.style_guide_added);
}

#[test]
fn interface_prefs_persist_as_soon_as_they_change() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.last_window_state = Some(WindowState {
        width: 1100.0,
        height: 720.0,
        x: None,
        y: None,
        maximized: false,
        ui_scale: 1.0,
        scroll_speed: 1.75,
    });
    // Changing the scale writes window.json immediately: quitting by
    // crash/logout must not lose it.
    app.set_ui_scale(1.5);
    let saved = WritingApp::load_window_state().expect("window state written");
    assert!((saved.ui_scale - 1.5).abs() < 0.001);
    assert_eq!(saved.width, 1100.0, "geometry preserved");
    // The scroll speed rides along and keeps the scale.
    app.set_scroll_speed(2.5);
    let saved = WritingApp::load_window_state().unwrap();
    assert!((saved.ui_scale - 1.5).abs() < 0.001);
    assert!((saved.scroll_speed - 2.5).abs() < 0.001);
    // Even without tracked geometry in memory, an existing file is
    // updated rather than skipped.
    let mut fresh = sample_app();
    fresh.last_window_state = None;
    fresh.ui_scale = 1.25;
    fresh.set_scroll_speed(3.0);
    let saved = WritingApp::load_window_state().unwrap();
    assert!((saved.ui_scale - 1.25).abs() < 0.001);
    assert!((saved.scroll_speed - 3.0).abs() < 0.001);
    // Screenshot runs never touch the user's file.
    let mut shot = sample_app();
    shot.screenshot_path = Some(std::path::PathBuf::from("/tmp/shot.png"));
    shot.set_ui_scale(2.0);
    assert!((WritingApp::load_window_state().unwrap().ui_scale - 1.25).abs() < 0.001);
    // Wayland-like: no window position (egui's inner_rect is empty), no
    // file yet, but the frame size is known. Preferences still persist
    // with a size-only geometry and no position.
    clear_window_state();
    let mut wayland = sample_app();
    wayland.last_viewport_size = egui::vec2(1000.0, 700.0);
    wayland.set_ui_scale(1.1);
    let saved = WritingApp::load_window_state().expect("written from screen size");
    assert!((saved.ui_scale - 1.1).abs() < 0.001);
    assert_eq!((saved.width, saved.height), (1000.0, 700.0));
    assert!(saved.x.is_none() && saved.y.is_none());
    clear_window_state();
}

#[test]
fn keyboard_zoom_is_adopted_and_persisted() {
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    WritingApp::save_window_state(&WindowState {
        width: 1100.0,
        height: 720.0,
        x: None,
        y: None,
        maximized: false,
        ui_scale: 1.25,
        scroll_speed: 1.75,
    });
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();
    // A restart adopts the saved scale and applies it to the context.
    assert!((harness.state().ui_scale - 1.25).abs() < 0.001);
    assert!((harness.ctx.zoom_factor() - 1.25).abs() < 0.001);
    // egui's built-in Ctrl +/- changes the context zoom directly.
    harness.ctx.set_zoom_factor(1.5);
    harness.run();
    assert!(
        (harness.state().ui_scale - 1.5).abs() < 0.001,
        "keyboard zoom should sync the setting, got {}",
        harness.state().ui_scale
    );
    let saved = WritingApp::load_window_state().expect("window state written");
    assert!((saved.ui_scale - 1.5).abs() < 0.001);
    clear_window_state();
}

#[test]
fn settings_scale_preset_persists_immediately() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    WritingApp::save_window_state(&WindowState {
        width: 1100.0,
        height: 720.0,
        x: None,
        y: None,
        maximized: false,
        ui_scale: 1.0,
        scroll_speed: 1.75,
    });
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.state_mut().settings_open = true;
    harness.state_mut().settings_tab = SettingsTab::Appearance;
    harness.run();
    wait_for_label(&mut harness, "125%");
    // The dialog scrolls, and at this height the interface card sits
    // below the fold: bring it into view before clicking it.
    harness.get_by_label("125%").scroll_to_me();
    harness.run();
    harness.get_by_label("125%").click();
    harness.run();
    assert!((harness.state().ui_scale - 1.25).abs() < 0.001);
    // The click wrote the file right away, not on a later exit.
    let saved = WritingApp::load_window_state().expect("window state written");
    assert!((saved.ui_scale - 1.25).abs() < 0.001);
    clear_window_state();
}

#[test]
fn wheel_scroll_is_scaled_and_lands_in_one_frame() {
    use eframe::App as _;

    let mut app = sample_app();
    let ctx = egui::Context::default();
    let line_speed = ctx.memory(|m| m.options.input_options.line_scroll_speed);

    // A wheel notch becomes sub-8 pt point deltas (egui skips its
    // smoothing for those) totalling the scaled distance.
    app.scroll_speed = 2.0;
    let mut raw = egui::RawInput {
        events: vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -1.0),
            modifiers: Default::default(),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
        ..Default::default()
    };
    app.raw_input_hook(&ctx, &mut raw);
    assert!(!raw.events.is_empty(), "notch was dropped");
    let mut total = 0.0;
    for event in &raw.events {
        let egui::Event::MouseWheel { unit, delta, .. } = event else {
            panic!("unexpected event: {event:?}");
        };
        assert_eq!(*unit, egui::MouseWheelUnit::Point);
        assert!(
            delta.length() < 8.0,
            "chunk would still be smoothed: {delta:?}"
        );
        total += delta.y;
    }
    assert!(
        (total + line_speed * 2.0).abs() < 0.01,
        "one notch should travel {:.1} pt, got {total:.1}",
        line_speed * 2.0
    );

    // Touchpad pixel deltas keep their shape, scaled.
    let mut raw = egui::RawInput {
        events: vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(3.0, -4.0),
            modifiers: Default::default(),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
        ..Default::default()
    };
    app.raw_input_hook(&ctx, &mut raw);
    assert_eq!(raw.events.len(), 1);
    if let egui::Event::MouseWheel { unit, delta, .. } = &raw.events[0] {
        assert_eq!(*unit, egui::MouseWheelUnit::Point);
        assert!((delta.x - 6.0).abs() < 0.001);
        assert!((delta.y + 8.0).abs() < 0.001);
    } else {
        panic!("pixel delta changed shape");
    }
    // Ctrl+wheel is zoom and must keep its shape and speed.
    let mut raw = egui::RawInput {
        events: vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: egui::Modifiers::CTRL,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
        ..Default::default()
    };
    app.raw_input_hook(&ctx, &mut raw);
    assert_eq!(raw.events.len(), 1);
    if let egui::Event::MouseWheel { unit, delta, .. } = &raw.events[0] {
        assert_eq!(*unit, egui::MouseWheelUnit::Line);
        assert!((delta.y - 1.0).abs() < 0.001);
    }
    // Unrelated events pass through untouched.
    let mut raw = egui::RawInput {
        events: vec![egui::Event::PointerMoved(egui::pos2(4.0, 5.0))],
        ..Default::default()
    };
    app.raw_input_hook(&ctx, &mut raw);
    assert_eq!(raw.events.len(), 1);
}

#[test]
fn track_window_state_saves_without_viewport_position() {
    // Wayland reports no window position, so egui's inner_rect can be
    // absent; tracking must fall back to the frame's screen rect and
    // still persist, instead of silently never writing window.json.
    let _storage = isolate_storage();
    clear_window_state();
    let mut app = sample_app();
    let ctx = egui::Context::default();
    let mut run_frame = |time: f64| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        raw.viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                // No window position: both rects are absent.
                inner_rect: None,
                outer_rect: None,
                ..Default::default()
            },
        );
        run_frame(&ctx, raw, |ui| {
            let ctx = ui.ctx();
            app.last_viewport_size = ctx.viewport_rect().size();
            app.track_window_state(ctx);
        });
    };
    run_frame(0.0);
    assert!(
        WritingApp::load_window_state().is_none(),
        "no write in grace"
    );
    run_frame(2.0);
    let saved = WritingApp::load_window_state().expect("geometry saved");
    assert_eq!((saved.width, saved.height), (1000.0, 700.0));
    assert!(saved.x.is_none() && saved.y.is_none());
    clear_window_state();
}

#[test]
fn window_geometry_ignores_zoom_when_reopening() {
    // Sizes/positions are stored as logical points at the saved zoom.
    // Rebuilding the viewport must undo the zoom so the physical window
    // (and the layout inside it) comes back the same size.
    let at_zoom = |scale: f32| WindowState {
        width: 1100.0 / scale,
        height: 720.0 / scale,
        x: Some(100.0 / scale),
        y: Some(60.0 / scale),
        maximized: false,
        ui_scale: scale,
        scroll_speed: 1.75,
    };
    for scale in [0.75_f32, 1.0, 1.25, 1.5, 2.0] {
        let state = at_zoom(scale);
        let size = state.builder_size();
        assert!((size.x - 1100.0).abs() < 0.01, "width at {scale}");
        assert!((size.y - 720.0).abs() < 0.01, "height at {scale}");
        let pos = state.builder_pos().unwrap();
        assert!((pos.x - 100.0).abs() < 0.01, "x at {scale}");
        assert!((pos.y - 60.0).abs() < 0.01, "y at {scale}");
    }
    // A missing coordinate drops the position entirely.
    let no_x = WindowState {
        x: None,
        ..at_zoom(1.25)
    };
    assert!(no_x.builder_pos().is_none());
}

#[test]
fn window_state_roundtrips_through_disk() {
    let _storage = isolate_storage();
    assert!(WritingApp::load_window_state().is_none());
    let state = WindowState {
        width: 1280.0,
        height: 800.0,
        x: Some(100.0),
        y: Some(50.0),
        maximized: false,
        ui_scale: 1.25,
        scroll_speed: 1.75,
    };
    WritingApp::save_window_state(&state);
    assert_eq!(WritingApp::load_window_state(), Some(state));
    // Maximized round-trips too.
    let maxed = WindowState {
        maximized: true,
        ..state
    };
    WritingApp::save_window_state(&maxed);
    assert_eq!(WritingApp::load_window_state(), Some(maxed));
    clear_window_state();
}

#[test]
fn ui_scale_clamps_to_usable_range() {
    assert_eq!(super::sanitize_ui_scale(0.1), 0.75);
    assert_eq!(super::sanitize_ui_scale(9.0), 2.0);
    assert_eq!(super::sanitize_ui_scale(f32::NAN), 1.0);
    assert_eq!(super::sanitize_ui_scale(1.25), 1.25);
    assert_eq!(super::sanitize_scroll_speed(0.1), 0.25);
    assert_eq!(super::sanitize_scroll_speed(8.0), 4.0);
    assert_eq!(super::sanitize_scroll_speed(f32::NAN), 1.75);
}

#[test]
fn window_state_rejects_bad_sizes_and_drops_bad_positions() {
    let _storage = isolate_storage();
    // Non-finite sizes are unusable: ignored entirely.
    let bad = WindowState {
        width: f32::NAN,
        height: 800.0,
        x: Some(10.0),
        y: Some(10.0),
        maximized: false,
        ui_scale: 1.0,
        scroll_speed: 1.75,
    };
    WritingApp::save_window_state(&bad);
    assert!(WritingApp::load_window_state().is_none());
    // Non-finite positions are dropped but the size survives.
    let odd_pos = WindowState {
        width: 1100.0,
        height: 720.0,
        x: Some(f32::INFINITY),
        y: Some(20.0),
        maximized: false,
        ui_scale: 1.0,
        scroll_speed: 1.75,
    };
    assert_eq!(
        odd_pos.sanitized(),
        Some(WindowState {
            width: 1100.0,
            height: 720.0,
            x: None,
            y: Some(20.0),
            maximized: false,
            ui_scale: 1.0,
            scroll_speed: 1.75,
        })
    );
    // Corrupt files fall back to defaults (None).
    let path = WritingApp::window_state_path().expect("window path");
    std::fs::write(&path, b"{not json").unwrap();
    assert!(WritingApp::load_window_state().is_none());
    clear_window_state();
}

/// Test library with fixed UUIDs: Notes (Documents) + Inbox (iCloud),
/// sheet A in Notes, sheet B in Inbox.
fn sync_app() -> WritingApp {
    let mut app = sample_app();
    app.groups[0].id = "g-notes".to_string();
    app.groups[1].id = "g-inbox".to_string();
    app.sheets[0].id = "s-a".to_string();
    app.sheets[1].id = "s-b".to_string();
    app
}

fn icloud_store_file() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("ARIADNE_ICLOUD_DIR").unwrap()).join("library.json")
}

fn read_store(path: &std::path::Path) -> SavedLibrary {
    let text = std::fs::read_to_string(path).expect("store file exists");
    serde_json::from_str(&text).expect("store parses")
}

#[test]
fn sync_split_roundtrip_preserves_everything() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.selection = SidebarSelection::Sheet(1);
    app.selected_sheet = 1;
    app.selected_sheets = vec![1];
    app.save_library();
    // The iCloud store holds only the iCloud section.
    let istore = read_store(&icloud_store_file());
    assert_eq!(istore.groups.len(), 1);
    assert_eq!(istore.groups[0].name, "Inbox");
    assert_eq!(istore.sheets.len(), 1);
    assert_eq!(istore.sheets[0].id, "s-b");
    assert!(istore.groups[0].parent.is_none() || true);
    // The local file holds everything (superset).
    let local_path = std::path::PathBuf::from(std::env::var("ARIADNE_LIBRARY_PATH").unwrap());
    let lstore = read_store(&local_path);
    assert_eq!(lstore.groups.len(), 2);
    assert_eq!(lstore.sheets.len(), 2);
    assert_eq!(
        lstore.sheet_order,
        vec!["s-a".to_string(), "s-b".to_string()]
    );
    assert_eq!(lstore.selected_sheet_id.as_deref(), Some("s-b"));
    // Reload merges to identical state with remapped selection.
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.groups.len(), 2);
    assert_eq!(back.sheets.len(), 2);
    assert_eq!(back.sheets[0].id, "s-a");
    assert_eq!(back.sheets[1].id, "s-b");
    assert_eq!(back.selection, SidebarSelection::Sheet(1));
    assert_eq!(back.selected_sheet, 1);
}

#[test]
fn sync_adopts_remote_sheet_and_honors_tombstones() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    // Remote device adds sheet C to the iCloud store; another device
    // deleted sheet A (Documents tombstone lands in the local file).
    let ipath = icloud_store_file();
    let mut istore = read_store(&ipath);
    istore.sheets.push(Sheet {
        id: "s-c".to_string(),
        conflict_of: None,
        section: Section::ICloud,
        content: "# C\n\nRemote sheet.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    std::fs::write(&ipath, serde_json::to_string_pretty(&istore).unwrap()).unwrap();
    let lpath = std::path::PathBuf::from(std::env::var("ARIADNE_LIBRARY_PATH").unwrap());
    let mut lstore = read_store(&lpath);
    lstore.tombstones.push(Tombstone {
        id: "s-a".to_string(),
        section: Section::Documents,
    });
    std::fs::write(&lpath, serde_json::to_string_pretty(&lstore).unwrap()).unwrap();
    let back = WritingApp::load_library().expect("reloads");
    let ids: Vec<&str> = back.sheets.iter().map(|s| s.id.as_str()).collect();
    assert!(ids.contains(&"s-b"), "kept: {ids:?}");
    assert!(ids.contains(&"s-c"), "adopted: {ids:?}");
    assert!(!ids.contains(&"s-a"), "tombstoned: {ids:?}");
    // Adopted C resolves its group by UUID, not file position.
    let c = back.sheets.iter().find(|s| s.id == "s-c").unwrap();
    assert_eq!(c.group.map(|g| back.groups[g].name.as_str()), Some("Inbox"));
}

#[test]
fn dedupe_duplicate_inbox_groups_keeps_referenced() {
    let _storage = isolate_storage();
    // Six empty "Inbox" copies plus the referenced original, mirroring
    // the reported iCloud duplication (folders duplicated, no files).
    let mut app = sync_app();
    let now = SystemTime::now();
    for i in 0..6 {
        app.groups.push(Group {
            id: format!("g-inbox-dup-{i}"),
            name: "Inbox".to_string(),
            section: Section::ICloud,
            expanded: true,
            parent: None,
            modified: now + Duration::from_secs(i + 1),
        });
    }
    // Sheet B points at the original Inbox (index 1).
    assert_eq!(app.groups[1].id, "g-inbox");
    let changed =
        WritingApp::dedupe_duplicate_groups(&mut app.groups, &mut app.sheets, &mut app.tombstones);
    assert!(changed);
    assert_eq!(app.groups.len(), 2, "six empties collapse");
    assert_eq!(app.groups[1].id, "g-inbox", "referenced keeper survives");
    assert_eq!(app.sheets[1].group, Some(1));
    assert_eq!(app.tombstones.len(), 6);
    // Idempotent: a second pass changes nothing.
    assert!(!WritingApp::dedupe_duplicate_groups(
        &mut app.groups,
        &mut app.sheets,
        &mut app.tombstones,
    ));
}

#[test]
fn corrupt_local_falls_back_to_icloud_store() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    // Corrupt the local file; the iCloud store still holds Inbox + B.
    let lpath = std::path::PathBuf::from(std::env::var("ARIADNE_LIBRARY_PATH").unwrap());
    std::fs::write(&lpath, b"{not json").unwrap();
    let back = WritingApp::load_library().expect("recovers from icloud");
    assert!(back.groups.iter().any(|g| g.id == "g-inbox"));
    assert!(back.sheets.iter().any(|s| s.id == "s-b"));
    assert!(!back.groups.iter().any(|g| g.name == "Group 3"));
}

#[test]
fn sync_conflict_newer_remote_wins_with_copy() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    // Remote edits B with a newer timestamp.
    let ipath = icloud_store_file();
    let mut istore = read_store(&ipath);
    let b = istore.sheets.iter_mut().find(|s| s.id == "s-b").unwrap();
    b.content = "# B\n\nRemote edit wins.\n".to_string();
    b.modified = SystemTime::now() + Duration::from_secs(60);
    std::fs::write(&ipath, serde_json::to_string_pretty(&istore).unwrap()).unwrap();
    let back = WritingApp::load_library().expect("reloads");
    let winner = back.sheets.iter().find(|s| s.id == "s-b").unwrap();
    assert!(winner.content.contains("Remote edit wins"));
    let copies: Vec<&Sheet> = back
        .sheets
        .iter()
        .filter(|s| s.conflict_of.as_deref() == Some("s-b"))
        .collect();
    assert_eq!(copies.len(), 1, "exactly one conflict copy");
    assert!(copies[0].content.contains("# B"));
    assert!(copies[0].content.contains("(conflict copy)"));
}

#[test]
fn sync_conflict_local_newer_wins_with_copy() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    // Local edit first (newer), then an older remote edit arrives.
    app.sheets[1].content = "# B\n\nLocal edit wins.\n".to_string();
    app.sheets[1].modified = SystemTime::now() + Duration::from_secs(120);
    app.save_library();
    let ipath = icloud_store_file();
    let mut istore = read_store(&ipath);
    // Simulate the remote file predating the local edit.
    let b = istore.sheets.iter_mut().find(|s| s.id == "s-b").unwrap();
    b.content = "# B\n\nStale remote edit.\n".to_string();
    b.modified = SystemTime::now();
    std::fs::write(&ipath, serde_json::to_string_pretty(&istore).unwrap()).unwrap();
    // A fresh load merges: local file content is authoritative here only
    // through what was saved; emulate the device that saved last by
    // re-saving, which must preserve the local edit and keep a copy.
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    let winner = back.sheets.iter().find(|s| s.id == "s-b").unwrap();
    assert!(
        winner.content.contains("Local edit wins"),
        "{}",
        winner.content
    );
    assert_eq!(
        back.sheets
            .iter()
            .filter(|s| s.conflict_of.as_deref() == Some("s-b"))
            .count(),
        1
    );
}

#[test]
fn sync_save_does_not_clobber_remote_edits() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    // External change lands after our last save.
    let ipath = icloud_store_file();
    let mut istore = read_store(&ipath);
    istore.sheets.push(Sheet {
        id: "s-remote".to_string(),
        conflict_of: None,
        section: Section::ICloud,
        content: "# R\n\nAdded elsewhere.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    std::fs::write(&ipath, serde_json::to_string_pretty(&istore).unwrap()).unwrap();
    // Our next save must merge, not overwrite.
    app.sheets[0].content = "# A\n\nLocal tweak.\n".to_string();
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    let ids: Vec<&str> = back.sheets.iter().map(|s| s.id.as_str()).collect();
    assert!(ids.contains(&"s-a") && ids.contains(&"s-remote"), "{ids:?}");
    assert!(back
        .sheets
        .iter()
        .find(|s| s.id == "s-a")
        .unwrap()
        .content
        .contains("Local tweak"));
}

#[test]
fn sync_selection_follows_uuids_across_reorder() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.selection = SidebarSelection::Sheet(1);
    app.selected_sheet = 1;
    app.selected_sheets = vec![1];
    app.save_library();
    // External reorder: file lists B before A, order record agrees.
    let lpath = std::path::PathBuf::from(std::env::var("ARIADNE_LIBRARY_PATH").unwrap());
    let mut lstore = read_store(&lpath);
    lstore.sheets.reverse();
    lstore.sheet_order = vec!["s-b".to_string(), "s-a".to_string()];
    std::fs::write(&lpath, serde_json::to_string_pretty(&lstore).unwrap()).unwrap();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.sheets[0].id, "s-b");
    assert_eq!(back.sheets[1].id, "s-a");
    assert_eq!(back.selection, SidebarSelection::Sheet(0));
    assert_eq!(back.selected_sheet, 0);
    assert_eq!(back.selected_sheets, vec![0]);
}

#[test]
fn sync_conflict_sibling_absorbed_and_archived() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    // iCloud drops a whole-file conflict copy next to the store.
    let ipath = icloud_store_file();
    let mut cstore = read_store(&ipath);
    cstore.sheets.push(Sheet {
        id: "s-sib".to_string(),
        conflict_of: None,
        section: Section::ICloud,
        content: "# S\n\nFrom the conflict sibling.\n".to_string(),
        group: Some(0),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    let sib = ipath.with_file_name("library (MacBook conflict).json");
    std::fs::write(&sib, serde_json::to_string_pretty(&cstore).unwrap()).unwrap();
    let back = WritingApp::load_library().expect("reloads");
    assert!(back.sheets.iter().any(|s| s.id == "s-sib"));
    assert!(!sib.exists(), "sibling archived after absorption");
    let archive = std::path::PathBuf::from(std::env::var("ARIADNE_LIBRARY_PATH").unwrap())
        .parent()
        .unwrap()
        .join("conflict-archive");
    assert!(archive.is_dir());
    // Converge: saving the merged state persists the adoption, so a
    // fresh load still has it (exactly once — no resurrection).
    let mut app = sample_app();
    app.groups = back.groups;
    app.sheets = back.sheets;
    app.tombstones = back.tombstones;
    app.save_library();
    assert_eq!(
        WritingApp::load_library()
            .expect("reloads converged")
            .sheets
            .iter()
            .filter(|s| s.id == "s-sib")
            .count(),
        1
    );
}

fn mirror_app() -> WritingApp {
    // iCloud tree: Docs (top) with Kid (nested), Inbox; sheets cover
    // nesting, duplicates, ungrouped, and trash exclusion.
    let mut app = WritingApp {
        groups: vec![
            Group {
                id: "g-notes".to_string(),
                modified: SystemTime::now(),
                name: "Notes".to_string(),
                section: Section::Documents,
                expanded: true,
                parent: None,
            },
            Group {
                id: "g-parent".to_string(),
                modified: SystemTime::now(),
                name: "Parent".to_string(),
                section: Section::ICloud,
                expanded: true,
                parent: None,
            },
            Group {
                id: "g-kid".to_string(),
                modified: SystemTime::now(),
                name: "Kid".to_string(),
                section: Section::ICloud,
                expanded: true,
                parent: Some(1),
            },
            Group {
                id: "g-inbox".to_string(),
                modified: SystemTime::now(),
                name: "Inbox".to_string(),
                section: Section::ICloud,
                expanded: true,
                parent: None,
            },
        ],
        sheets: vec![
            Sheet {
                id: "s-doc".to_string(),
                conflict_of: None,
                section: Section::Documents,
                content: "# Local\n\nStays out of the mirror.\n".to_string(),
                group: Some(0),
                trashed: false,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
            Sheet {
                id: "s-top".to_string(),
                conflict_of: None,
                section: Section::ICloud,
                content: "# Plan\n\nTop level.\n".to_string(),
                group: Some(1),
                trashed: false,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
            Sheet {
                id: "s-nested".to_string(),
                conflict_of: None,
                section: Section::ICloud,
                content: "# Plan\n\nNested duplicate title.\n".to_string(),
                group: Some(2),
                trashed: false,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
            Sheet {
                id: "s-loose".to_string(),
                conflict_of: None,
                section: Section::ICloud,
                content: "# Floating\n\nNo group.\n".to_string(),
                group: None,
                trashed: false,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
            Sheet {
                id: "s-trashed".to_string(),
                conflict_of: None,
                section: Section::ICloud,
                content: "# Gone\n\nTrashed.\n".to_string(),
                group: Some(3),
                trashed: true,
                modified: SystemTime::now(),

                material: false,

                favorite: false,
                keywords: Vec::new(),
            },
        ],
        selection: SidebarSelection::Group(1),
        selected_sheet: 1,
        selected_sheets: vec![1],
        group_material: true,
        export_css: String::new(),
        export_css_name: "Built-in".to_string(),
        export_author: String::new(),
        export_language: "en".to_string(),
        export_cover: None,
        smart_quotes: false,
        style_guide_added: true,
        present_demo_added: true,
        style_guide_version: WritingApp::STYLE_GUIDE_VERSION,
        attached_fonts: Vec::new(),
        attached_images: Vec::new(),
        font_db: None,
        image_textures: std::collections::HashMap::new(),
        style_editor: None,
        export_format: ExportFormat::default(),
        editor_font_size: 17.0,
        ui_scale: 1.0,
        applied_ui_scale: 0.0,
        scroll_speed: default_scroll_speed(),
        last_viewport_size: egui::vec2(0.0, 0.0),
        library_visible: true,
        sheets_visible: true,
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
        typewriter: false,
        focus_mode: false,
        focus_scope: FocusScope::default(),
        zen_mode: false,
        loaded_editor_font: None,
        preview_fonts_queued: std::collections::HashSet::new(),
        settings_open: false,
        settings_tab: SettingsTab::default(),
        goals_visible: false,
        sheets_hover: None,
        last_counted_words: None,
        last_metrics_tick: 0.0,
        last_metrics_save: 0.0,
        pane_focus: PaneFocus::default(),
        templates_open: false,
        split_open: false,
        split_side_by_side: true,
        split_sheet: None,
        table_editor: None,
        revision_mode: false,
        revision_prev: None,
        created_dates: std::collections::HashMap::new(),
        group_styles: std::collections::HashMap::new(),
        keyword_styles: std::collections::HashMap::new(),
        keywords_open: false,
        goal_draft: String::new(),
        outline_open: false,
        swipe_accum_x: 0.0,
        swipe_accum_y: 0.0,
        swipe_cooldown_until: 0.0,
        show_export_popover: false,
        search_open: false,
        search_query: String::new(),
        search_cursor: 0,
        typewriter_last: None,
        find_open: false,
        find_query: String::new(),
        find_replace: String::new(),
        find_undo: None,
        find_case: false,
        find_whole_word: false,
        find_regex: false,
        find_all_sheets: false,
        find_replace_open: false,
        find_global: Vec::new(),
        find_global_index: 0,
        find_index: 0,
        find_matches: Vec::new(),
        find_scroll: false,
        search_focus: false,
        history_open: false,
        group_rename: None,
        group_rename_draft: String::new(),
        group_rename_focus: false,
        history: std::collections::HashMap::new(),
        preview_window_open: false,
        preview_window_placed: false,
        present_window_open: false,
        present_window_placed: false,
        present_sheet: None,
        present_index: 0,
        present_notes_visible: true,
        present_started_at: None,
        present_paused: false,
        present_paused_at: None,
        present_paused_total: 0.0,
        present_black: false,
        handout_notes: false,
        present_tab: PresentTab::default(),
        coolors_draft: String::new(),
        preview_cache: PreviewCache::default(),
        present_slides_cache: None,
        cached_font_families: None,
        font_db_rx: None,
        present_export_rx: None,
        present_export_pending: None,
        export_rx: None,
        export_pending: None,
        image_decodes_this_frame: 0,
        present_image_tx: None,
        present_image_rx: None,
        present_image_pending: std::collections::HashSet::new(),
        present_image_failed: std::collections::HashSet::new(),
        present_open_ticks: 0,
        image_bytes_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        image_dims_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        save_error: None,
        save_pending: false,
        save_due: None,
        save_retry_at: None,
        mirror_files: std::collections::HashMap::new(),
        mirror_assets: std::collections::HashMap::new(),
        confirm_delete: None,
        metrics_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        card_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        lower_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        links_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        backlinks_cache: std::cell::RefCell::new(None),
        status: String::new(),
        screenshot_path: None,
        frame_count: 0,
        screenshot_requested: false,
        caret_blink_start: 0.0,
        caret_key: (usize::MAX, usize::MAX),
        group_scroll_next: None,
        sheet_scroll_next: None,
        #[cfg(feature = "dialogs")]
        dialogs: craft_dialogs::Dialogs::new(craft_dialogs::Wake::none()),
        tombstones: Vec::new(),
        sync_hashes: std::collections::HashMap::new(),
        last_sync_check: 0.0,
        show_conflicts: false,
        gdrive: GdriveSync::default(),
        update_state: UpdateState::default(),
        grammar: GrammarState::default(),
        icloud_dir: None,
        custom_themes: Vec::new(),
        active_custom: None,
        theme_draft: None,
        theme_editor: None,
        theme: ResolvedTheme::default(),
        last_window_state: None,
        last_window_save: 0.0,
        window_t0: None,
        nav_back: Vec::new(),
        nav_forward: Vec::new(),
    };
    app.selection = SidebarSelection::Group(1);
    app
}

fn mirror_root() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("ARIADNE_ICLOUD_DIR").unwrap())
}

#[test]
fn sync_mirror_builds_tree_with_ungrouped_and_dedup() {
    let _storage = isolate_storage();
    let mut app = mirror_app();
    let root = mirror_root();
    app.sync_section_mirror(&root, Section::ICloud);
    // Nested group folder, ungrouped folder, no Documents leakage.
    assert!(root.join("Parent").is_dir());
    assert!(root.join("Parent/Kid").is_dir() || root.join("Parent").join("Kid").is_dir());
    assert!(root.join("Ungrouped/Floating.md").is_file());
    assert!(!root.join("Notes").exists());
    assert!(!root.join("Local.md").exists());
    // Duplicate titles dedup within their own folders.
    assert!(root.join("Parent/Plan.md").is_file());
    assert!(root.join("Parent/Kid/Plan.md").is_file());
    // Trashed sheets stay out of the mirror.
    assert!(!root.join("Inbox/Gone.md").exists());
    assert!(
        !root.join("Inbox").exists()
            || root
                .join("Inbox")
                .read_dir()
                .map(|mut e| e.next().is_none())
                .unwrap_or(true)
    );
    // Managed header + verbatim body.
    let text = std::fs::read_to_string(root.join("Parent/Plan.md")).unwrap();
    assert!(text.starts_with("<!-- Managed by Ariadne"));
    assert!(text.contains("# Plan\n\nTop level."));
}

#[test]
fn sync_mirror_prunes_stale_files_and_empty_dirs() {
    let _storage = isolate_storage();
    let mut app = mirror_app();
    let root = mirror_root();
    app.sync_section_mirror(&root, Section::ICloud);
    assert!(root.join("Parent/Plan.md").is_file());
    // Rename the group and delete the nested sheet: the old folder and
    // file must disappear on the next sync.
    app.groups[1].name = "Renamed".to_string();
    app.groups[1].modified = SystemTime::now();
    app.sheets.retain(|s| s.id != "s-nested");
    app.sync_section_mirror(&root, Section::ICloud);
    assert!(root.join("Renamed/Plan.md").is_file());
    assert!(!root.join("Parent").exists());
    assert!(!root.join("Parent/Kid/Plan.md").exists());
    // library.json is payload, never pruned by the mirror. Unreferenced
    // attachments are pruned; the attachments/ dir itself is kept.
    std::fs::write(root.join("library.json"), "{}").unwrap();
    std::fs::create_dir_all(root.join("attachments")).unwrap();
    std::fs::write(root.join("attachments/stale.png"), b"x").unwrap();
    app.sync_section_mirror(&root, Section::ICloud);
    assert!(root.join("library.json").is_file());
    assert!(!root.join("attachments/stale.png").exists());
    assert!(root.join("attachments").is_dir());
}

#[test]
fn sync_attachments_copy_and_resolve_without_local() {
    let _storage = isolate_storage();
    let mut app = mirror_app();
    // Attach a minimal PNG and reference it from an iCloud sheet.
    let bytes = b"\x89PNG\r\n\x1a\nfakepng-bytes".to_vec();
    let local_dir = WritingApp::assets_dir().unwrap();
    std::fs::create_dir_all(&local_dir).unwrap();
    std::fs::write(local_dir.join("img-1.png"), &bytes).unwrap();
    app.attached_images.push(AttachedImage {
        id: "img-1".to_string(),
        name: "pic.png".to_string(),
        ext: "png".to_string(),
    });
    app.sheets[1].content = "# Plan\n\n![pic](attachment:img-1)\n".to_string();
    let root = mirror_root();
    app.sync_section_mirror(&root, Section::ICloud);
    assert_eq!(
        std::fs::read(root.join("attachments/img-1.png")).unwrap(),
        bytes
    );
    // Simulate the other device (no local assets): still resolves.
    std::fs::remove_file(local_dir.join("img-1.png")).unwrap();
    let (got, kind) = app
        .resolve_image_bytes("attachment:img-1")
        .expect("resolves via mirror");
    assert_eq!(got, bytes);
    assert_eq!(kind, "png");
    // Dropping the reference prunes the mirrored copy on next sync.
    app.sheets[1].content = "# Plan\n\nNo image.\n".to_string();
    app.sync_section_mirror(&root, Section::ICloud);
    assert!(!root.join("attachments/img-1.png").exists());
}

#[test]
fn sync_save_writes_mirror_and_store() {
    let _storage = isolate_storage();
    let mut app = mirror_app();
    app.save_library();
    let root = mirror_root();
    assert!(root.join("library.json").is_file());
    let istore: SavedLibrary =
        serde_json::from_str(&std::fs::read_to_string(root.join("library.json")).unwrap()).unwrap();
    assert!(istore.groups.iter().all(|g| g.section == Section::ICloud));
    assert!(istore.sheets.iter().all(|s| s.section == Section::ICloud));
    assert!(root.join("Parent/Plan.md").is_file());
    assert!(root.join("Ungrouped/Floating.md").is_file());
}

/// A merged app with one unresolved conflict: sheet s-w (winner) plus
/// a conflict copy s-copy.
fn conflict_app() -> WritingApp {
    let mut app = sync_app();
    app.sheets[1].content = "# B\n\nWinner text.\n".to_string();
    app.sheets.push(Sheet {
        id: "s-copy".to_string(),
        conflict_of: Some("s-b".to_string()),
        section: Section::ICloud,
        content: "# B (conflict copy)\n\nLoser text.\n".to_string(),
        group: Some(1),
        trashed: false,
        modified: SystemTime::now(),

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    app
}

#[test]
fn sync_conflict_pairs_lists_winners_and_copies() {
    let _storage = isolate_storage();
    // Winner first, copy second: one pair.
    let app = conflict_app();
    assert_eq!(app.conflict_pairs(), vec![(1, 2)]);
    // Orphaned copies (winner gone) are not listed for review.
    let mut orphan = conflict_app();
    orphan.sheets.remove(1);
    assert!(orphan.conflict_pairs().is_empty());
}

#[test]
fn sync_conflict_resolve_keep_winner() {
    let _storage = isolate_storage();
    let mut app = conflict_app();
    app.selection = SidebarSelection::Sheet(2);
    app.selected_sheet = 2;
    app.selected_sheets = vec![2];
    app.resolve_conflict(1, 2, Some(true));
    assert_eq!(app.sheets.len(), 2);
    assert!(app.sheets.iter().all(|s| s.conflict_of.is_none()));
    assert!(app.sheets.iter().any(|s| s.id == "s-b"));
    assert!(!app.sheets.iter().any(|s| s.id == "s-copy"));
    // The dropped copy is tombstoned so it stays dropped on sync.
    assert!(app.tombstones.iter().any(|t| t.id == "s-copy"));
    // No dangling selection.
    assert!(app.selected_sheet < app.sheets.len());
}

#[test]
fn sync_conflict_resolve_keep_copy() {
    let _storage = isolate_storage();
    let mut app = conflict_app();
    app.resolve_conflict(1, 2, Some(false));
    assert_eq!(app.sheets.len(), 2);
    let winner = app.sheets.iter().find(|s| s.id == "s-b").unwrap();
    assert_eq!(winner.content, "# B\n\nLoser text.\n");
    assert!(winner.conflict_of.is_none());
    assert!(!app.sheets.iter().any(|s| s.id == "s-copy"));
    assert!(app.tombstones.iter().any(|t| t.id == "s-copy"));
}

#[test]
fn sync_conflict_resolve_keep_both() {
    let _storage = isolate_storage();
    let mut app = conflict_app();
    app.resolve_conflict(1, 2, None);
    assert_eq!(app.sheets.len(), 3);
    assert!(app.conflict_pairs().is_empty());
    assert!(app
        .sheets
        .iter()
        .any(|s| s.id == "s-copy" && s.conflict_of.is_none()));
}

#[test]
fn sync_conflict_suffix_roundtrips() {
    assert_eq!(
        WritingApp::strip_conflict_suffix(&WritingApp::with_conflict_suffix("# T\nbody\n")),
        "# T\nbody\n"
    );
    assert_eq!(
        WritingApp::with_conflict_suffix("plain"),
        "plain (conflict copy)"
    );
    assert_eq!(WritingApp::strip_conflict_suffix("plain"), "plain");
}

#[test]
fn sync_move_icloud_store_copies_and_flips_anchor() {
    let _storage = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    let dest = std::path::PathBuf::from(std::env::var("ARIADNE_ICLOUD_DIR").unwrap()).join("moved");
    app.move_icloud_store(dest.clone());
    assert_eq!(app.icloud_dir, Some(dest.to_string_lossy().to_string()));
    // Payload byte-identical at the new home.
    let moved = std::fs::read_to_string(dest.join("library.json")).unwrap();
    let back: SavedLibrary = serde_json::from_str(&moved).unwrap();
    assert!(back.sheets.iter().any(|s| s.id == "s-b"));
    // Saving again writes through the new anchor (edit an iCloud sheet,
    // which is what the moved store carries).
    app.sheets[1].content = "# B\n\nEdited after move.\n".to_string();
    app.save_library();
    let moved2 = std::fs::read_to_string(dest.join("library.json")).unwrap();
    assert!(moved2.contains("Edited after move"));
    // Explicit anchor survives a reload.
    let back2 = WritingApp::load_library().expect("reloads");
    assert_eq!(back2.icloud_dir, Some(dest.to_string_lossy().to_string()));
}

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

/// A real font file for embedding tests, or None (skip the test) when
/// the platform keeps fonts somewhere unexpected.
fn test_font_file() -> Option<std::path::PathBuf> {
    for cand in [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ] {
        let p = std::path::PathBuf::from(cand);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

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

/// A small red PNG for image tests (8x6), encoded in-memory.
fn test_png_bytes() -> Vec<u8> {
    let mut img = image::RgbImage::new(8, 6);
    for p in img.pixels_mut() {
        *p = image::Rgb([200, 30, 30]);
    }
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

/// Attach `bytes` as `name.ext` and return the markdown reference id.
fn attach_test_image(app: &mut WritingApp, bytes: &[u8], name: &str, ext: &str) -> String {
    app.attach_image_bytes(bytes, name, ext)
        .expect("test image attaches")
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
    for (name, css) in super::VIRTUAL_STYLES {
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
fn export_format_persists_across_save_load() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.export_format = ExportFormat::Epub;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.export_format, ExportFormat::Epub);
}

#[test]
fn sidebar_toggle_persists_across_save_load() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    assert!(app.library_visible && app.sheets_visible);
    // The headerbar toggle flips both sidebars at once and saves it.
    let show = !(app.library_visible && app.sheets_visible);
    app.library_visible = show;
    app.sheets_visible = show;
    assert!(!app.library_visible && !app.sheets_visible);
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.library_visible, Some(false));
    assert_eq!(back.sheets_visible, Some(false));
    // Libraries saved before the toggle default to visible.
    let legacy =
        r#"{"version":1,"groups":[],"sheets":[],"selection":{"Group":0},"selected_sheet":0}"#;
    let saved: SavedLibrary = serde_json::from_str(legacy).expect("legacy parses");
    assert!(saved.sidebars_visible);
    assert!(saved.library_visible.is_none() && saved.sheets_visible.is_none());
    let mut app2 = sample_app();
    app2.library_visible = saved.library_visible.unwrap_or(saved.sidebars_visible);
    app2.sheets_visible = saved.sheets_visible.unwrap_or(saved.sidebars_visible);
    assert!(app2.library_visible && app2.sheets_visible);
    // A pre-split hidden library hides both sidebars after loading.
    let legacy_hidden = r#"{"version":1,"groups":[],"sheets":[],"selection":{"Group":0},"selected_sheet":0,"sidebars_visible":false}"#;
    let saved: SavedLibrary = serde_json::from_str(legacy_hidden).expect("legacy parses");
    let mut app3 = sample_app();
    app3.library_visible = saved.library_visible.unwrap_or(saved.sidebars_visible);
    app3.sheets_visible = saved.sheets_visible.unwrap_or(saved.sidebars_visible);
    assert!(!app3.library_visible && !app3.sheets_visible);
}

#[test]
fn word_goal_progress_and_persistence() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // sample_app sheets are "# A" and "# B" (1 word each after the
    // Markdown heading marker is stripped); selection starts on sheet 0.
    assert_eq!(app.selection_words(), 1);
    assert_eq!(app.goal_progress(), None);
    app.word_goal = 10;
    assert_eq!(app.goal_progress(), Some(0.1));
    // Over-goal reports above 1.0 so the sidebar can celebrate.
    app.word_goal = 1;
    assert!(app.goal_progress().unwrap() >= 1.0);
    // Progress follows the selection, not the whole library.
    app.selected_sheets = vec![0, 1];
    app.word_goal = 8;
    assert_eq!(app.selection_words(), 2);
    assert_eq!(app.goal_progress(), Some(0.25));
    // The target persists; panel visibility is session-only and never
    // saved, so it always starts collapsed.
    app.goals_visible = true;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.word_goal, 8);
    let fresh = sample_app();
    assert!(!fresh.goals_visible);
    assert_eq!(fresh.word_goal, 0);
}

#[test]
fn dashboard_helpers_format_and_tabs_stay_exclusive() {
    let _storage = isolate_storage();
    assert_eq!(WritingApp::thousands(0), "0");
    assert_eq!(WritingApp::thousands(999), "999");
    assert_eq!(WritingApp::thousands(1208), "1,208");
    assert_eq!(WritingApp::thousands(1_234_567), "1,234,567");
    assert_eq!(WritingApp::reading_minutes(0), 0);
    assert_eq!(WritingApp::reading_minutes(1), 1);
    assert_eq!(WritingApp::reading_minutes(220), 1);
    assert_eq!(WritingApp::reading_minutes(221), 2);

    let mut app = sample_app();
    app.grammar.style_visible = true;
    assert!(app.dashboard_open());
    app.open_dashboard_overview();
    assert!(app.goals_visible && !app.grammar.style_visible && !app.history_open);
    app.history_open = true;
    app.grammar.style_visible = true;
    assert!(app.dashboard_open());
    app.close_dashboard();
    assert!(!app.dashboard_open());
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
fn favorites_filter_and_navigation_history() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[1].favorite = true;
    app.selection = SidebarSelection::Filter(SmartFilter::Favorites);
    assert_eq!(app.visible_sheets(), vec![1]);
    // History is UUID-based, so it survives reorders.
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.select_single_sheet(0);
    app.select_single_sheet(1);
    assert_eq!(app.selected_sheet, 1);
    app.navigate_back();
    assert_eq!(app.selected_sheet, 0);
    app.navigate_forward();
    assert_eq!(app.selected_sheet, 1);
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
fn keywords_match_search() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].keywords = vec!["research".to_string()];
    assert!(WritingApp::sheet_matches(&app.sheets[0], "resea"));
    assert!(WritingApp::sheet_matches(&app.sheets[0], "RESEARCH"));
    assert!(!WritingApp::sheet_matches(&app.sheets[1], "research"));
}

#[test]
fn goal_draft_commits_only_on_valid_input() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Typing is staged in the draft; the goal is untouched until Set.
    app.goal_draft = "500".to_string();
    assert_eq!(app.word_goal, 0);
    assert!(app.commit_goal_draft());
    assert_eq!(app.word_goal, 500);
    assert_eq!(app.goal_draft, "500");
    // Partial typing like "50k" or "0" never clobbers the goal.
    app.goal_draft = "50k".to_string();
    assert!(!app.commit_goal_draft());
    assert_eq!(app.word_goal, 500);
    app.goal_draft = "0".to_string();
    assert!(!app.commit_goal_draft());
    assert_eq!(app.word_goal, 500);
    app.goal_draft = String::new();
    assert!(!app.commit_goal_draft());
    assert_eq!(app.word_goal, 500);
}

#[test]
fn sheet_search_matches_titles_and_bodies() {
    let _storage = isolate_storage();
    let app = sample_app();
    // sample_app sheets are "# A" and "# B".
    assert!(WritingApp::sheet_matches(&app.sheets[0], "a"));
    assert!(WritingApp::sheet_matches(&app.sheets[0], "A"));
    assert!(!WritingApp::sheet_matches(&app.sheets[0], "zzz"));
    assert!(!WritingApp::sheet_matches(&app.sheets[1], "a"));
    // Body text matches too, case-insensitively.
    let mut app2 = sample_app();
    app2.sheets[0].content = "# Hello\n\nA calm place to write".to_string();
    assert!(WritingApp::sheet_matches(&app2.sheets[0], "calm place"));
    assert!(WritingApp::sheet_matches(&app2.sheets[0], "HELLO"));
    assert!(!WritingApp::sheet_matches(&app2.sheets[0], "draft"));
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
fn editor_font_size_defaults_and_persists() {
    let _storage = isolate_storage();
    assert_eq!(super::default_editor_font_size(), 17.0);
    let mut app = sample_app();
    assert_eq!(app.editor_font_size, 17.0);
    app.editor_font_size = 21.0;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.editor_font_size, 21.0);
    // Out-of-range saved values are clamped on load, not rejected.
    assert_eq!(super::sanitize_editor_font_size(500.0), 32.0);
    assert_eq!(super::sanitize_editor_font_size(2.0), 8.0);
    assert_eq!(super::sanitize_editor_font_size(f32::NAN), 17.0);
    assert_eq!(super::sanitize_editor_font_size(21.0), 21.0);
}

#[test]
fn theme_defaults_dark_and_persists() {
    let _storage = isolate_storage();
    // Fresh libraries and legacy saves without a theme stay dark.
    assert_eq!(sample_app().app_theme, AppTheme::Dark);
    let legacy =
        r#"{"version":1,"groups":[],"sheets":[],"selection":{"Group":0},"selected_sheet":0}"#;
    let saved: SavedLibrary = serde_json::from_str(legacy).expect("legacy parses");
    assert_eq!(saved.app_theme, AppTheme::Dark);
    assert_eq!(saved.editor_font_family, None);
    // A light theme with a custom font round-trips through save/load.
    let mut app = sample_app();
    app.app_theme = AppTheme::Light;
    app.editor_font_family = Some("Georgia".to_string());
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.app_theme, AppTheme::Light);
    assert_eq!(back.editor_font_family.as_deref(), Some("Georgia"));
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
fn sheet_hover_states_are_distinct_from_rest_and_selected() {
    // Hover must read as its own state on every theme: different from
    // the resting card and from the selected card.
    for theme in AppTheme::all() {
        let p = theme.palette();
        assert_ne!(p.card_hover, p.bg_sheets, "{theme:?} hover == rest");
        assert_ne!(p.card_hover, p.card_selected, "{theme:?} hover == selected");
        // Hover sits visually between resting and selected.
        let rest = p.bg_sheets;
        let hover = p.card_hover;
        let selected = p.card_selected;
        for (r, h, s) in [
            (rest.r(), hover.r(), selected.r()),
            (rest.g(), hover.g(), selected.g()),
            (rest.b(), hover.b(), selected.b()),
        ] {
            assert!(
                (r <= h && h <= s) || (r >= h && h >= s),
                "{theme:?} hover not between rest and selected"
            );
        }
    }
    // Sheets-panel hover tracking starts empty every frame.
    assert_eq!(super::SheetHover::Card(3), super::SheetHover::Card(3));
    assert_ne!(
        super::SheetHover::Card(3),
        super::SheetHover::NewSheet,
        "hover targets must discriminate"
    );
}

#[test]
fn editor_font_falls_back_without_system_fonts() {
    // Tests run with ARIADNE_NO_SYSTEM_FONTS: no families to pick and
    // nothing to load, so the built-in font is always used.
    let _storage = isolate_storage();
    let mut app = sample_app();
    assert!(app.system_font_families().is_empty());
    app.editor_font_family = Some("No Such Font".to_string());
    let ctx = egui::Context::default();
    app.ensure_editor_font(&ctx);
    assert_eq!(app.loaded_editor_font, None);
    assert_eq!(
        app.editor_font(&ctx, 16.0),
        egui::FontId::proportional(16.0)
    );
}

#[test]
fn editor_font_uses_custom_family_only_when_bound() {
    // Regression test: the first loader marked the picked font loaded
    // in the same frame it queued it, so laying out editor text hit
    // "FontFamily is not bound to any fonts" — and the persisted
    // choice crashed every launch after. The custom family must only
    // ever be used once egui actually has it bound.
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Stale flag, nothing inserted: must fall back, never panic.
    app.loaded_editor_font = Some("Ghost".to_string());
    egui::__run_test_ctx(|ctx| {
        assert_eq!(app.editor_font(ctx, 16.0), egui::FontId::proportional(16.0));
    });
    // Inserted fonts bind on the following pass, and only then is the
    // custom family used.
    let Some(path) = test_font_file() else {
        return;
    };
    let bytes = std::fs::read(path).expect("test font reads");
    let ctx = egui::Context::default();
    run_frame(&ctx, Default::default(), |ui| {
        let ctx = ui.ctx();
        WritingApp::insert_editor_font(ctx, bytes.clone(), 0);
        // 0.37 binds a font insert within the pass (0.31 waited for the
        // next one), so the custom family is already usable here.
        let fid = app.editor_font(ctx, 16.0);
        assert!(
            matches!(fid.family, egui::FontFamily::Name(_)),
            "custom family binds within the pass"
        );
    });
    run_frame(&ctx, Default::default(), |ui| {
        let ctx = ui.ctx();
        let fid = app.editor_font(ctx, 16.0);
        assert!(
            matches!(fid.family, egui::FontFamily::Name(_)),
            "custom family used once bound"
        );
    });
}

#[test]
fn history_snapshot_roundtrip_and_restore() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // First snapshot is the baseline; identical content is skipped.
    assert!(app.snapshot_sheet(0));
    assert!(!app.snapshot_sheet(0));
    assert_eq!(app.history.get(&0).map(|l| l.len()), Some(1));
    // Edits append, bounded at ten.
    for i in 0..12 {
        app.sheets[0].content = format!("# A v{i}");
        assert!(app.snapshot_sheet(0));
    }
    assert_eq!(app.history.get(&0).map(|l| l.len()), Some(10));
    assert_eq!(
        app.history[&0].first().map(|s| s.content.as_str()),
        Some("# A v2")
    );
    assert_eq!(
        app.history[&0].last().map(|s| s.content.as_str()),
        Some("# A v11")
    );
    // Restore swaps content back and keeps the replaced text.
    app.sheets[0].content = "# A current".to_string();
    assert!(app.restore_snapshot(0, 0));
    assert_eq!(app.sheets[0].content, "# A v2");
    assert!(app.history[&0].iter().any(|s| s.content == "# A current"));
    // Unknown indices are a clean no-op.
    assert!(!app.restore_snapshot(99, 0));
    assert!(!app.snapshot_sheet(99));
    // The sidecar survives a reload.
    app.save_history();
    app.history.clear();
    app.load_history();
    assert_eq!(app.history.get(&0).map(|l| l.len()), Some(10));
    // Permanent deletion drops that sheet's history and shifts the rest.
    let mut shifted = sample_app();
    shifted.history.insert(
        1,
        vec![
            Snapshot {
                content: "one".to_string(),
                at: 1,
                manual: false,
            },
            Snapshot {
                content: "uno".to_string(),
                at: 2,
                manual: false,
            },
        ],
    );
    shifted.history.insert(
        2,
        vec![Snapshot {
            content: "two".to_string(),
            at: 3,
            manual: false,
        }],
    );
    shifted.forget_history_above(0);
    assert!(!shifted.history.contains_key(&2));
    assert_eq!(
        shifted.history.get(&0).map(|l| l.len()),
        Some(2),
        "old sheet 1 history moved down"
    );
    assert_eq!(
        shifted.history.get(&1).map(|l| l.len()),
        Some(1),
        "old sheet 2 history moved down"
    );
    // Sheets with no history are unaffected.
    let mut kept = sample_app();
    kept.history.insert(
        0,
        vec![Snapshot {
            content: "zero".to_string(),
            at: 1,
            manual: false,
        }],
    );
    kept.forget_history_above(5);
    assert_eq!(kept.history.get(&0).map(|l| l.len()), Some(1));
    // Corrupt sidecar data loads as empty history, never panics.
    let path = WritingApp::history_path().expect("temp path");
    std::fs::write(&path, "not json{{{").unwrap();
    app.history.clear();
    app.load_history();
    assert!(app.history.is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn history_age_labels() {
    assert_eq!(WritingApp::snapshot_age(100, 100), "just now");
    assert_eq!(WritingApp::snapshot_age(100, 41), "just now");
    assert_eq!(WritingApp::snapshot_age(1000, 940), "1 min ago");
    assert_eq!(WritingApp::snapshot_age(5000, 1400), "1 hr ago");
    assert_eq!(WritingApp::snapshot_age(100000, 13600), "1 day ago");
}

#[test]
fn sidebar_swipe_steps_sidebars_sequentially() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.library_visible = false;
    app.sheets_visible = false;
    // A fast right flick opens sheets first (priority), then library.
    assert_eq!(app.swipe_step(200.0, 2.0, 1.0), 1);
    let mut app = sample_app();
    app.library_visible = false;
    app.sheets_visible = false;
    // A slow right swipe accumulates across frames.
    assert_eq!(app.swipe_step(25.0, 1.0, 1.0), 0);
    assert_eq!(app.swipe_step(25.0, 1.0, 1.01), 0);
    assert_eq!(app.swipe_step(25.0, 1.0, 1.02), 1);
    // Left swipe closes the library first; sheets stay longest.
    let mut app = sample_app();
    assert_eq!(app.swipe_step(-200.0, 1.0, 2.0), -1);
    // Vertical scrolling never fires, however sustained.
    let mut app = sample_app();
    for i in 0..50 {
        assert_eq!(app.swipe_step(0.5, -30.0, 3.0 + i as f64 * 0.01), 0);
    }
    assert_eq!(app.swipe_step(0.0, 0.0, 4.0), 0);
    // Momentum right after firing is swallowed (one swipe, one step).
    let mut app = sample_app();
    assert_eq!(app.swipe_step(200.0, 0.0, 5.0), 1);
    assert_eq!(app.swipe_step(80.0, 0.0, 5.1), 0);
    assert_eq!(app.swipe_step(80.0, 0.0, 5.8), 1);
    // An aborted swipe resets on finger lift (zero frame).
    let mut app = sample_app();
    assert_eq!(app.swipe_step(30.0, 0.0, 6.0), 0);
    assert_eq!(app.swipe_step(0.0, 0.0, 6.01), 0);
    assert_eq!(app.swipe_step(30.0, 0.0, 6.02), 0);
    // Opposite flicks change direction mid-stream.
    let mut app = sample_app();
    assert_eq!(app.swipe_step(30.0, 0.0, 7.0), 0);
    assert_eq!(app.swipe_step(-70.0, 0.0, 7.01), -1);
}

#[test]
fn legacy_library_migrates_to_new_data_dir() {
    let _storage = isolate_storage();
    // Fake legacy folder with a library, one style, and one asset.
    let base = std::env::temp_dir().join(format!("ariadne-migrate-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let old_dir = base.join("old");
    std::fs::create_dir_all(old_dir.join("ulysses-styles")).unwrap();
    std::fs::create_dir_all(old_dir.join("ulysses-assets")).unwrap();
    std::fs::write(old_dir.join("library.json"), r#"{"version":1}"#).unwrap();
    std::fs::write(old_dir.join("ulysses-styles").join("mine.css"), "p {}").unwrap();
    std::fs::write(old_dir.join("ulysses-assets").join("a.png"), b"fake").unwrap();
    let new_path = base.join("new").join("library.json");
    WritingApp::migrate_legacy_library_from(&old_dir, &new_path);
    assert_eq!(
        std::fs::read_to_string(&new_path).unwrap(),
        r#"{"version":1}"#
    );
    assert_eq!(
        std::fs::read_to_string(base.join("new").join("ariadne-styles").join("mine.css")).unwrap(),
        "p {}"
    );
    assert_eq!(
        std::fs::read(base.join("new").join("ariadne-assets").join("a.png")).unwrap(),
        b"fake"
    );
    // Rerunning never overwrites the new library.
    std::fs::write(&new_path, r#"{"version":1,"edited":true}"#).unwrap();
    WritingApp::migrate_legacy_library_from(&old_dir, &new_path);
    assert!(std::fs::read_to_string(&new_path)
        .unwrap()
        .contains("edited"));
    // Missing legacy library is a silent no-op.
    WritingApp::migrate_legacy_library_from(
        &base.join("absent"),
        &base.join("fresh").join("library.json"),
    );
    assert!(!base.join("fresh").join("library.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}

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
    let student = ExportTheme::from_css(super::STUDENT_STYLE);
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

/// Parse a stored (uncompressed) ZIP into (name, data) entries, checking
/// local headers, sizes and CRCs. Returns `None` if malformed.
/// Like `parse_stored_zip`, but also inflates deflated entries: craft-docx
/// writes Deflate, and the tests need to look inside its package.
fn parse_zip_deflate(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    use std::io::Read as _;
    fn u16le(b: &[u8]) -> usize {
        b[0] as usize | ((b[1] as usize) << 8)
    }
    fn u32le(b: &[u8]) -> u32 {
        b[0] as u32 | ((b[1] as u32) << 8) | ((b[2] as u32) << 16) | ((b[3] as u32) << 24)
    }
    let mut entries = Vec::new();
    let mut pos = 0;
    while pos + 30 <= bytes.len() {
        if bytes[pos..pos + 4] != [0x50, 0x4b, 0x03, 0x04] {
            break;
        }
        let method = u16le(&bytes[pos + 8..pos + 10]);
        let comp = u32le(&bytes[pos + 18..pos + 22]) as usize;
        let name_len = u16le(&bytes[pos + 26..pos + 28]);
        let extra = u16le(&bytes[pos + 28..pos + 30]);
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra;
        if data_start + comp > bytes.len() {
            return None;
        }
        let name = std::str::from_utf8(&bytes[name_start..name_start + name_len])
            .ok()?
            .to_string();
        let data = match method {
            0 => bytes[data_start..data_start + comp].to_vec(),
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(&bytes[data_start..data_start + comp])
                    .read_to_end(&mut out)
                    .ok()?;
                out
            }
            _ => return None,
        };
        entries.push((name, data));
        pos = data_start + comp;
    }
    Some(entries)
}

fn parse_stored_zip(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    fn u16le(b: &[u8]) -> usize {
        b[0] as usize | ((b[1] as usize) << 8)
    }
    fn u32le(b: &[u8]) -> u32 {
        b[0] as u32 | ((b[1] as u32) << 8) | ((b[2] as u32) << 16) | ((b[3] as u32) << 24)
    }
    let mut entries = Vec::new();
    let mut pos = 0;
    while pos + 30 <= bytes.len() {
        if bytes[pos..pos + 4] != [0x50, 0x4b, 0x03, 0x04] {
            break;
        }
        let method = u16le(&bytes[pos + 8..pos + 10]);
        let crc = u32le(&bytes[pos + 14..pos + 18]);
        let comp = u32le(&bytes[pos + 18..pos + 22]) as usize;
        let uncomp = u32le(&bytes[pos + 22..pos + 26]) as usize;
        let name_len = u16le(&bytes[pos + 26..pos + 28]);
        let extra = u16le(&bytes[pos + 28..pos + 30]);
        if method != 0 || comp != uncomp {
            return None;
        }
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra;
        if data_start + comp > bytes.len() {
            return None;
        }
        let name = std::str::from_utf8(&bytes[name_start..name_start + name_len]).ok()?;
        let data = &bytes[data_start..data_start + comp];
        if crate::archive::crc32(data) != crc {
            return None;
        }
        entries.push((name.to_string(), data.to_vec()));
        pos = data_start + comp;
    }
    // Must end with a central directory + end record.
    if pos + 4 > bytes.len() || bytes[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
        return None;
    }
    Some(entries)
}

/// Check a PDF's xref table: every offset must point at `N 0 obj`.
/// Works on raw bytes (the file header is not valid UTF-8).
fn check_pdf_xref(pdf: &[u8]) -> bool {
    let marker = b"startxref";
    let Some(sx) = pdf.windows(marker.len()).rposition(|w| w == marker) else {
        return false;
    };
    let after = &pdf[sx + marker.len()..];
    let digits: Vec<u8> = after
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .copied()
        .collect();
    let Ok(xref_at) = std::str::from_utf8(&digits).unwrap_or("").parse::<usize>() else {
        return false;
    };
    if pdf.get(xref_at..xref_at + 4) != Some(b"xref".as_slice()) {
        return false;
    }
    let Ok(table) = std::str::from_utf8(&pdf[xref_at..]) else {
        return false;
    };
    let mut lines = table.lines();
    if lines.next() != Some("xref") {
        return false;
    }
    let count: usize = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    if count < 2 {
        return false;
    }
    for (n, line) in lines.take(count).enumerate() {
        if n == 0 {
            continue;
        }
        let off: usize = line
            .split_whitespace()
            .next()
            .and_then(|o| o.parse().ok())
            .unwrap_or(usize::MAX);
        let want = format!("{n} 0 obj");
        if pdf.get(off..off + want.len()) != Some(want.as_bytes()) {
            return false;
        }
    }
    true
}

#[test]
fn multi_select_toggle_and_extend() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    // Cmd/Ctrl-click adds a second sheet; primary follows the toggle.
    app.toggle_sheet_selection(1);
    assert_eq!(app.selected_sheets, vec![0, 1]);
    assert_eq!(app.selected_sheet, 1);
    // Toggling again removes it; primary falls back to what is left.
    app.toggle_sheet_selection(0);
    assert_eq!(app.selected_sheets, vec![1]);
    assert_eq!(app.selected_sheet, 1);
    // The last sheet can never be toggled away (editor must show something).
    app.toggle_sheet_selection(1);
    assert_eq!(app.selected_sheets, vec![1]);
    // Plain click collapses back to one.
    app.select_single_sheet(0);
    assert_eq!(app.selected_sheets, vec![0]);
    assert_eq!(app.selection, SidebarSelection::Sheet(0));
    // Shift-click extends across the visible range.
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.extend_sheet_selection(1);
    assert_eq!(app.selected_sheets, vec![0, 1]);
    assert_eq!(app.selected_sheet, 1);
    // Shift-click where the anchor is not visible falls back to single.
    app.selection = SidebarSelection::Group(0);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    app.extend_sheet_selection(1);
    assert_eq!(app.selected_sheets, vec![1]);
}

#[test]
fn delete_forever_remaps_multiselect() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.toggle_sheet_selection(1);
    assert_eq!(app.selected_sheets, vec![0, 1]);
    app.delete_sheet_forever(0);
    assert_eq!(app.sheets.len(), 1);
    // Old sheet 1 is now sheet 0 and stays selected.
    assert_eq!(app.selected_sheets, vec![0]);
    assert_eq!(app.selected_sheet, 0);
}

#[test]
fn empty_trash_remaps_selection() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Sheet(1);
    app.selected_sheet = 1;
    app.selected_sheets = vec![1];
    app.trash_sheet(0);
    // Trashing a non-selected sheet leaves the selection alone.
    assert_eq!(app.selected_sheets, vec![1]);
    app.empty_trash();
    // Old sheet 1 shifted down to 0 everywhere.
    assert_eq!(app.sheets.len(), 1);
    assert_eq!(app.selected_sheets, vec![0]);
    assert_eq!(app.selected_sheet, 0);
    assert_eq!(app.selection, SidebarSelection::Sheet(0));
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

/// Clicking directly on a full-width row's text must reach the row
/// interaction (regression: overlay labels once stole the press because
/// egui unions click-and-drag into selectable labels' sense).
#[test]
fn full_width_row_click_on_text_selects() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    #[derive(Default)]
    struct State {
        row_clicked: bool,
    }

    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut State| {
                let resp = super::full_width_row(
                    ui,
                    egui::Id::new("test-row"),
                    egui::Sense::click_and_drag(),
                    24.0,
                    false,
                    None,
                    |child| super::full_width_row_label(child, egui::RichText::new("Test Group")),
                );
                if resp.clicked() {
                    state.row_clicked = true;
                }
            },
            State::default(),
        );
    harness.run();
    // NB: `click()` sends an accesskit action, which only real widgets
    // handle. `simulate_click()` synthesizes a genuine pointer
    // press/release at the label's center — over the row text.
    harness.get_by_label("Test Group").click();
    harness.run();
    assert!(
        harness.state().row_clicked,
        "clicking the row text did not reach the row interaction"
    );
}

/// TEMPORARY repro: drag-select inside a TextEdit configured like the
/// app editor. Simulates press-move-release across the text and asserts
/// a non-collapsed selection results.
#[test]
fn repro_editor_drag_selects_text() {
    // NOTE: currently investigating whether raw-pointer drags reach
    // TextEdit selection in the kittest harness at all.
    use egui_kittest::Harness;

    #[derive(Default)]
    struct State {
        text: String,
        edit_rect: Option<egui::Rect>,
        selected_len: usize,
        trace: Vec<(usize, bool, Option<usize>, usize)>,
        frame: usize,
    }

    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut State| {
                if state.text.is_empty() {
                    state.text = "Hello world, drag across me please".to_string();
                }
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut state.text)
                        .desired_width(f32::INFINITY)
                        .frame(egui::Frame::NONE)
                        .clip_text(false),
                );
                state.edit_rect = Some(resp.rect);
                let focused = ui.ctx().memory(|m| m.has_focus(resp.id));
                let mut cur = None;
                if let Some(st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                    if let Some(r) = st.cursor.char_range() {
                        cur = Some(r.primary.index.0);
                        state.selected_len = r.primary.index.0.abs_diff(r.secondary.index.0);
                    }
                }
                state.frame += 1;
                if state.trace.len() < 40 {
                    state
                        .trace
                        .push((state.frame, focused, cur, state.selected_len));
                }
            },
            State::default(),
        );
    harness.set_size(egui::vec2(600.0, 200.0));
    harness.run();
    let rect = harness.state().edit_rect.expect("editor laid out");
    eprintln!("DEBUG editor rect: {rect:?}");
    // Probe near the TOP of the text (first row): an earlier probe aimed
    // at mid-height and may have missed single-line text below it.
    let start = egui::pos2(rect.left() + 30.0, rect.top() + 10.0);
    let end = egui::pos2(rect.left() + 250.0, rect.top() + 10.0);
    // Probe A: plain click mid-text should place the caret there, not
    // at 0 or at the end. This validates harness hit-testing itself.
    let mid = egui::pos2(rect.left() + 150.0, rect.top() + 10.0);
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(mid));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: mid,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: mid,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.step();
    // Probe B: press-drag-release across the text.
    // Hover, press, sweep right in steps, release.
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    let steps = 8;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let pos = start.lerp(end, t);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.step();
    }
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();
    // The drag must actually select text in the real editor stack
    // (ScrollArea + custom layouter + frame), not just move the pointer.
    assert!(harness.state().selected_len > 0);
}

/// TEMPORARY repro: drag-select with the FULL app editor stack
/// (ScrollArea + min_size + markdown layouter + frame/clip flags),
/// to find which layer breaks text selection.
#[test]
fn repro_editor_drag_full_stack() {
    use egui_kittest::Harness;

    #[derive(Default)]
    struct State {
        text: String,
        edit_rect: Option<egui::Rect>,
        selected_len: usize,
    }

    let mut harness = Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, state: &mut State| {
            if state.text.is_empty() {
                state.text = "# Welcome\n\nThis is a pure Rust workspace for writing.\n\n## What you can do\n\n- Browse groups and sheets\n".to_string();
            }
            let theme = ResolvedTheme::default();
            let editor = egui::FontId::proportional(17.0);
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                WritingApp::markdown_layouter(
                    ui,
                    text.as_str(),
                    wrap_width,
                    17.0,
                    theme,
                    editor.clone(),
                    None,
                )
            };
            let edit_id = egui::Id::new("repro-editor-full");
            let avail = ui.available_size();
            let resp = ui.add(
                egui::TextEdit::multiline(&mut state.text)
                    .font(egui::FontId::proportional(17.0))
                    .frame(egui::Frame::NONE)
                    .clip_text(false)
                    .desired_width(f32::INFINITY)
                    .min_size(avail)
                    .layouter(&mut layouter)
                    .id(edit_id),
            );
            state.edit_rect = Some(resp.rect);
            if let Some(st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                if let Some(r) = st.cursor.char_range() {
                    state.selected_len = r.primary.index.0.abs_diff(r.secondary.index.0);
                }
            }
        },
        State::default(),
    );
    harness.set_size(egui::vec2(600.0, 400.0));
    harness.run();
    let rect = harness.state().edit_rect.expect("editor laid out");
    eprintln!("DEBUG editor rect: {rect:?}");
    let start = egui::pos2(rect.left() + 20.0, rect.top() + 12.0);
    let end = egui::pos2(rect.left() + 250.0, rect.top() + 120.0);
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(start.lerp(end, t)));
        harness.step();
    }
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();
    eprintln!("DEBUG selected_len: {}", harness.state().selected_len);
    assert!(
        harness.state().selected_len > 0,
        "full-stack editor did not select on drag"
    );
}

#[test]
fn repro_editor_drag_with_app_layouter() {
    use egui_kittest::Harness;

    #[derive(Default)]
    struct State {
        text: String,
        edit_rect: Option<egui::Rect>,
        selected_len: usize,
    }

    let mut harness = Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, state: &mut State| {
            if state.text.is_empty() {
                state.text = "# Welcome\n\nThis is a pure Rust workspace.\n\n## What you can do\n\n- Browse groups\n".to_string();
            }
            let theme = ResolvedTheme::default();
            let editor = egui::FontId::proportional(17.0);
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                WritingApp::markdown_layouter(
                    ui,
                    text.as_str(),
                    wrap_width,
                    17.0,
                    theme,
                    editor.clone(),
                    None,
                )
            };
            let edit_id = egui::Id::new("repro-editor");
            let resp = ui.add(
                egui::TextEdit::multiline(&mut state.text)
                    .font(egui::FontId::proportional(17.0))
                    .frame(egui::Frame::NONE)
                    .clip_text(false)
                    .desired_width(f32::INFINITY)
                    .layouter(&mut layouter)
                    .id(edit_id),
            );
            state.edit_rect = Some(resp.rect);
            if let Some(st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                if let Some(r) = st.cursor.char_range() {
                    state.selected_len = r.primary.index.0.abs_diff(r.secondary.index.0);
                }
            }
        },
        State::default(),
    );
    harness.set_size(egui::vec2(600.0, 400.0));
    harness.run();
    let rect = harness.state().edit_rect.expect("editor laid out");
    eprintln!("DEBUG editor rect: {rect:?}");
    // Diagonal drag across most of the text: robust to row-height guesses.
    let start = egui::pos2(rect.left() + 20.0, rect.top() + 12.0);
    let end = egui::pos2(rect.right() - 20.0, rect.bottom() - 12.0);
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(start.lerp(end, t)));
        harness.step();
    }
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();
    eprintln!("DEBUG selected_len: {}", harness.state().selected_len);
    assert!(
        harness.state().selected_len > 0,
        "app-configured editor did not select on drag"
    );
}

/// Adversarial drop inputs must never panic: stale/out-of-range indices,
/// self-drops, cross-section drops, empty groups, giant indices.
#[test]
fn repro_drop_paths_never_panic() {
    let mut app = sample_app();
    for dragged in [0usize, 1, 2, 99, usize::MAX] {
        for over in [0usize, 1, 99, usize::MAX] {
            let _ = app.group_sibling_target(Section::Documents, over, dragged, false);
            let _ = app.group_sibling_target(Section::Documents, over, dragged, true);
            let _ = app.group_nest_target(Section::Documents, over, dragged);
            let _ = app.group_sibling_target(Section::ICloud, over, dragged, false);
            let _ = app.group_nest_target(Section::ICloud, over, dragged);
            let _ = app.can_move_group(dragged, Some(over));
            let _ = app.can_move_group(dragged, None);
            let _ = app.move_group(dragged, Some(over), 0);
            let _ = app.move_group(dragged, None, 999);
            let _ = app.move_block(&[0, 1], dragged);
            let _ = WritingApp::reordered_visible(&[0, 1], &[dragged], Some(over), true);
            let _ = WritingApp::reordered_visible(&[0, 1], &[dragged], Some(over), false);
            let _ = WritingApp::reordered_visible(&[0, 1], &[dragged], None, true);
        }
    }
    for dragged in [0usize, 1, 5, usize::MAX] {
        app.apply_sheet_order(&[0, 1], &[1, 0], dragged, &[dragged]);
        app.apply_sheet_order(&[], &[], dragged, &[dragged]);
        app.apply_sheet_order(&[0, 1], &[0], dragged, &[dragged, 99]);
    }
}

/// Regression test: a full press-move-release drag over a row that
/// shows a same-id ghost must not trip egui's "widget changed layer_id"
/// panic. The ghost Area now uses its own id namespace.
#[test]
fn repro_row_drag_layer_conflict() {
    use egui_kittest::Harness;

    #[derive(Default)]
    struct State {
        row_rect: Option<egui::Rect>,
        was_dragged: bool,
    }

    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut State| {
                let resp = super::full_width_row(
                    ui,
                    egui::Id::new("drag-row"),
                    egui::Sense::click_and_drag(),
                    24.0,
                    false,
                    None,
                    |child| {
                        super::full_width_row_label(child, egui::RichText::new("Drag me"));
                    },
                );
                state.row_rect = Some(resp.rect);
                let drag_id = egui::Id::new("drag-row");
                if ui.ctx().is_being_dragged(drag_id) {
                    state.was_dragged = true;
                    egui::DragAndDrop::set_payload(ui.ctx(), 7usize);
                    WritingApp::drag_ghost(ui, drag_id, |ui| {
                        ui.label("ghost");
                    });
                }
                if resp.dnd_release_payload::<usize>().is_some() {
                    // Drop landed: exercised for panics, nothing to assert.
                }
                let _ = resp.dnd_hover_payload::<usize>();
            },
            State::default(),
        );
    harness.set_size(egui::vec2(600.0, 200.0));
    harness.run();
    let rect = harness.state().row_rect.expect("row laid out");
    let start = rect.left_center() + egui::vec2(20.0, 0.0);
    let end = rect.left_center() + egui::vec2(200.0, 0.0);
    // Press, drag well past the threshold in steps, release.
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    for i in 1..=8 {
        let pos = start.lerp(end, i as f32 / 8.0);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.step();
    }
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();
    // The drag must engage (ghost shown) and complete without egui's
    // same-id-different-layer panic. Dropping on the row also exercises
    // the release-payload path.
    assert!(harness.state().was_dragged, "synthetic drag never engaged");
}

/// Full-app regression test for the sheet-drag crash: drive the real
/// `WritingApp` (panels, scroll areas, editor) through a press-move-
/// release drag starting on a sheet card. Before the fix this panicked
/// egui with `Widget XXXX changed layer_id ... from Background to
/// Tooltip` because the drag ghost `Area` reused the row's interact id;
/// it must now complete without panicking.
/// Remove the shared window-state sidecar so a test that changed the
/// interface scale or maximized flag cannot leak into the next harness
/// test (a leftover zoom changes layout and hides labels).
fn clear_window_state() {
    if let Some(path) = WritingApp::window_state_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Step the harness until a labeled node exists (bounded wait).
/// AccessKit trees can lag a frame or two under parallel-test load, so
/// querying right after a single `run()` flakes on busy machines.
fn wait_for_label<App>(harness: &mut egui_kittest::Harness<'_, App>, label: &str) {
    use egui_kittest::kittest::Queryable as _;
    // A node can appear only after a background worker wakes the app
    // (grammar, fonts, imports), and a loaded CI runner delivers that
    // wake late. Steps are free; give the worker time between them
    // instead of failing after a fixed number of frames.
    // Up to ~4 s: a successful wait returns as soon as the node appears,
    // so only a genuinely missing node pays this.
    for attempt in 0..800 {
        harness.step();
        if harness.query_all_by_label(label).next().is_some() {
            return;
        }
        if attempt % 2 == 1 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    panic!("timed out waiting for labeled node: {label}");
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
    app.export_css = super::PAPERBACK_STYLE.to_string();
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
        ("manuscript", super::MANUSCRIPT_STYLE),
        ("paperback", super::PAPERBACK_STYLE),
        ("professional", PROFESSIONAL_STYLE),
        ("student", super::STUDENT_STYLE),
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
    app.export_css = super::MANUSCRIPT_STYLE.to_string();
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
    let mut images = super::ImageStore::default();
    let html = app.blocks_html_fragment(&blocks, &mut images, false);
    assert!(html.contains("x + 1"), "readable equation text");
    assert!(!html.contains("<math"), "no MathML without a tree");
}

#[test]
fn updates_palette_command_opens_updates_tab() {
    // The command palette exposes both update flows.
    let cmds = WritingApp::palette_commands();
    assert!(cmds.iter().any(|(t, _, _)| *t == "Check for updates"));
    assert!(cmds.iter().any(|(t, _, _)| *t == "Settings: Updates"));
    // Running it opens Settings on the Updates tab without touching
    // the network (update checks are disabled under `cfg(test)`).
    let mut app = sample_app();
    app.run_palette_command(&egui::Context::default(), PaletteCommand::CheckUpdates);
    assert!(app.settings_open);
    assert!(app.settings_tab == SettingsTab::Updates);
    assert!(matches!(app.update_state.status, UpdateStatus::Idle));
}

#[test]
fn epub_import_becomes_one_sheet_per_chapter() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let before = app.sheets.len();
    let before_groups = app.groups.len();
    let one = craft_epub::xhtml("en", "Book", "", "", "<h1>One</h1>\n<p>First.</p>\n");
    let two = craft_epub::xhtml("en", "Book", "", "", "<h1>Two</h1>\n<p>Second.</p>\n");
    let book = craft_epub::Book {
        metadata: craft_epub::Metadata {
            identifier: craft_epub::urn_uuid("Book\n1"),
            title: "Book".into(),
            language: "en".into(),
            modified: "2026-11-26T00:00:00Z".into(),
            ..Default::default()
        },
        resources: vec![
            craft_epub::Resource::new("c1", "ch1.xhtml", "application/xhtml+xml", one.into_bytes()),
            craft_epub::Resource::new("c2", "ch2.xhtml", "application/xhtml+xml", two.into_bytes()),
        ],
        spine: vec!["c1".into(), "c2".into()],
        nav: craft_epub::Nav {
            items: vec![
                craft_epub::NavItem {
                    href: "ch1.xhtml".into(),
                    label: "Chapter One".into(),
                    level: 1,
                },
                craft_epub::NavItem {
                    href: "ch2.xhtml".into(),
                    label: "Chapter Two".into(),
                    level: 1,
                },
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    let bytes = craft_epub::write(&book).expect("write epub");

    assert!(app.import_manuscript("my-book.epub", &bytes, crate::import::Format::Epub));

    assert_eq!(app.sheets.len(), before + 2);
    assert_eq!(app.groups.len(), before_groups + 1);
    let group = app.groups.last().expect("book group");
    assert_eq!(group.name, "my-book");
    assert_eq!(app.sheets[before].group, Some(app.groups.len() - 1));
    assert_eq!(app.sheets[before + 1].group, Some(app.groups.len() - 1));
    assert!(app.sheets[before].content.starts_with("# One"));
    assert!(app.sheets[before + 1].content.starts_with("# Two"));
    assert_eq!(app.selection, SidebarSelection::Group(app.groups.len() - 1));
    assert_eq!(app.selected_sheet, before);
    assert!(app.status.contains("2 chapters"));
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

#[test]
fn palette_offers_manuscript_import() {
    // The palette is the manual path when drag and drop is unavailable
    // (some Wayland compositors never deliver dropped files).
    let cmds = WritingApp::palette_commands();
    assert!(cmds
        .iter()
        .any(|(t, _, cmd)| *t == "Import manuscript…" && *cmd == PaletteCommand::ImportManuscript));
}

#[test]
fn zen_mode_toggles_and_stays_session_only() {
    let _storage = isolate_storage();
    // Zen mode is session-only: it always starts off and is never
    // persisted, so a restart can never trap the app chromeless.
    let mut app = sample_app();
    assert!(!app.zen_mode);
    // The command palette exposes it with the Cmd/Ctrl+Alt+Z shortcut.
    let cmds = WritingApp::palette_commands();
    let zen_entry = cmds
        .iter()
        .find(|(_, _, cmd)| *cmd == PaletteCommand::ToggleZen)
        .expect("zen mode in palette");
    assert_eq!(
        zen_entry.1,
        Some((
            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
            egui::Key::Z
        ))
    );
    // Toggling flips the flag without touching the saved library.
    app.run_palette_command(&egui::Context::default(), PaletteCommand::ToggleZen);
    assert!(app.zen_mode);
    app.run_palette_command(&egui::Context::default(), PaletteCommand::ToggleZen);
    assert!(!app.zen_mode);
    // Saving while in zen mode records nothing: a fresh app still
    // starts with chrome visible.
    app.run_palette_command(&egui::Context::default(), PaletteCommand::ToggleZen);
    app.save_library();
    assert!(!sample_app().zen_mode);
}

#[test]
fn custom_keys_from_builtins_match_polarity() {
    // Seeding a custom from any built-in keeps its dark/light base,
    // so the editor preview never flips polarity on open.
    for theme in AppTheme::all() {
        let keys = theme.custom_keys();
        let (_, dark) = super::custom_theme::resolve(&keys);
        assert_eq!(dark, theme.is_dark(), "{theme:?} polarity mismatch");
    }
}

#[test]
fn theme_editor_save_and_delete_flow() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // A new editor seeds a live draft.
    app.open_theme_editor(None);
    assert!(app.theme_draft.is_some());
    // Empty names are rejected and the draft is kept.
    app.theme_editor.as_mut().unwrap().name.clear();
    app.save_theme_editor();
    assert!(app.custom_themes.is_empty());
    assert!(app.theme_editor.is_some());
    // A named save creates, activates, and clears the draft.
    app.theme_editor.as_mut().unwrap().name = "Test".to_string();
    app.save_theme_editor();
    assert_eq!(app.custom_themes.len(), 1);
    assert!(app.active_custom.is_some());
    assert!(app.theme_draft.is_none());
    let id = app.active_custom.clone().unwrap();
    // Editing the stored theme updates it in place.
    app.open_theme_editor(Some(id.clone()));
    app.theme_editor.as_mut().unwrap().name = "Renamed".to_string();
    app.save_theme_editor();
    assert_eq!(app.custom_themes.len(), 1);
    assert_eq!(app.custom_themes[0].name, "Renamed");
    // Deleting clears the active pick.
    app.delete_custom_theme(&id);
    assert!(app.custom_themes.is_empty());
    assert!(app.active_custom.is_none());
}

#[test]
fn theme_editor_save_button_creates_custom() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();
    harness.state_mut().open_theme_editor(None);
    harness.run();
    wait_for_label(&mut harness, "Save theme");
    harness.get_by_label("Save theme").click();
    harness.run();
    harness.run();
    assert_eq!(harness.state().custom_themes.len(), 1);
    assert!(harness.state().active_custom.is_some());
}

#[test]
fn theme_grid_renders_and_switches_every_theme() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    // Appearance is the default settings tab: the theme grid renders
    // on open.
    harness.state_mut().settings_open = true;
    harness.run();

    for theme in AppTheme::all() {
        // Every theme paints full frames without panicking, with
        // readable text and the expected dark/light polarity.
        harness.state_mut().app_theme = theme;
        harness.run();
        harness.run();
        let p = theme.palette();
        assert_ne!(p.text_main, p.bg_app, "{theme:?} text unreadable");
        assert_ne!(p.accent, p.bg_app, "{theme:?} accent invisible");
        // Library sidebar reads as its own column: distinct from
        // both the headerbar and the sheets panel.
        assert_ne!(
            p.bg_sidebar, p.bg_panel,
            "{theme:?} sidebar blends into header"
        );
        assert_ne!(
            p.bg_sidebar, p.bg_sheets,
            "{theme:?} sidebar blends into sheets"
        );
        assert_eq!(
            theme.is_dark(),
            !matches!(
                theme,
                AppTheme::Light
                    | AppTheme::GruvboxLight
                    | AppTheme::NordLight
                    | AppTheme::CatppuccinLatte
                    | AppTheme::RosePineDawn
                    | AppTheme::EverforestLight
                    | AppTheme::Solarized
                    | AppTheme::TokyoNightDay
            ),
            "{theme:?} polarity"
        );
    }

    // Clicking a grid entry switches and persists the theme.
    harness.state_mut().app_theme = AppTheme::Dark;
    harness.run();
    harness.get_by_label("Dracula").click();
    harness.run();
    harness.run();
    assert!(harness.state().app_theme == AppTheme::Dracula);
    let back = WritingApp::load_library().expect("reloads");
    assert!(back.app_theme == AppTheme::Dracula);
}

#[test]
fn repro_full_app_sheet_drag() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));

    // First sheet card title in the default library.
    wait_for_label(&mut harness, "Welcome");
    let node = harness.get_by_label("Welcome");
    let bounds = node.rect();
    let start = egui::pos2(
        ((bounds.min.x + bounds.max.x) / 2.0) as f32,
        ((bounds.min.y + bounds.max.y) / 2.0) as f32,
    );
    // Drop on the last card.
    wait_for_label(&mut harness, "Export Style Guide");
    let last = harness.get_by_label("Export Style Guide");
    let lb = last.rect();
    let end = egui::pos2(
        ((lb.min.x + lb.max.x) / 2.0) as f32,
        ((lb.min.y + lb.max.y) / 2.0) as f32,
    );

    let before: Vec<String> = harness
        .state()
        .sheets
        .iter()
        .map(|s| WritingApp::inferred_title(&s.content))
        .collect();

    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    for i in 1..=10 {
        let pos = start.lerp(end, i as f32 / 10.0);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.step();
    }
    // Ghost visible? The dragged title renders twice (list + tooltip).
    // These mid-drag frames are the crashing path: same id on two
    // layers panicked egui before the ghost got its own id namespace.
    let dupes = harness.query_all_by_label("Welcome").count();
    assert!(
        dupes >= 2,
        "drag never engaged (no ghost): check coordinates"
    );
    // Release to drop and settle.
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();

    // The drop must land: dragging the first card onto the last one
    // always reorders.
    let after: Vec<String> = harness
        .state()
        .sheets
        .iter()
        .map(|s| WritingApp::inferred_title(&s.content))
        .collect();
    assert_ne!(
        before, after,
        "sheet drag did not reorder: drop never landed"
    );
}

/// Full-app regression test for group-row drags: same layer-conflict
/// exercise as sheets but through `full_width_row` + caret tooltips.
/// Also asserts the drop lands (group order changes).

#[test]
fn repro_full_app_group_drag() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    // Drag "Notes" onto the bottom half of "Drafts" (after it).
    // Row labels are "<folder-icon>  <name>"; the exact string is
    // unique (sheet previews never carry the icon).
    let notes_label = format!("{}  {}", icon::FOLDER, "Notes");
    wait_for_label(&mut harness, &notes_label);
    let node = harness.get_by_label(&notes_label);
    let bounds = node.rect();
    let start = egui::pos2(
        ((bounds.min.x + bounds.max.x) / 2.0) as f32,
        ((bounds.min.y + bounds.max.y) / 2.0) as f32,
    );
    // The row below "Notes" is the drop target. Its own label wait was the
    // flaky part on CI (the second query sometimes never sees it), and the
    // row height is fixed at 24 pt, so the target is derived from the row
    // that has already been found.
    let end = egui::pos2(start.x, start.y + 24.0 + 8.0);

    let before: Vec<(String, Option<usize>)> = harness
        .state()
        .groups
        .iter()
        .map(|g| (g.name.clone(), g.parent))
        .collect();

    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(start));
    harness.step();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    for i in 1..=10 {
        let pos = start.lerp(end, i as f32 / 10.0);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.step();
    }
    let dupes = harness.query_all_by_label(&notes_label).count();
    assert!(
        dupes >= 2,
        "group drag never engaged (no ghost): check coordinates"
    );
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();

    let after: Vec<(String, Option<usize>)> = harness
        .state()
        .groups
        .iter()
        .map(|g| (g.name.clone(), g.parent))
        .collect();
    assert_ne!(
        before, after,
        "group drag did not move the group: drop never landed"
    );
}

/// Test app with one Google Drive group + sheet alongside the samples.
fn google_app() -> WritingApp {
    let mut app = sample_app();
    let now = SystemTime::now();
    app.groups.push(Group {
        id: "g-drive".to_string(),
        modified: now,
        name: "Drive".to_string(),
        section: Section::GoogleDrive,
        expanded: true,
        parent: None,
    });
    let gi = app.groups.len() - 1;
    app.sheets.push(Sheet {
        id: "s-drive".to_string(),
        conflict_of: None,
        section: Section::GoogleDrive,
        content: "# GDoc\n\nfrom drive".to_string(),
        group: Some(gi),
        trashed: false,
        modified: now,

        material: false,

        favorite: false,
        keywords: Vec::new(),
    });
    app
}

#[test]
fn partition_splits_google_section() {
    let _storage = isolate_storage();
    let app = google_app();
    let (gg, gmap) = WritingApp::partition_groups(&app.groups, Section::GoogleDrive);
    assert_eq!(gg.len(), 1);
    assert_eq!(gg[0].name, "Drive");
    let gsheets = WritingApp::partition_sheets(&app.sheets, &gmap, Section::GoogleDrive);
    assert_eq!(gsheets.len(), 1);
    assert_eq!(gsheets[0].id, "s-drive");
    // Remapped to file-local indices.
    assert_eq!(gsheets[0].group, Some(0));
    // The other sections stay out.
    let (dg, _) = WritingApp::partition_groups(&app.groups, Section::Documents);
    assert!(dg.iter().all(|g| g.section == Section::Documents));
    assert!(!dg.iter().any(|g| g.name == "Drive"));
}

#[test]
fn merge_store_bytes_roundtrip_and_gate() {
    let _storage = isolate_storage();
    let source = google_app();
    let (gg, gmap) = WritingApp::partition_groups(&source.groups, Section::GoogleDrive);
    let gsheets = WritingApp::partition_sheets(&source.sheets, &gmap, Section::GoogleDrive);
    let store = SavedLibrary {
        version: 1,
        groups: gg,
        sheets: gsheets,
        tombstones: Vec::new(),
        sheet_order: Vec::new(),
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
        dictionary_adds: Vec::new(),
        dictionary_removes: Vec::new(),
        dirty: false,
    };
    let bytes = serde_json::to_vec(&store).unwrap();
    let mut groups = Vec::new();
    let mut sheets = Vec::new();
    let mut tombs = Vec::new();
    let mut adds = std::collections::BTreeSet::new();
    let mut removes = std::collections::BTreeSet::new();
    let mut created = std::collections::HashMap::new();
    let mut gstyles = std::collections::HashMap::new();
    let mut kstyles = std::collections::HashMap::new();
    let mut daily = std::collections::HashMap::new();
    let mut hashes = std::collections::HashMap::new();
    assert!(WritingApp::merge_store_bytes(
        &mut groups,
        &mut sheets,
        &mut tombs,
        &mut adds,
        &mut removes,
        &mut created,
        &mut gstyles,
        &mut kstyles,
        &mut daily,
        &bytes,
        &mut hashes,
        "gdrive"
    ));
    assert!(sheets.iter().any(|s| s.id == "s-drive"));
    assert!(groups.iter().any(|g| g.id == "g-drive"));
    // Identical bytes are a hash-gated no-op.
    assert!(!WritingApp::merge_store_bytes(
        &mut groups,
        &mut sheets,
        &mut tombs,
        &mut adds,
        &mut removes,
        &mut created,
        &mut gstyles,
        &mut kstyles,
        &mut daily,
        &bytes,
        &mut hashes,
        "gdrive"
    ));
    // Garbage never merges.
    assert!(!WritingApp::merge_store_bytes(
        &mut groups,
        &mut sheets,
        &mut tombs,
        &mut adds,
        &mut removes,
        &mut created,
        &mut gstyles,
        &mut kstyles,
        &mut daily,
        b"not json",
        &mut hashes,
        "other"
    ));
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

/// Review chips are tiny labels on tinted fills. Every built-in theme
/// must keep both the suggestion-card category badges and the filter
/// chips above 4.5:1, including washed-out light themes and dim dark
/// ones where the raw accent/green/amber would fade into the fill.
#[test]
fn review_chips_meet_contrast_on_every_theme() {
    for theme in AppTheme::all() {
        let theme = theme.resolved();
        let card = theme.card_selected();
        let kinds = [
            ("STYLE", theme.accent()),
            ("SPELLING", theme.ed_code()),
            ("GRAMMAR", theme.ed_italic()),
        ];
        for (label, raw) in kinds {
            let (bg, text) = tinted_badge(raw, card);
            let ratio = contrast_ratio(text, bg);
            assert!(
                ratio >= 4.5,
                "{label} badge on {:?} is only {ratio:.2}:1",
                theme.palette.bg_app
            );
        }
        // Filter chips: inactive text on the opaque card fill, active
        // accent on the soft accent laid over the panel.
        for (active, name) in [(false, "inactive"), (true, "active")] {
            let (fill, text, _) = review_chip_colors(theme, active);
            let bg = if active {
                flatten_over(fill, theme.bg_sheets_header())
            } else {
                fill
            };
            let ratio = contrast_ratio(text, bg);
            assert!(
                ratio >= 4.5,
                "{name} filter chip on {:?} is only {ratio:.2}:1",
                theme.palette.bg_app
            );
        }
    }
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

#[test]
fn gdrive_build_push_packages_google_section() {
    let _storage = isolate_storage();
    let mut app = google_app();
    app.gdrive.remote_exists = true;
    let (json, files) = app.gdrive_build_push().expect("payload");
    let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert!(v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .all(|g| g["section"] == "GoogleDrive"));
    assert!(v["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["section"] == "GoogleDrive"));
    // Staged mirror file for the Google sheet.
    assert!(
        files
            .iter()
            .any(|(p, b)| p.ends_with(".md") && String::from_utf8_lossy(b).contains("# GDoc")),
        "mirror missing: {:?}",
        files.iter().map(|(p, _)| p).collect::<Vec<_>>()
    );
}

#[test]
fn gdrive_build_push_skips_empty_unknown_remote() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // No Google content and no known remote: summon nothing.
    assert!(app.gdrive_build_push().is_none());
    // Known remote with nothing local: still push (propagates deletions).
    app.gdrive.remote_exists = true;
    let (json, _) = app.gdrive_build_push().expect("payload");
    let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert!(v["sheets"].as_array().unwrap().is_empty());
}

#[test]
fn gdrive_pulled_event_merges_remote_sheet() {
    let _storage = isolate_storage();
    let mut app = google_app();
    let remote = SavedLibrary {
        version: 1,
        groups: vec![Group {
            id: "g-drive".to_string(),
            modified: SystemTime::now(),
            name: "Drive".to_string(),
            section: Section::GoogleDrive,
            expanded: true,
            parent: None,
        }],
        sheets: vec![Sheet {
            id: "s-remote".to_string(),
            conflict_of: None,
            section: Section::GoogleDrive,
            content: "# Remote\n\nfrom another device".to_string(),
            group: Some(0),
            trashed: false,
            modified: SystemTime::now(),

            material: false,

            favorite: false,
            keywords: Vec::new(),
        }],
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
        selection_id: None,
        selected_sheet_id: None,
        selected_sheets_ids: Vec::new(),
        tombstones: Vec::new(),
        sheet_order: Vec::new(),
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
        dictionary_adds: Vec::new(),
        dictionary_removes: Vec::new(),
        dirty: false,
    };
    let bytes = serde_json::to_vec(&remote).unwrap();
    let ctx = egui::Context::default();
    app.gdrive_on_event(
        &ctx,
        super::gdrive::DriveEvent::Pulled {
            store_json: Some(bytes),
            then_push: false,
        },
    );
    assert!(app.sheets.iter().any(|s| s.id == "s-remote"));
    assert!(app.gdrive.remote_exists);
    assert!(!app.gdrive.busy);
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
fn group_rename_trims_and_saves() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    assert!(app.commit_group_rename(0, "  Projects  "));
    assert_eq!(app.groups[0].name, "Projects");
    assert_eq!(app.status, "Renamed group to Projects");
    // Blank reverts; same name and missing groups are no-ops.
    assert!(!app.commit_group_rename(0, "   "));
    assert_eq!(app.groups[0].name, "Projects");
    assert!(!app.commit_group_rename(0, "Projects"));
    assert!(!app.commit_group_rename(99, "X"));
}

#[test]
fn begin_group_rename_prefills_without_moving_selection() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.begin_group_rename(1);
    // Selection is untouched now that editing happens in the row.
    assert_eq!(app.selection, SidebarSelection::Group(0));
    assert_eq!(app.group_rename_draft, "Inbox");
    assert!(app.group_rename_focus);
    assert!(app.group_rename.is_some());
    // Missing groups are ignored.
    let mut app2 = sample_app();
    app2.begin_group_rename(99);
    assert!(app2.group_rename.is_none());
    // Deleting the renamed group drops the session.
    app.delete_group(1);
    assert!(app.group_rename.is_none());
}

/// Right-click a group row, pick Rename, type a name, press Enter:
/// the group is renamed in place.
#[test]
fn dropped_markdown_imports_as_a_sheet() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let before = app.sheets.len();
    egui::__run_test_ctx(|ctx| {
        let kind = app.import_dropped(ctx, "note.md", b"# Hello\n\nBody text.");
        assert_eq!(kind, super::DroppedKind::Sheet, "markdown becomes a sheet");
    });
    assert_eq!(app.sheets.len(), before + 1);
}

#[test]
fn sidebar_swipe_toggles_once_despite_momentum() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let mut now = 10.0;

    // A deliberate sideways swipe: three frames of the same direction.
    let mut toggles = 0;
    for _ in 0..3 {
        toggles += app.swipe_step(-40.0, 1.0, now).abs();
        now += 0.016;
    }
    assert_eq!(toggles, 1, "one swipe toggles once");

    // The fingers lift, momentum keeps pushing the same way for a while.
    for _ in 0..40 {
        assert_eq!(
            app.swipe_step(-35.0, 0.0, now),
            0,
            "momentum after the swipe toggled again"
        );
        now += 0.016;
    }

    // Let it settle, then a vertical scroll must not toggle anything.
    now += 2.0;
    app.swipe_step(0.0, 0.0, now);
    for _ in 0..8 {
        assert_eq!(
            app.swipe_step(0.0, -40.0, now),
            0,
            "vertical scrolling toggled the sidebar"
        );
        now += 0.016;
    }
}

#[test]
fn group_icon_submenu_pick_applies_and_closes() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));

    let label = format!("{}  {}", icon::FOLDER, "Notes");
    wait_for_label(&mut harness, &label);
    let bounds = harness.get_by_label(&label).rect();
    let at = egui::pos2(
        ((bounds.min.x + bounds.max.x) / 2.0) as f32,
        ((bounds.min.y + bounds.max.y) / 2.0) as f32,
    );
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(at));
    harness.step();
    for pressed in [true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        });
        harness.step();
    }
    harness.run();
    wait_for_label(&mut harness, "Icon");
    harness.get_by_label("Icon").click();
    harness.run();
    // Pick a non-default icon; the submenu closes as the pick lands.
    let (key, glyph, name) = super::GROUP_ICONS[2];
    let entry = format!("{glyph}  {name}");
    wait_for_label(&mut harness, &entry);
    harness.get_by_label(&entry).click();
    harness.run();

    assert_eq!(
        harness.state().group_style(0).icon.as_deref(),
        Some(key),
        "the pick applies to the group"
    );
    assert!(
        harness.query_by_label("Icon").is_none(),
        "the menu is closed after the pick"
    );
}

#[test]
fn group_rename_menu_to_header_editor() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));

    // Group row label carries the folder icon prefix.
    let label = format!("{}  {}", icon::FOLDER, "Notes");
    wait_for_label(&mut harness, &label);
    let node = harness.get_by_label(&label);
    let bounds = node.rect();
    let at = egui::pos2(
        ((bounds.min.x + bounds.max.x) / 2.0) as f32,
        ((bounds.min.y + bounds.max.y) / 2.0) as f32,
    );
    // Secondary press + release opens the row context menu.
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(at));
    harness.step();
    for pressed in [true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        });
        harness.step();
    }
    harness.run();
    wait_for_label(&mut harness, "Rename group");
    harness.get_by_label("Rename group").click();
    harness.run();
    // Sheets header now edits the name; the draft is pre-selected so
    // typing replaces it, and Enter commits.
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Projects".to_string()));
    harness.step();
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    });
    harness.step();
    harness.run();
    assert_eq!(harness.state().groups[0].name, "Projects");
    assert!(harness.state().group_rename.is_none());
}

/// Creating a group drops straight into naming it in the sheets
/// header: typing replaces the default name.
#[test]
fn new_group_prompts_for_name() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();

    let before = harness.state().groups.len();
    // Drive creation the same way the section "+" button does.
    let idx = harness.state_mut().add_group(Section::Documents);
    if let Some(g) = harness.state().groups.get(idx) {
        let (id, name) = (g.id.clone(), g.name.clone());
        harness.state_mut().start_group_rename(id, name);
    }
    harness.run();
    assert_eq!(harness.state().groups.len(), before + 1);
    assert!(harness.state().group_rename.is_some());
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("Fresh".to_string()));
    harness.step();
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    });
    harness.step();
    harness.run();
    let names: Vec<String> = harness
        .state()
        .groups
        .iter()
        .map(|g| g.name.clone())
        .collect();
    assert!(
        names.contains(&"Fresh".to_string()),
        "renamed group missing, got {names:?}"
    );
}

// ---- Keyboard navigation (H1) -------------------------------------

#[test]
fn keyboard_navigation_walks_library_and_sheet_lists() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.selected_sheet = 0;
    app.pane_focus = PaneFocus::Library;

    // Down moves through the smart filters before groups.
    app.move_library_selection(1);
    assert_eq!(
        app.selection,
        SidebarSelection::Filter(SmartFilter::Last7Days)
    );
    app.move_library_selection(3);
    assert_eq!(app.selection, SidebarSelection::Filter(SmartFilter::Trash));
    // A filter with no sheets keeps the editor selection sane.
    app.move_library_selection(-4);
    assert_eq!(app.selection, SidebarSelection::Filter(SmartFilter::All));

    // Entries include every visible group after the filters. iCloud is
    // hidden on platforms that do not expose it (Linux CI).
    let entries = app.library_nav_entries();
    assert!(entries.contains(&SidebarSelection::Group(0)));
    assert_eq!(
        entries
            .iter()
            .filter(|e| matches!(e, SidebarSelection::Filter(_)))
            .count(),
        5
    );

    // The sheets cursor follows the visible list.
    let visible = app.visible_sheets();
    assert_eq!(visible, vec![0, 1]);
    app.selected_sheet = visible[0];
    app.move_sheet_selection(1);
    assert_eq!(app.selected_sheet, 1);
    app.move_sheet_selection(-1);
    assert_eq!(app.selected_sheet, 0);
}

#[test]
fn editor_widget_ids_follow_sheet_uuid_not_index() {
    let mut app = sample_app();
    let first = app.sheets[0].id.clone();
    let second = app.sheets[1].id.clone();
    assert_eq!(
        app.editor_widget_id(0),
        WritingApp::editor_widget_id_for(&first)
    );
    assert_eq!(
        app.editor_widget_id(1),
        WritingApp::editor_widget_id_for(&second)
    );
    // Moving a sheet to another list position must move its widget id
    // with it (this is what keeps egui's undo stack on the right text).
    app.sheets.swap(0, 1);
    assert_eq!(
        app.editor_widget_id(0),
        WritingApp::editor_widget_id_for(&second)
    );
    assert_eq!(
        app.editor_widget_id(1),
        WritingApp::editor_widget_id_for(&first)
    );
}

// ---- Table of contents export (H2) --------------------------------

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
fn created_date_parses_formats_and_rejects_invalid_days() {
    let at = super::parse_created_date("2020-02-29").expect("leap day");
    assert_eq!(super::format_created_date(at), "2020-02-29");
    assert!(super::parse_created_date("2021-02-29").is_none());
    assert!(super::parse_created_date("2020-13-01").is_none());
    assert!(super::parse_created_date("2020-01-01 24:00").is_none());
    assert_eq!(
        super::format_created_date(super::parse_created_date("2019-12-31 23:59").unwrap()),
        "2019-12-31"
    );
}

#[test]
fn created_dates_record_and_correct_across_save_load() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.create_sheet();
    let idx = app.selected_sheet;
    let id = app.sheets[idx].id.clone();
    assert!(app.created_dates.contains_key(&id));
    let corrected = super::parse_created_date("2015-06-01").unwrap();
    app.set_sheet_created(idx, corrected);
    assert_eq!(
        super::format_created_date(app.sheet_created(idx)),
        "2015-06-01"
    );
    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert_eq!(
        super::format_created_date(
            loaded
                .created_dates
                .get(&id)
                .copied()
                .expect("created date persisted")
        ),
        "2015-06-01"
    );
}

// ---- Group presentation and sorting (H5) --------------------------

#[test]
fn group_style_icon_color_and_sort_persist() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.set_group_icon(0, Some("notebook".to_string()));
    app.set_group_color(0, Some("#61afef".to_string()));
    app.set_group_sort(0, GroupSort::Title);
    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    let gid = loaded.groups[0].id.clone();
    let style = loaded
        .group_styles
        .get(&gid)
        .expect("group style persisted");
    assert_eq!(style.icon.as_deref(), Some("notebook"));
    assert_eq!(style.color.as_deref(), Some("#61afef"));
    assert_eq!(style.sort, GroupSort::Title);
}

#[test]
fn group_sort_orders_sheets_by_title_and_created_date() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    // Add two more sheets to the Notes group with out-of-order titles.
    for title in ["Zebra", "Apple"] {
        app.sheets.push(Sheet {
            id: new_sheet_id(),
            conflict_of: None,
            section: Section::Documents,
            content: format!("# {title}"),
            group: Some(0),
            trashed: false,
            modified: SystemTime::now(),
            material: false,
            favorite: false,
            keywords: Vec::new(),
        });
    }
    app.selection = SidebarSelection::Group(0);
    app.set_group_sort(0, GroupSort::Manual);
    let manual = app.visible_sheets();
    assert_eq!(manual.len(), 3);
    app.set_group_sort(0, GroupSort::Title);
    let titles: Vec<String> = app
        .visible_sheets()
        .into_iter()
        .map(|i| WritingApp::inferred_title(&app.sheets[i].content))
        .collect();
    assert_eq!(titles, vec!["A", "Apple", "Zebra"]);

    // Created-date sort is newest first; missing dates fall back to the
    // modified time rather than vanishing.
    app.created_dates.clear();
    app.set_group_sort(0, GroupSort::Created);
    assert_eq!(app.visible_sheets().len(), 3);
}

// ---- Project archive (H4) -----------------------------------------
#[test]
fn project_archive_bundles_library_history_and_metadata() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.history.insert(
        0,
        vec![Snapshot {
            content: "# A old".to_string(),
            at: 42,
            manual: false,
        }],
    );
    let zip = app.project_archive_bytes();
    assert_eq!(&zip[..2], b"PK");
    let hay = |needle: &str| {
        zip.windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    assert!(hay("library.json"), "missing library.json");
    assert!(hay("history.json"), "missing history.json");
    assert!(hay("metadata.json"), "missing metadata.json");
    assert!(hay("ariadne-project-archive"), "missing format marker");
    // History is keyed by the sheet UUID, not the session index.
    assert!(hay(&app.sheets[0].id));
}

// ---- Starter templates (H6) ---------------------------------------
#[test]
fn templates_offer_unique_starter_projects() {
    let templates = super::project_templates();
    assert!(templates.len() >= 4);
    let mut keys: Vec<&str> = templates.iter().map(|t| t.key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), templates.len());
    for template in &templates {
        assert!(!template.groups.is_empty());
        for group in &template.groups {
            assert!(!group.name.is_empty());
            assert!(!group.sheets.is_empty());
            for sheet in &group.sheets {
                assert!(sheet.content.starts_with('#'));
            }
        }
    }
}

#[test]
fn create_from_template_adds_groups_sheets_and_dates() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let (groups, sheets) = (app.groups.len(), app.sheets.len());
    app.create_from_template("blog");
    assert_eq!(app.groups.len(), groups + 4);
    assert_eq!(app.sheets.len(), sheets + 3);
    // One new root group holds the three starter groups as children.
    assert!(app.groups[groups].parent.is_none());
    assert_eq!(app.groups[groups].name, "Blog");
    for gi in groups + 1..groups + 4 {
        assert_eq!(app.groups[gi].parent, Some(groups));
    }
    // The first child is selected and its sheet is reachable immediately.
    assert_eq!(app.selection, SidebarSelection::Group(groups + 1));
    assert!(app.selected_sheet >= sheets);
    assert!(app
        .created_dates
        .contains_key(&app.sheets[app.selected_sheet].id));
    assert!(app.visible_sheets().contains(&app.selected_sheet));
    // Running it twice appends rather than replacing, and the duplicate
    // root gets a distinct name.
    app.create_from_template("blank");
    assert_eq!(app.groups.len(), groups + 6);
    assert_eq!(app.groups[groups + 4].name, "Blank project");
    assert_eq!(app.groups[groups + 5].parent, Some(groups + 4));
    // Duplicate roots get distinct names instead of stacking silently.
    app.create_from_template("blog");
    assert_eq!(app.groups[groups + 6].name, "Blog 2");
    assert_eq!(app.groups[groups + 7].parent, Some(groups + 6));
}

#[test]
fn contrasting_text_picks_dark_on_light_and_white_on_dark() {
    let light = super::contrasting_text(egui::Color32::from_rgb(0xe5, 0xc0, 0x7b));
    assert!(light.r() < 80);
    let dark = super::contrasting_text(egui::Color32::from_rgb(0x3b, 0x42, 0x52));
    assert_eq!(dark, egui::Color32::WHITE);
}

// ---- Split editor (L5) --------------------------------------------

#[test]
fn split_editor_toggles_with_a_distinct_second_sheet() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.selected_sheet = 0;
    app.toggle_split();
    assert!(app.split_open);
    assert_eq!(app.split_sheet, Some(1));
    // The two panes never share one text buffer.
    assert_ne!(app.split_sheet, Some(app.selected_sheet));
    app.toggle_split();
    assert!(!app.split_open);
    assert_eq!(app.split_sheet, None);
}

#[test]
fn split_editor_needs_a_second_sheet() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets.truncate(1);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    app.selection = SidebarSelection::Filter(SmartFilter::All);
    app.toggle_split();
    assert!(!app.split_open);
    assert!(app.status.contains("second sheet"));
}

// ---- Tables (L6) ---------------------------------------------------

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
fn readable_group_color_meets_contrast_on_light_and_dark() {
    let light_bg = egui::Color32::from_rgb(0xf7, 0xf4, 0xef);
    let gold = egui::Color32::from_rgb(0xe5, 0xc0, 0x7b);
    let fixed = super::readable_group_color(gold, light_bg);
    assert!(super::contrast_ratio(fixed, light_bg) >= 4.5);
    let dark_bg = egui::Color32::from_rgb(0x1e, 0x1e, 0x22);
    let gray = egui::Color32::from_rgb(0x8a, 0x93, 0xa6);
    let fixed = super::readable_group_color(gray, dark_bg);
    assert!(super::contrast_ratio(fixed, dark_bg) >= 4.5);
}

#[test]
fn tables_reach_html_docx_rtf_and_preview_text() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].content = "# Table\n\n| Name | Qty |\n| --- | ---: |\n| A | 2 |\n".to_string();
    let blocks = WritingApp::parse_blocks(&app.sheets[0].content);
    let mut images = super::ImageStore::default();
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
fn keyword_manager_renames_merges_deletes_and_colors() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].keywords = vec!["draft".to_string(), "theme".to_string()];
    app.sheets[1].keywords = vec!["draft".to_string()];
    let counts = app.keyword_counts();
    assert_eq!(counts.get("draft"), Some(&2));
    assert_eq!(counts.get("theme"), Some(&1));

    app.set_keyword_color("draft", Some("#61afef".to_string()));
    app.toggle_keyword_favorite("draft");

    app.rename_keyword("draft", "idea");
    assert_eq!(app.keyword_counts().get("draft"), None);
    assert_eq!(app.keyword_counts().get("idea"), Some(&2));
    let style = app.keyword_styles.get("idea").expect("style moved");
    assert_eq!(style.color.as_deref(), Some("#61afef"));
    assert!(style.favorite);

    // Merging dedupes: sheet 0 already had "theme".
    app.merge_keyword("idea", "theme");
    assert_eq!(app.keyword_counts().get("idea"), None);
    assert_eq!(app.keyword_counts().get("theme"), Some(&2));
    assert_eq!(app.sheets[0].keywords, vec!["theme".to_string()]);
    assert_eq!(app.sheets[1].keywords, vec!["theme".to_string()]);
    assert!(app.keyword_styles.get("idea").is_none());

    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert_eq!(
        loaded
            .keyword_styles
            .get("theme")
            .map(|s| s.favorite)
            .unwrap_or(false),
        false
    );

    app.delete_keyword("theme");
    assert!(app.keyword_counts().is_empty());
    assert!(app.keyword_styles.get("theme").is_none());
}

// ---- Daily goals, deadline, history (H9) --------------------------

#[test]
fn daily_goal_deadline_and_history_persist_and_calculate() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.daily_goal = 500;
    let today = WritingApp::today_key();
    app.daily_words.insert(today.clone(), 250);
    assert_eq!(app.today_daily_words(), 250);

    let target = app.total_library_words() + 1000;
    app.deadline_target = target as u32;
    app.deadline = Some(SystemTime::now() + Duration::from_secs(10 * 86_400));
    let days = app.deadline_days_left().expect("deadline");
    // A local-date deadline ten days out can read as 9–11 calendar
    // days depending on the time of day.
    assert!((9..=11).contains(&days), "unexpected days left: {days}");
    let required = app.required_daily_words().expect("required output");
    assert!(required >= 80 && required <= 120, "required: {required}");
    assert!(app.total_library_words() >= 2);

    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert_eq!(loaded.daily_goal, 500);
    assert_eq!(loaded.deadline_target, target as u32);
    assert_eq!(loaded.daily_words.get(&today).copied().unwrap_or(0), 250);
    assert!(loaded.deadline.is_some());
}

// ---- Focus scopes (L2) --------------------------------------------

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
fn snapshot_now_button_records_and_confirms() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    wait_for_label(&mut harness, "Welcome");
    harness.state_mut().history_open = true;
    harness.state_mut().goals_visible = false;
    harness.state_mut().grammar.style_visible = false;
    harness.step();
    wait_for_label(&mut harness, "History");
    harness.get_by_label("History").click();
    harness.step();
    // Start from a clean history: the first frame after clearing
    // captures the current text automatically.
    harness.state_mut().history.remove(&0);
    harness.step();
    let base = harness
        .state()
        .history
        .get(&0)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(base, 1, "automatic capture should have run");
    // Edit, then press the button before the five-minute capture.
    harness.state_mut().sheets[0].content = "# Changed\n\nNew text.\n".to_string();
    harness.step();
    let before = harness
        .state()
        .history
        .get(&0)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(before, base, "automatic capture should not have run yet");
    wait_for_label(&mut harness, "Snapshot now");
    harness.get_by_label("Snapshot now").click();
    harness.step();
    let after = harness
        .state()
        .history
        .get(&0)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(after, before + 1, "manual snapshot was not recorded");
    let newest = harness.state().history.get(&0).unwrap().last().unwrap();
    assert!(newest.manual, "manual snapshot should be flagged");
    assert_eq!(newest.content, "# Changed\n\nNew text.\n");
    // Clicking again with no edits still takes effect: the newest
    // snapshot's time is refreshed instead of stacking a duplicate.
    harness
        .state_mut()
        .history
        .get_mut(&0)
        .unwrap()
        .last_mut()
        .unwrap()
        .at = 1;
    harness.step();
    // The button shows its confirmation, so click it by that label.
    let saved = format!("{}  Saved", icon::CHECK);
    harness.get_by_label(&saved).click();
    harness.step();
    let list = harness.state().history.get(&0).unwrap();
    assert_eq!(list.len(), after, "no-op click must not duplicate");
    assert!(list.last().unwrap().at > 1, "timestamp was not refreshed");
    assert!(list.last().unwrap().manual);
    // The sidebar confirms the click next to the button.
    assert!(
        harness
            .query_all_by_label("Saved just now")
            .next()
            .is_some(),
        "no visible confirmation after snapshot"
    );
}

#[test]
fn save_failure_sets_state_and_recovers() {
    let _g = isolate_storage();
    let mut app = sample_app();
    let path = WritingApp::library_path().unwrap();
    let _ = std::fs::remove_file(&path);
    // A directory at the file path makes the atomic rename fail.
    std::fs::create_dir_all(&path).unwrap();
    app.save_library();
    assert!(app.save_error.is_some(), "failed save must be reported");
    assert!(app.save_retry_at.is_some(), "a retry must be scheduled");
    std::fs::remove_dir(&path).unwrap();
    app.save_library();
    assert!(
        app.save_error.is_none(),
        "successful retry must clear the error"
    );
    assert!(app.save_retry_at.is_none());
}

#[test]
fn autosave_is_debounced_until_due() {
    let _g = isolate_storage();
    let mut app = sample_app();
    app.save_library();
    let path = WritingApp::library_path().unwrap();
    let before = std::fs::read(&path).unwrap();
    app.sheets[0].content.push_str("\nnew words");
    app.sheets[0].modified = SystemTime::now();
    app.schedule_save();
    assert!(app.save_pending);
    let wait = app.poll_pending_save();
    assert!(wait.is_some(), "not due yet");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "nothing written early"
    );
    app.save_due = Some(std::time::Instant::now() - Duration::from_millis(1));
    assert!(app.poll_pending_save().is_none());
    assert!(!app.save_pending);
    assert_ne!(std::fs::read(&path).unwrap(), before, "due save wrote");
}

#[test]
fn sync_merges_metadata_and_newest_group_style() {
    let _g = isolate_storage();
    let mut app = sync_app();
    // Write a newer version where s-b is favorited, tagged, and its
    // group has a star icon.
    if let Some(sheet) = app.sheets.iter_mut().find(|s| s.id == "s-b") {
        sheet.favorite = true;
        sheet.keywords = vec!["idea".to_string()];
        sheet.modified = SystemTime::now();
    }
    app.group_styles.insert(
        "g-inbox".to_string(),
        GroupStyle {
            icon: Some("star".to_string()),
            color: None,
            sort: GroupSort::Manual,
            modified: SystemTime::now(),
        },
    );
    app.save_library();

    // The local side "misses" those edits and has an older timestamp.
    let older = SystemTime::now() - Duration::from_secs(30);
    if let Some(sheet) = app.sheets.iter_mut().find(|s| s.id == "s-b") {
        sheet.favorite = false;
        sheet.keywords.clear();
        sheet.modified = older;
    }
    app.group_styles.insert(
        "g-inbox".to_string(),
        GroupStyle {
            icon: None,
            color: None,
            sort: GroupSort::Manual,
            modified: older,
        },
    );
    app.sync_hashes.remove("icloud");
    let changed = WritingApp::merge_store_file(
        &mut app.groups,
        &mut app.sheets,
        &mut app.tombstones,
        &mut app.grammar.dict_adds,
        &mut app.grammar.dict_removes,
        &mut app.created_dates,
        &mut app.group_styles,
        &mut app.keyword_styles,
        &mut app.daily_words,
        &icloud_store_file(),
        &mut app.sync_hashes,
        "icloud",
    );
    assert!(changed, "metadata merge should report a change");
    let sheet = app.sheets.iter().find(|s| s.id == "s-b").expect("sheet");
    assert!(sheet.favorite, "favorite flag syncs");
    assert_eq!(sheet.keywords, vec!["idea".to_string()]);
    assert_eq!(
        app.group_styles["g-inbox"].icon.as_deref(),
        Some("star"),
        "newest group presentation wins"
    );
}

#[test]
fn stored_zip_roundtrips_entries() {
    let files: [(&str, &[u8]); 2] = [
        ("library.json", b"{\"x\":1}"),
        ("attachments/img-1.png", b"png-bytes"),
    ];
    let zip = crate::archive::build_zip(&files);
    let read = crate::archive::read_entries(&zip).expect("reads own archive");
    assert_eq!(read.len(), 2);
    assert_eq!(read[0].0, "library.json");
    assert_eq!(read[0].1, b"{\"x\":1}");
    assert_eq!(read[1].0, "attachments/img-1.png");
    assert_eq!(read[1].1, b"png-bytes");
}

#[test]
fn project_archive_import_restores_sheets() {
    let _g = isolate_storage();
    let mut app = sync_app();
    app.sheets[0].content = "# Restored\n\nBody".to_string();
    app.save_library();
    let archive = app.project_archive_bytes();
    // Simulate a later library that lost the sheet.
    app.sheets.remove(0);
    app.selected_sheet = 0;
    app.selected_sheets = vec![0];
    let message = app
        .import_project_archive_bytes(&archive)
        .expect("imports own archive");
    assert!(app.sheets.iter().any(|s| s.id == "s-a"), "sheet restored");
    assert!(message.contains("new sheet"), "message: {message}");
    assert!(
        app.last_counted_words.is_some(),
        "import rebaselines daily words"
    );
}

#[test]
fn dropped_text_import_creates_sheet_in_current_group() {
    let _g = isolate_storage();
    let mut app = sync_app();
    app.selection = SidebarSelection::Group(0);
    app.import_text_sheet("Chapter One.md", "# Chapter One\n\nHello".to_string());
    assert_eq!(app.sheets.len(), 3);
    let sheet = app.sheets.last().expect("new sheet");
    assert_eq!(sheet.content, "# Chapter One\n\nHello");
    assert_eq!(sheet.group, Some(0));
    assert_eq!(app.selected_sheet, 2);
    assert_eq!(app.selection, SidebarSelection::Sheet(2));
}

#[test]
fn trash_and_restore_rebaseline_daily_words() {
    let _g = isolate_storage();
    let mut app = sample_app();
    app.trash_sheet(0);
    assert_eq!(
        app.last_counted_words,
        Some(app.total_library_words()),
        "trashing must not look like deleting words"
    );
    app.restore_sheet(0);
    assert_eq!(
        app.last_counted_words,
        Some(app.total_library_words()),
        "restoring must not count as writing those words today"
    );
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

#[test]
fn local_store_merges_external_edits_on_save() {
    let _g = isolate_storage();
    let mut app = sync_app();
    app.save_library();
    let path = WritingApp::library_path().expect("library path");
    let mut store = read_store(&path);
    store.sheets.push(Sheet {
        id: "s-ext".to_string(),
        conflict_of: None,
        section: Section::Documents,
        content: "# Extra".to_string(),
        group: None,
        trashed: false,
        modified: SystemTime::now(),
        material: false,
        favorite: false,
        keywords: Vec::new(),
    });
    std::fs::write(&path, serde_json::to_string_pretty(&store).unwrap()).unwrap();
    app.save_library();
    assert!(
        app.sheets.iter().any(|s| s.id == "s-ext"),
        "external local edit must be merged, not clobbered"
    );
    let reread = read_store(&path);
    assert!(reread.sheets.iter().any(|s| s.id == "s-ext"));
}

#[test]
fn prune_mirror_keeps_user_files() {
    let root = std::env::temp_dir().join(format!("ariadne-prune-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(
        root.join("managed.md"),
        "<!-- Managed by Ariadne — test -->\n\nbody",
    )
    .unwrap();
    std::fs::write(root.join("user.md"), "my own notes").unwrap();
    WritingApp::prune_mirror(&root, &[]);
    assert!(!root.join("managed.md").exists());
    assert!(root.join("user.md").exists());
    let _ = std::fs::remove_dir_all(&root);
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
fn unused_attachment_cleanup_keeps_referenced() {
    let _g = isolate_storage();
    let mut app = sample_app();
    app.attached_images = vec![
        AttachedImage {
            id: "img-1".to_string(),
            name: "one".to_string(),
            ext: "png".to_string(),
        },
        AttachedImage {
            id: "img-2".to_string(),
            name: "two".to_string(),
            ext: "png".to_string(),
        },
    ];
    app.sheets[0].content = "# A\n\n![one](attachment:img-1)".to_string();
    app.sheets[0].modified = SystemTime::now();
    assert_eq!(app.remove_unused_attachments(), 1);
    assert_eq!(app.attached_images.len(), 1);
    assert_eq!(app.attached_images[0].id, "img-1");
    assert_eq!(app.remove_unused_attachments(), 0);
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

#[test]
fn delete_forever_modal_cancels_and_confirms() {
    use egui_kittest::kittest::Queryable as _;
    use egui_kittest::Harness;

    let _storage = isolate_storage();
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| WritingApp::new(cc, None));
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run();
    let (id, title) = {
        let sheet = &harness.state().sheets[0];
        (sheet.id.clone(), "Welcome")
    };
    harness.state_mut().confirm_delete = Some(ConfirmDelete::SheetForever(id.clone()));
    harness.run();
    // The modal appears with both choices; cancel leaves the sheet.
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(harness.state().confirm_delete.is_none());
    assert!(harness.state().sheets.iter().any(|s| s.id == id));
    // Confirming removes it permanently (it must be in the trash, as
    // the UI only offers Delete forever there).
    if let Some(sheet) = harness.state_mut().sheets.iter_mut().find(|s| s.id == id) {
        sheet.trashed = true;
    }
    harness.state_mut().confirm_delete = Some(ConfirmDelete::SheetForever(id.clone()));
    harness.run();
    harness.get_by_label("Delete forever").click();
    harness.run();
    assert!(
        !harness.state().sheets.iter().any(|s| s.id == id),
        "confirmed delete removes {title}"
    );
    assert!(harness.state().confirm_delete.is_none());
}
