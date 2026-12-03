//! Prefs tests.

use super::*;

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
    assert_eq!(crate::sanitize_ui_scale(0.1), 0.75);
    assert_eq!(crate::sanitize_ui_scale(9.0), 2.0);
    assert_eq!(crate::sanitize_ui_scale(f32::NAN), 1.0);
    assert_eq!(crate::sanitize_ui_scale(1.25), 1.25);
    assert_eq!(crate::sanitize_scroll_speed(0.1), 0.25);
    assert_eq!(crate::sanitize_scroll_speed(8.0), 4.0);
    assert_eq!(crate::sanitize_scroll_speed(f32::NAN), 1.75);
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
fn editor_font_size_defaults_and_persists() {
    let _storage = isolate_storage();
    assert_eq!(crate::default_editor_font_size(), 17.0);
    let mut app = sample_app();
    assert_eq!(app.editor_font_size, 17.0);
    app.editor_font_size = 21.0;
    app.save_library();
    let back = WritingApp::load_library().expect("reloads");
    assert_eq!(back.editor_font_size, 21.0);
    // Out-of-range saved values are clamped on load, not rejected.
    assert_eq!(crate::sanitize_editor_font_size(500.0), 32.0);
    assert_eq!(crate::sanitize_editor_font_size(2.0), 8.0);
    assert_eq!(crate::sanitize_editor_font_size(f32::NAN), 17.0);
    assert_eq!(crate::sanitize_editor_font_size(21.0), 21.0);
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
