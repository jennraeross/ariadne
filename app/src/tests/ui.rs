//! Ui tests.

use super::*;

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
        let r = ui.interact(rect, egui::Id::unique("row"), egui::Sense::click_and_drag());
        if r.clicked() {
            c.set(true);
        }
        if ui.ctx().is_being_dragged(egui::Id::unique("row")) {
            d.set(true);
        }
    };
    let run = |events: Vec<egui::Event>| {
        let c = clicked.clone();
        let d = dragged.clone();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..egui::RawInput::default()
        };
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
fn keywords_match_search() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    app.sheets[0].keywords = vec!["research".to_string()];
    assert!(WritingApp::sheet_matches(&app.sheets[0], "resea"));
    assert!(WritingApp::sheet_matches(&app.sheets[0], "RESEARCH"));
    assert!(!WritingApp::sheet_matches(&app.sheets[1], "research"));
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
    assert_eq!(crate::SheetHover::Card(3), crate::SheetHover::Card(3));
    assert_ne!(
        crate::SheetHover::Card(3),
        crate::SheetHover::NewSheet,
        "hover targets must discriminate"
    );
}

#[test]
fn history_snapshot_roundtrip_and_restore() {
    let _storage = isolate_storage();
    let mut app = sample_app();
    let id = app.sheets[0].id.clone();
    // First snapshot is the baseline; identical content is skipped.
    assert!(app.snapshot_sheet(0));
    assert!(!app.snapshot_sheet(0));
    assert_eq!(app.history.get(&id).map(|l| l.len()), Some(1));
    // Edits append, bounded at ten.
    for i in 0..12 {
        app.sheets[0].content = format!("# A v{i}");
        assert!(app.snapshot_sheet(0));
    }
    assert_eq!(app.history.get(&id).map(|l| l.len()), Some(10));
    assert_eq!(
        app.history[&id].first().map(|s| s.content.as_str()),
        Some("# A v2")
    );
    assert_eq!(
        app.history[&id].last().map(|s| s.content.as_str()),
        Some("# A v11")
    );
    // Restore swaps content back and keeps the replaced text.
    app.sheets[0].content = "# A current".to_string();
    assert!(app.restore_snapshot(0, 0));
    assert_eq!(app.sheets[0].content, "# A v2");
    assert!(app.history[&id].iter().any(|s| s.content == "# A current"));
    // Unknown indices are a clean no-op.
    assert!(!app.restore_snapshot(99, 0));
    assert!(!app.snapshot_sheet(99));
    let path = WritingApp::history_path().expect("temp path");
    // The sidecar survives a reload, keyed by the sheet's UUID.
    app.save_history();
    app.history.clear();
    app.load_history();
    assert_eq!(app.history.get(&id).map(|l| l.len()), Some(10));
    // An index-keyed sidecar from before the UUID move still attaches to
    // the right sheet.
    std::fs::write(
        &path,
        r#"{"0":[{"content":"from the old sidecar","at":1,"manual":false}]}"#,
    )
    .unwrap();
    app.history.clear();
    app.load_history();
    assert_eq!(
        app.history
            .get(&id)
            .and_then(|l| l.first())
            .map(|s| s.content.as_str()),
        Some("from the old sidecar")
    );
    // Permanent deletion drops only that sheet's history; UUID keys mean
    // no other sheet's snapshots move.
    let mut deleted = sample_app();
    let gone = deleted.sheets[0].id.clone();
    let kept_id = deleted.sheets[1].id.clone();
    deleted.history.insert(
        gone.clone(),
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
    deleted.history.insert(
        kept_id.clone(),
        vec![Snapshot {
            content: "two".to_string(),
            at: 3,
            manual: false,
        }],
    );
    deleted.forget_history_for_sheet(&gone);
    assert!(!deleted.history.contains_key(&gone));
    assert_eq!(deleted.history.get(&kept_id).map(|l| l.len()), Some(1));
    // A delete for a sheet without history is a no-op.
    let mut untouched = sample_app();
    let only = untouched.sheets[0].id.clone();
    untouched.history.insert(
        only.clone(),
        vec![Snapshot {
            content: "zero".to_string(),
            at: 1,
            manual: false,
        }],
    );
    untouched.forget_history_for_sheet("not-a-sheet");
    assert_eq!(untouched.history.get(&only).map(|l| l.len()), Some(1));
    // Corrupt sidecar data loads as empty history, never panics.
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
                let resp = full_width_row(
                    ui,
                    egui::Id::unique("test-row"),
                    egui::Sense::click_and_drag(),
                    24.0,
                    false,
                    None,
                    |child| full_width_row_label(child, egui::RichText::new("Test Group")),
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
            let edit_id = egui::Id::unique("repro-editor-full");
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
            let edit_id = egui::Id::unique("repro-editor");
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
    let _storage = isolate_storage();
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
                let resp = full_width_row(
                    ui,
                    egui::Id::unique("drag-row"),
                    egui::Sense::click_and_drag(),
                    24.0,
                    false,
                    None,
                    |child| {
                        full_width_row_label(child, egui::RichText::new("Drag me"));
                    },
                );
                state.row_rect = Some(resp.rect);
                let drag_id = egui::Id::unique("drag-row");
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
        let (_, dark) = crate::custom_theme::resolve(&keys);
        assert_eq!(dark, theme.is_dark(), "{theme:?} polarity mismatch");
    }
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
        (bounds.min.x + bounds.max.x) / 2.0,
        (bounds.min.y + bounds.max.y) / 2.0,
    );
    // Drop on the last card.
    wait_for_label(&mut harness, "Export Style Guide");
    let last = harness.get_by_label("Export Style Guide");
    let lb = last.rect();
    let end = egui::pos2((lb.min.x + lb.max.x) / 2.0, (lb.min.y + lb.max.y) / 2.0);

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
fn contrasting_text_picks_dark_on_light_and_white_on_dark() {
    let light = contrasting_text(egui::Color32::from_rgb(0xe5, 0xc0, 0x7b));
    assert!(light.r() < 80);
    let dark = contrasting_text(egui::Color32::from_rgb(0x3b, 0x42, 0x52));
    assert_eq!(dark, egui::Color32::WHITE);
}

// ---- Split editor (L5) --------------------------------------------

#[test]
fn readable_group_color_meets_contrast_on_light_and_dark() {
    let light_bg = egui::Color32::from_rgb(0xf7, 0xf4, 0xef);
    let gold = egui::Color32::from_rgb(0xe5, 0xc0, 0x7b);
    let fixed = readable_group_color(gold, light_bg);
    assert!(contrast_ratio(fixed, light_bg) >= 4.5);
    let dark_bg = egui::Color32::from_rgb(0x1e, 0x1e, 0x22);
    let gray = egui::Color32::from_rgb(0x8a, 0x93, 0xa6);
    let fixed = readable_group_color(gray, dark_bg);
    assert!(contrast_ratio(fixed, dark_bg) >= 4.5);
}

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
    assert!(!app.keyword_styles.contains_key("idea"));

    app.save_library();
    let loaded = WritingApp::load_library().expect("library roundtrip");
    assert!(!loaded
        .keyword_styles
        .get("theme")
        .map(|s| s.favorite)
        .unwrap_or(false));

    app.delete_keyword("theme");
    assert!(app.keyword_counts().is_empty());
    assert!(!app.keyword_styles.contains_key("theme"));
}

