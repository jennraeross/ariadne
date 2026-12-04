//! Library tests.

use super::*;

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

#[test]
fn sheet_drag_reorder_moves_selection_block() {
    let _storage = isolate_storage();
    let mut app = reorder_fixture(4);
    let s1 = app.sheets[1].id.clone();
    let s2 = app.sheets[2].id.clone();
    app.history.insert(
        s1.clone(),
        vec![Snapshot {
            content: "# S1\n".to_string(),
            at: 1,
            manual: false,
        }],
    );
    app.history.insert(
        s2.clone(),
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
    assert_eq!(app.sheets[2].id, s1);
    assert_eq!(app.sheets[3].id, s2);
    assert_eq!(app.history.get(&s1).unwrap()[0].content, "# S1\n");
    assert_eq!(app.history.get(&s2).unwrap()[0].content, "# S2\n");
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
    let (key, glyph, name) = crate::GROUP_ICONS[2];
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
fn created_date_parses_formats_and_rejects_invalid_days() {
    let at = crate::parse_created_date("2020-02-29").expect("leap day");
    assert_eq!(crate::format_created_date(at), "2020-02-29");
    assert!(crate::parse_created_date("2021-02-29").is_none());
    assert!(crate::parse_created_date("2020-13-01").is_none());
    assert!(crate::parse_created_date("2020-01-01 24:00").is_none());
    assert_eq!(
        crate::format_created_date(crate::parse_created_date("2019-12-31 23:59").unwrap()),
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
    let corrected = crate::parse_created_date("2015-06-01").unwrap();
    app.set_sheet_created(idx, corrected);
    assert_eq!(
        crate::format_created_date(app.sheet_created(idx)),
        "2015-06-01"
    );
    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert_eq!(
        crate::format_created_date(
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

// ---- Starter templates (H6) ---------------------------------------
#[test]
fn templates_offer_unique_starter_projects() {
    let templates = crate::project_templates();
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
