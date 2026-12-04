//! Unit tests, split by area. Everything shares one fixture set — the storage
//! guard, the sample library builders — which lives here; the tests themselves
//! sit in the module for the part of the app they exercise.

use super::{
    default_editor_font_size, default_scroll_speed, grammar, new_group_id, new_sheet_id,
    pdf_family_for, AppTheme, AttachedImage, Block, ConfirmDelete, DropZone, ExportAlign,
    ExportFormat, ExportTheme, FocusScope, GdriveSync, GrammarState, Group, GroupSort, GroupStyle,
    MarkupKind, PaletteCommand, PaneFocus, PdfFamily, PresentAspect, PresentTab, PreviewCache,
    PreviewDoc, PreviewItem, ResolvedTheme, SavedLibrary, Section, SettingsTab, Sheet,
    SidebarSelection, SlideLayout, SmartFilter, Snapshot, StyleEditState, Tombstone, UpdateState,
    UpdateStatus, WindowState, WritingApp,
};
use crate::ui::color::{
    contrasting_text, flatten_over, full_width_row, full_width_row_label, readable_group_color,
};
use egui::Color32;

use crate::export::styles::{MANUSCRIPT_STYLE, PAPERBACK_STYLE, PROFESSIONAL_STYLE, STUDENT_STYLE};
use crate::icons as icon;
use crate::theme::desktop::omarchy_palette;
use crate::ui::color::{contrast_ratio, review_chip_colors, tinted_badge};
use std::time::{Duration, SystemTime};

mod editor;
mod export;
mod library;
mod prefs;
mod present;
mod preview;
mod proofing;
mod styles;
mod sync;
mod ui;

/// Runs a frame and drops the texture deltas: epaint panics if a
/// `TexturesDelta` is dropped unapplied, and these tests draw no textures.
fn run_frame(ctx: &egui::Context, input: egui::RawInput, f: impl FnMut(&mut egui::Ui)) {
    let mut output = ctx.run_ui(input, f);
    output.textures_delta.clear();
}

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
        mirror_error: None,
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

fn sheet_titles(app: &WritingApp) -> Vec<String> {
    app.sheets
        .iter()
        .map(|s| WritingApp::inferred_title(&s.content))
        .collect()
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
        mirror_error: None,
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