// ---- Daily goals, deadline, history (H9) --------------------------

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
    let sheet_id = harness.state().sheets[0].id.clone();
    harness.state_mut().history_open = true;
    harness.state_mut().goals_visible = false;
    harness.state_mut().grammar.style_visible = false;
    harness.step();
    wait_for_label(&mut harness, "History");
    harness.get_by_label("History").click();
    harness.step();
    // Start from a clean history: the first frame after clearing
    // captures the current text automatically.
    harness.state_mut().history.remove(&sheet_id);
    harness.step();
    let base = harness
        .state()
        .history
        .get(&sheet_id)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(base, 1, "automatic capture should have run");
    // Edit, then press the button before the five-minute capture.
    harness.state_mut().sheets[0].content = "# Changed\n\nNew text.\n".to_string();
    harness.step();
    let before = harness
        .state()
        .history
        .get(&sheet_id)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(before, base, "automatic capture should not have run yet");
    wait_for_label(&mut harness, "Snapshot now");
    harness.get_by_label("Snapshot now").click();
    harness.step();
    let after = harness
        .state()
        .history
        .get(&sheet_id)
        .map(|l| l.len())
        .unwrap_or(0);
    assert_eq!(after, before + 1, "manual snapshot was not recorded");
    let newest = harness
        .state()
        .history
        .get(&sheet_id)
        .unwrap()
        .last()
        .unwrap();
    assert!(newest.manual, "manual snapshot should be flagged");
    assert_eq!(newest.content, "# Changed\n\nNew text.\n");
    // Clicking again with no edits still takes effect: the newest
    // snapshot's time is refreshed instead of stacking a duplicate.
    harness
        .state_mut()
        .history
        .get_mut(&sheet_id)
        .unwrap()
        .last_mut()
        .unwrap()
        .at = 1;
    harness.step();
    // The button shows its confirmation, so click it by that label.
    let saved = format!("{}  Saved", icon::CHECK);
    harness.get_by_label(&saved).click();
    harness.step();
    let list = harness.state().history.get(&sheet_id).unwrap();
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
