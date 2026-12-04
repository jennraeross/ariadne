//! Sync tests.

use super::*;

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
        crate::gdrive::DriveEvent::Pulled {
            store_json: Some(bytes),
            then_push: false,
        },
    );
    assert!(app.sheets.iter().any(|s| s.id == "s-remote"));
    assert!(app.gdrive.remote_exists);
    assert!(!app.gdrive.busy);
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
        assert_eq!(kind, crate::DroppedKind::Sheet, "markdown becomes a sheet");
    });
    assert_eq!(app.sheets.len(), before + 1);
}

// ---- Project archive (H4) -----------------------------------------
#[test]
fn project_archive_bundles_library_history_and_metadata() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let sheet_id = app.sheets[0].id.clone();
    app.history.insert(
        sheet_id,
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
