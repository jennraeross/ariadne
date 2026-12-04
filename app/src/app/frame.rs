//! The frame loop: what runs before egui sees input, and the panels, overlays
//! and windows painted each frame.

use crate::icons as icon;
use crate::ui::color::{
    contrasting_text, flatten_over, full_width_row, full_width_row_label, readable_group_color,
};
use crate::{
    group_icon_glyph, ConfirmDelete, DropZone, GroupPayload, GroupSort, PaletteCommand, PaneFocus,
    PresentTab, Section, SheetHover, SidebarSelection, SmartFilter, SystemTime, UpdateStatus,
    WritingApp, GROUP_COLORS, GROUP_ICONS, UNIX_EPOCH,
};
use eframe::egui;
use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

/// Headerbar actions triggered by this frame's global shortcuts.
#[derive(Clone, Copy)]
struct BarKeys {
    search: bool,
    new: bool,
    settings: bool,
    goals: bool,
    export: bool,
    present: bool,
}

impl eframe::App for WritingApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A pending debounce or an earlier failure must not cost the last
        // edits: try once more before the process goes away.
        if self.save_pending || self.save_error.is_some() {
            self.save_library();
        }
        self.flush_window_state();
    }

    /// Scale wheel/trackpad input before egui consumes it. Two reasons:
    /// egui's per-notch distance (40 pt) and notch smoothing (eased over
    /// ~100 ms) are hardcoded, so the Settings slider has to be applied
    /// here; and a discrete wheel notch should land immediately in a text
    /// editor instead of trailing in over several frames. Sub-8 pt point
    /// deltas are exempt from egui's smoothing, so a notch is re-emitted as
    /// a few of those at the scaled total.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let factor = self.scroll_speed;
        let line_speed = ctx.memory(|m| m.options.input_options.line_scroll_speed);
        let mut events = Vec::with_capacity(raw.events.len());
        for event in raw.events.drain(..) {
            match event {
                egui::Event::MouseWheel {
                    unit,
                    mut delta,
                    modifiers,
                    phase,
                    source,
                } => {
                    // Ctrl/Cmd+wheel is egui's zoom gesture, not scrolling:
                    // its speed is unrelated to this setting.
                    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                        events.push(egui::Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                            phase,
                            source,
                        });
                        continue;
                    }
                    if unit == egui::MouseWheelUnit::Line {
                        let total = delta * line_speed * factor;
                        if total == Vec2::ZERO {
                            continue;
                        }
                        // egui treats point deltas shorter than 8 pt as
                        // already-smooth, applying them this frame.
                        let steps = (total.length() / 7.0).ceil().max(1.0) as usize;
                        let step = total / steps as f32;
                        for _ in 0..steps {
                            events.push(egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: step,
                                modifiers,
                                phase,
                                source,
                            });
                        }
                    } else {
                        delta *= factor;
                        events.push(egui::Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                            phase,
                            source,
                        });
                    }
                }
                other => events.push(other),
            }
        }
        raw.events = events;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        #[cfg(feature = "dialogs")]
        self.pump_dialogs();
        if self.screenshot_path.is_some() && std::env::var_os("ARIADNE_SCREENSHOT_IDLE").is_none() {
            ctx.request_repaint();
        }
        // New frame: track presenter shell age and warm system fonts
        // in the background so presenter open never blocks on them.
        // Images decode on a worker thread and pop in after the shell.
        self.image_decodes_this_frame = 0;
        if self.present_window_open {
            self.present_open_ticks = self.present_open_ticks.saturating_add(1);
        }
        self.kick_font_db_load();
        if self.poll_font_db() {
            ctx.request_repaint();
        }
        self.poll_present_images(ctx);
        self.poll_present_export(ctx);
        self.poll_export_job(ctx);
        // Fallback geometry for persistence. Wayland offers no window
        // position, so egui's inner_rect is empty there; the screen rect
        // always reflects the current inner area in points.
        self.last_viewport_size = ctx.viewport_rect().size();
        self.track_window_state(ctx);
        self.handle_screenshot(ctx);
        self.poll_saves(ctx);
        self.handle_dropped_files(ctx);
        self.maybe_background_sync(ctx);
        self.maybe_track_daily_words(ctx);
        self.gdrive_tick(ctx);
        self.update_tick(ctx);
        self.refresh_theme();
        ctx.set_visuals(self.theme.visuals());
        // An opaque base under every panel. Panels paint their own fills, but
        // a region none of them covers (and, on some compositors, the window
        // itself) would otherwise show the desktop between the sheet list and
        // the editor.
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            ctx.viewport_rect(),
            0.0,
            self.theme.bg_app(),
        );
        // Adopt zoom changes made with egui's built-in Ctrl +/- shortcuts so
        // the Settings slider and the persisted value stay in step. Only do
        // this once our own value is settled (`applied == ui_scale`), else a
        // pending application would look like an external change.
        if (self.applied_ui_scale - self.ui_scale).abs() < 0.001 {
            let ctx_zoom = ctx.zoom_factor();
            if (ctx_zoom - self.ui_scale).abs() > 0.001 {
                self.set_ui_scale(ctx_zoom);
            }
        }
        if (self.applied_ui_scale - self.ui_scale).abs() > 0.001 {
            ctx.set_zoom_factor(self.ui_scale);
            self.applied_ui_scale = self.ui_scale;
            ctx.request_repaint();
        }
        self.ensure_editor_font(ctx);

        // Physical keyboard navigation across the three panes (Ulysses
        // style). Runs before panel shortcuts so plain arrows are ours
        // unless a text field owns them.
        self.handle_pane_navigation(ctx);

        // Global headerbar shortcuts. Letter bindings all use Cmd/Ctrl so
        // they never fire while typing plain text; consume_key keeps them
        // from double-triggering through focused widgets. While the
        // in-document find bar is open its own keys (Enter/Esc) own the
        // keyboard, so the panel shortcuts stay out of the way.
        let (
            key_search,
            key_new,
            key_sidebars,
            key_goals,
            key_style,
            key_history,
            key_export,
            key_present,
            key_settings,
            key_typewriter,
            key_focus,
            key_zen,
            key_revision,
        ) = if self.find_open {
            (
                false, false, false, false, false, false, false, false, false, false, false, false,
                false,
            )
        } else {
            (
                ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::P,
                    )
                }),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::G)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Slash)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::E)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)),
                ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::T,
                    )
                }),
                ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::F,
                    )
                }),
                ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::Z,
                    )
                }),
                ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                        egui::Key::R,
                    )
                }),
            )
        };
        let key_split = ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                egui::Key::S,
            )
        });
        if key_split {
            self.toggle_split();
        }
        if key_revision {
            self.set_revision_mode(!self.revision_mode);
        }
        if key_typewriter {
            self.typewriter = !self.typewriter;
            // Recenter immediately when switched on.
            self.typewriter_last = None;
            self.save_library();
        }
        if key_focus {
            self.focus_mode = !self.focus_mode;
            self.save_library();
        }
        if key_zen {
            self.set_zen_mode(!self.zen_mode);
        }
        if self.revision_mode
            && !self.find_open
            && !self.search_open
            && self.group_rename.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.set_revision_mode(false);
        }
        // Esc leaves zen mode, but only when nothing else owns Escape:
        // the find bar, the search popup and inline group rename each
        // close/cancel with it, so they keep it while open. Global egui
        // behaviors (abort drag, drop focus) still run alongside.
        if self.zen_mode
            && !self.find_open
            && !self.search_open
            && self.group_rename.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.set_zen_mode(false);
        }
        let key_find = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        if key_find {
            // Repeat presses refocus the field for a new term.
            self.find_open = true;
        }
        // Ulysses-style view modes: ⌘1 three panes, ⌘2 sheets + editor,
        // ⌘3 editor only. The dashboard is independent and stays put.
        let (view_1, view_2, view_3) = if self.find_open {
            (false, false, false)
        } else {
            (
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num1)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num2)),
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num3)),
            )
        };
        if view_1 {
            self.library_visible = true;
            self.sheets_visible = true;
            self.save_library();
            self.status = "View: library, sheets, editor".to_string();
        }
        if view_2 {
            self.library_visible = false;
            self.sheets_visible = true;
            self.save_library();
            self.status = "View: sheets and editor".to_string();
        }
        if view_3 {
            self.library_visible = false;
            self.sheets_visible = false;
            self.save_library();
            self.status = "View: editor only".to_string();
        }
        // Presentation transport (arrows/pgup/pgdn/Esc) lives outside the
        // find-bar guard: it is itself guarded on popups and text fields.
        self.present_key_transport(ctx);
        // Docs hook: set ARIADNE_SCREENSHOT_PRESENT=1 with --screenshot to
        // open present mode from the first frame for screenshots.
        if self.screenshot_path.is_some()
            && std::env::var("ARIADNE_SCREENSHOT_PRESENT").is_ok()
            && !self.present_window_open
            && self.present_sheet.is_none()
        {
            self.toggle_present();
            if std::env::var("ARIADNE_SCREENSHOT_PRESENT_STYLE").is_err() {
                self.present_tab = PresentTab::Slides;
            }
        }

        self.show_top_panel(
            ui,
            BarKeys {
                search: key_search,
                new: key_new,
                settings: key_settings,
                goals: key_goals,
                export: key_export,
                present: key_present,
            },
        );

        if key_sidebars {
            let show = !(self.library_visible && self.sheets_visible);
            self.library_visible = show;
            self.sheets_visible = show;
            self.save_library();
        }
        let nav_back_key =
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::OpenBracket));
        let nav_forward_key =
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::CloseBracket));
        if nav_back_key {
            self.navigate_back();
        }
        if nav_forward_key {
            self.navigate_forward();
        }
        // Review and History keep keyboard access even though the header
        // now carries a single dashboard button.
        if key_style {
            if self.grammar.style_visible {
                self.close_dashboard();
            } else {
                self.goals_visible = false;
                self.history_open = false;
                self.grammar.style_visible = true;
                self.save_library();
            }
        }
        if key_history {
            if self.history_open {
                self.close_dashboard();
            } else {
                self.goals_visible = false;
                self.grammar.style_visible = false;
                self.history_open = true;
                self.save_library();
            }
        }

        // Keyboard modifiers for shift / cmd+click multi-select in the tree
        // and the sheet list below.
        let mods = ctx.input(|i| i.modifiers);
        if !self.zen_mode {
            self.handle_sidebar_swipe(ctx);
        }
        self.maybe_autosnapshot();
        // Presenting hides both sidebars (session-only: the remembered
        // flags are untouched, so everything reappears on End exactly as
        // it was). This also keeps the narrow/wide flip point predictable:
        // it no longer depends on sidebar widths.
        let chrome_visible = !self.present_window_open;
        // On a tiling-WM tile (~900–1000pt) a third sidebar would squeeze
        // the editor to nothing. When the dashboard is open at that width,
        // give it the library's space; the library returns as soon as the
        // dashboard closes.
        let dashboard_open = self.dashboard_open();
        let screen_width = ctx.viewport_rect().width();
        let narrow_dashboard = dashboard_open && screen_width < 1100.0;
        // Below ~980pt even the sheet list leaves no readable measure next
        // to the dashboard. Treat the dashboard as the sheet-navigation
        // surface for that width; closing it brings the list back.
        let very_narrow_dashboard = dashboard_open && screen_width < 980.0;
        self.show_groups_panel(ui, ctx, chrome_visible, narrow_dashboard);

        self.show_sheets_panel(ui, ctx, chrome_visible, very_narrow_dashboard, mods);

        self.show_dashboard_panel(ui, dashboard_open);

        self.show_status_bar(ui);

        self.show_central_panel(ctx, ui);

        self.show_overlays(ctx, _frame);
    }
}

/// Frame sections, split out of `ui()` so each panel reads on its own.
impl WritingApp {
    /// Tooltip hint: renders as ⌘P on macOS, Ctrl+P elsewhere.
    fn hint(ctx: &egui::Context, label: &str, mods: egui::Modifiers, key: egui::Key) -> String {
        format!("{label} ({})", Self::shortcut_label(ctx, mods, key))
    }

    fn hint_cmd(ctx: &egui::Context, label: &str, key: egui::Key) -> String {
        Self::hint(ctx, label, egui::Modifiers::COMMAND, key)
    }

    fn show_top_panel(&mut self, ui: &mut egui::Ui, keys: BarKeys) {
        // Zen mode hides every chrome panel, leaving only the editor.
        // Popups (search, settings, export) still open via shortcuts.
        egui::Panel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_panel())
                    .inner_margin(egui::Margin {
                        left: 10,
                        right: 10,
                        top: 6,
                        bottom: 6,
                    }),
            )
            .show_collapsible(
                ui,
                &mut (!self.zen_mode && !self.present_window_open),
                |ui| {
                    // One fixed-height band, every item centred in it: a plain
                    // `horizontal` aligns to the top (the right-hand group then
                    // centres in the full height and sits lower), which left the
                    // pane toggle and search a few pixels high.
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let narrow_dashboard =
                                self.dashboard_open() && ui.ctx().viewport_rect().width() < 1100.0;
                            // Panes as one segmented control: each halves a toggle, so
                            // both off is the editor-only view.
                            // Painted at an exact 26 px, the same as the search
                            // field, inside the 28 px band so both centre on the
                            // same line as the right-hand buttons.
                            let seg_w = 2.0 + 3.0 * 46.0 + 2.0;
                            let (seg_rect, _) = ui
                                .allocate_exact_size(egui::vec2(seg_w, 26.0), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(seg_rect, 7.0, self.theme.bg_sheets_header());
                            let pane_mode = if !self.sheets_visible {
                                2u8
                            } else if !self.library_visible {
                                1u8
                            } else {
                                0u8
                            };
                            for (i, (label, mode, tip)) in [
                                ("Lib", 0u8, "Library and sheets"),
                                ("Sheets", 1u8, "Sheets pane only"),
                                ("Editor", 2u8, "Editor only"),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let r = egui::Rect::from_min_size(
                                    seg_rect.min + egui::vec2(2.0 + i as f32 * 46.0, 2.0),
                                    egui::vec2(44.0, 22.0),
                                );
                                let active = pane_mode == mode;
                                if active {
                                    ui.painter().rect_filled(r, 5.0, self.theme.card_hover());
                                }
                                let resp = ui.interact(
                                    r,
                                    ui.scope_id().with(("pane-mode", mode)),
                                    egui::Sense::click(),
                                );
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(10.5),
                                    if active {
                                        self.theme.text_bright()
                                    } else {
                                        self.theme.text_dim()
                                    },
                                );
                                if resp.on_hover_text(tip).clicked() {
                                    if narrow_dashboard {
                                        self.close_dashboard();
                                    }
                                    match mode {
                                        0 => {
                                            self.library_visible = true;
                                            self.sheets_visible = true;
                                        }
                                        1 => {
                                            self.library_visible = false;
                                            self.sheets_visible = true;
                                        }
                                        _ => {
                                            self.library_visible = false;
                                            self.sheets_visible = false;
                                        }
                                    }
                                    self.save_library();
                                }
                            }
                            // One search: the command palette behind a field-shaped
                            // button, so it reads as search without being a second
                            // focus trap.
                            let search_w = (ui.available_width() * 0.36).clamp(180.0, 340.0);
                            let (search_rect, search_resp) = ui.allocate_exact_size(
                                egui::vec2(search_w, 26.0),
                                egui::Sense::click(),
                            );
                            let search_lit = search_resp.hovered();
                            ui.painter().rect_filled(
                                search_rect,
                                6.0,
                                self.theme.bg_sheets_header(),
                            );
                            ui.painter().text(
                                egui::pos2(search_rect.left() + 9.0, search_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("{}  Search", icon::MAGNIFYING_GLASS),
                                FontId::proportional(11.0),
                                if search_lit {
                                    self.theme.text_bright()
                                } else {
                                    self.theme.text_faint()
                                },
                            );
                            ui.painter().text(
                                egui::pos2(search_rect.right() - 8.0, search_rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                Self::shortcut_label(
                                    ui.ctx(),
                                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                                    egui::Key::P,
                                ),
                                FontId::proportional(9.5),
                                self.theme.text_faint(),
                            );
                            if search_resp.clicked() || keys.search {
                                self.search_open = true;
                                self.search_focus = true;
                            }
                            if keys.new {
                                self.create_sheet();
                            }
                            if keys.settings {
                                self.settings_open = !self.settings_open;
                            }
                            if keys.goals {
                                if self.goals_visible {
                                    self.close_dashboard();
                                } else {
                                    self.open_dashboard_overview();
                                }
                            }
                            if keys.export {
                                self.show_export_popover = !self.show_export_popover;
                            }
                            if keys.present {
                                self.toggle_present();
                            }
                            // Named actions on the right; everything occasional folds
                            // into one menu.
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let gear = Self::header_button(
                                        ui,
                                        RichText::new(icon::GEAR).size(16.0),
                                    )
                                    .on_hover_text(
                                        Self::hint_cmd(ui.ctx(), "Settings", egui::Key::Comma),
                                    );
                                    if matches!(
                                        self.update_state.status,
                                        UpdateStatus::Available { .. }
                                    ) {
                                        ui.painter().circle_filled(
                                            gear.rect.right_top() + egui::vec2(-1.0, 1.0),
                                            4.0,
                                            Color32::from_rgb(220, 60, 60),
                                        );
                                    }
                                    if gear.clicked() {
                                        self.settings_open = !self.settings_open;
                                    }
                                    ui.menu_button(
                                        RichText::new(icon::DOTS_THREE).size(16.0),
                                        |ui| {
                                            if ui.button("New sheet").clicked() {
                                                self.create_sheet();
                                                ui.close();
                                            }
                                            if ui.button("Split editor").clicked() {
                                                self.toggle_split();
                                                ui.close();
                                            }
                                            let can_back = !self.nav_back.is_empty();
                                            if ui
                                                .add_enabled(can_back, egui::Button::new("Back"))
                                                .clicked()
                                            {
                                                self.navigate_back();
                                                ui.close();
                                            }
                                            let can_forward = !self.nav_forward.is_empty();
                                            if ui
                                                .add_enabled(
                                                    can_forward,
                                                    egui::Button::new("Forward"),
                                                )
                                                .clicked()
                                            {
                                                self.navigate_forward();
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("Sheet details").clicked() {
                                                if self.goals_visible {
                                                    self.close_dashboard();
                                                } else {
                                                    self.open_dashboard_overview();
                                                }
                                                ui.close();
                                            }
                                            let conflicts = self.conflict_pairs().len();
                                            if conflicts > 0
                                                && ui
                                                    .button(if conflicts == 1 {
                                                        "1 sync conflict…".to_string()
                                                    } else {
                                                        format!("{conflicts} sync conflicts…")
                                                    })
                                                    .clicked()
                                            {
                                                self.show_conflicts = true;
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("Check for updates").clicked() {
                                                self.run_palette_command(
                                                    ui.ctx(),
                                                    PaletteCommand::CheckUpdates,
                                                );
                                                ui.close();
                                            }
                                        },
                                    );
                                    let present = ui
                                        .add(egui::Button::new(RichText::new("Present").size(10.5)))
                                        .on_hover_text(if self.present_window_open {
                                            "End presentation".to_string()
                                        } else {
                                            Self::hint_cmd(ui.ctx(), "Present", egui::Key::P)
                                        });
                                    if present.clicked() {
                                        self.toggle_present();
                                    }
                                    let export = ui
                                        .add(egui::Button::new(
                                            RichText::new(format!("Export  {}", icon::CARET_DOWN))
                                                .size(10.5),
                                        ))
                                        .on_hover_text(Self::hint_cmd(
                                            ui.ctx(),
                                            "Share / export",
                                            egui::Key::E,
                                        ));
                                    if export.clicked() {
                                        self.show_export_popover = !self.show_export_popover;
                                    }
                                },
                            );
                        },
                    );
                },
            );
    }

    fn show_groups_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        chrome_visible: bool,
        narrow_dashboard: bool,
    ) {
        let _ = egui::Panel::left("groups")
            .resizable(true)
            .default_size(200.0)
            .max_size(240.0)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_sidebar())
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show_collapsible(
                ui,
                &mut (self.library_visible
                    && chrome_visible
                    && !self.zen_mode
                    && !narrow_dashboard),
                |ui| {
                    #[derive(Clone)]
                    enum TreeAction {
                        Select(SidebarSelection),
                        Toggle(usize),
                        DeleteGroup(usize),
                        NewGroup(Section),
                        NewSubgroup(usize),
                        RenameGroup(usize),
                        SetGroupIcon(usize, Option<String>),
                        SetGroupColor(usize, Option<String>),
                        SetGroupSort(usize, GroupSort),
                    }
                    let mut action: Option<TreeAction> = None;
                    // Group drag-and-drop: each row is a drop target. The top
                    // and bottom thirds insert before/after the row, the middle
                    // third nests into it; dropping onto a section header moves
                    // to that section's top level. The highlight always marks
                    // exactly where the drop lands.
                    let mut drop_request: Option<(usize, Option<usize>, usize)> = None;
                    // Insertion mark: row rect plus which edge (or onto).
                    let mut mark: Option<(egui::Rect, DropZone)> = None;
                    let dim = self.theme.text_dim();
                    let row_text = self.theme.text_main();
                    let mut group_area = ScrollArea::vertical().auto_shrink([false, false]);
                    if let Some(y) = self.group_scroll_next.take() {
                        group_area = group_area.vertical_scroll_offset(y);
                    }
                    let scroll = group_area.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        // Section: smart filters.
                        ui.label(RichText::new("LIBRARY").size(9.5).strong().color(dim));
                        for (fi, f) in [
                            SmartFilter::All,
                            SmartFilter::Last7Days,
                            SmartFilter::Favorites,
                            SmartFilter::OpenFiles,
                            SmartFilter::Trash,
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let selected = self.selection == SidebarSelection::Filter(f);
                            let label = RichText::new(format!("{}  {}", f.icon(), f.title()))
                                .size(15.0)
                                .color(if selected {
                                    self.theme.text_bright()
                                } else {
                                    row_text
                                });
                            let resp = full_width_row(
                                ui,
                                egui::Id::unique(("filter-row", fi)),
                                egui::Sense::click(),
                                24.0,
                                selected,
                                None,
                                |child| full_width_row_label(child, label),
                            );
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                action = Some(TreeAction::Select(SidebarSelection::Filter(f)));
                            }
                        }
                        ui.add_space(8.0);
                        for section in Self::visible_sections() {
                            // Section header doubles as the drop target for
                            // the section top level (un-nest to the end).
                            let header_resp = ui
                                .horizontal(|ui| {
                                    ui.label(
                                        RichText::new(section.sidebar_title().to_uppercase())
                                            .size(9.5)
                                            .strong()
                                            .color(dim),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(icon::PLUS)
                                                            .size(14.0)
                                                            .color(dim),
                                                    )
                                                    .frame(false),
                                                )
                                                .on_hover_text(format!(
                                                    "New group in {}",
                                                    section.title()
                                                ))
                                                .clicked()
                                            {
                                                action = Some(TreeAction::NewGroup(section));
                                            }
                                        },
                                    );
                                })
                                .response;
                            {
                                // Onto-header = move to top level, end.
                                let header_target = |d: usize| -> Option<usize> {
                                    let g = self.groups.get(d)?;
                                    if g.section != section {
                                        return None;
                                    }
                                    let cur = self.group_children(section, None);
                                    let noop = g.parent.is_none() && cur.last() == Some(&d);
                                    if noop {
                                        return None;
                                    }
                                    Some(cur.iter().filter(|c| **c != d).count())
                                };
                                // Geometry-gated like the rows below: the
                                // tooltip ghost occludes the header for
                                // hit-testing mid-drag.
                                if let Some(p) = ui.ctx().pointer_interact_pos() {
                                    if header_resp.rect.contains(p) {
                                        if let Some(dragged) =
                                            egui::DragAndDrop::payload::<GroupPayload>(ui.ctx())
                                        {
                                            if header_target(dragged.0).is_some() {
                                                ui.painter().rect_stroke(
                                                    header_resp.rect.expand(2.0),
                                                    4.0,
                                                    egui::Stroke::new(1.5_f32, self.theme.accent()),
                                                    egui::StrokeKind::Outside,
                                                );
                                            }
                                        }
                                        if ui.ctx().input(|i| i.pointer.any_released()) {
                                            if let Some(dragged) =
                                                egui::DragAndDrop::take_payload::<GroupPayload>(
                                                    ui.ctx(),
                                                )
                                            {
                                                if let Some(k) = header_target(dragged.0) {
                                                    drop_request = Some((dragged.0, None, k));
                                                }
                                            }
                                        }
                                    }
                                } else if let Some(dragged) =
                                    header_resp.dnd_release_payload::<GroupPayload>()
                                {
                                    if let Some(k) = header_target(dragged.0) {
                                        drop_request = Some((dragged.0, None, k));
                                    }
                                }
                            }
                            let flat = self.flatten_section_groups(section);
                            for (gi, depth) in flat.iter().copied() {
                                let (name, expanded, has_children) = self
                                    .groups
                                    .get(gi)
                                    .map(|g| {
                                        (
                                            g.name.clone(),
                                            g.expanded,
                                            !self.group_children(g.section, Some(gi)).is_empty(),
                                        )
                                    })
                                    .unwrap_or_else(|| ("?".to_string(), false, false));
                                let selected = self.selection == SidebarSelection::Group(gi)
                                    || self.group_has_selection(gi);
                                let group_sheet_count = self
                                    .sheets
                                    .iter()
                                    .filter(|s| !s.trashed && s.group == Some(gi))
                                    .count();
                                // A single click-and-drag interaction covers the
                                // row, so egui applies its press-then-decide
                                // grace: plain clicks select, real drags move.
                                let drag_id = egui::Id::unique(("group-drag", gi));
                                // Inline rename: the row being renamed shows
                                // a text field instead of its label.
                                let renaming = self.group_rename.as_deref()
                                    == self.groups.get(gi).map(|g| g.id.as_str());
                                let rename_id = egui::Id::unique("group_rename_field");
                                let bright = self.theme.text_bright();
                                let style = self.group_style(gi);
                                let glyph = group_icon_glyph(style.icon.as_deref());
                                let style_color = style
                                    .color
                                    .as_deref()
                                    .and_then(Self::present_color_from_hex);
                                let selected_fill = if selected { style_color } else { None };
                                let row_fg = if selected {
                                    style_color.map(contrasting_text).unwrap_or(bright)
                                } else {
                                    style_color
                                        .map(|c| readable_group_color(c, self.theme.bg_sidebar()))
                                        .unwrap_or(row_text)
                                };
                                // Caret clicks toggle; everything else selects.
                                // (Caret edge derived from the row geometry;
                                // kept in sync with the 24px row height and
                                // indent below.)
                                let caret_left = ui.available_rect_before_wrap().min.x;
                                let caret_right = caret_left + depth as f32 * 14.0 + 14.0;
                                // Whether the group name is clipped with an
                                // ellipsis (set inside the row closure).
                                let mut name_clipped = false;
                                let mut resp = full_width_row(
                                    ui,
                                    drag_id,
                                    egui::Sense::click_and_drag(),
                                    24.0,
                                    selected,
                                    selected_fill,
                                    |child| {
                                        if renaming {
                                            child.spacing_mut().item_spacing.x = 2.0;
                                            child.add_space(depth as f32 * 14.0);
                                            child.add_space(14.0);
                                            child.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.group_rename_draft,
                                                )
                                                .id(rename_id)
                                                .frame(egui::Frame::NONE)
                                                .text_color(row_fg)
                                                .hint_text("Group name")
                                                .desired_width(f32::INFINITY),
                                            );
                                            // Focus now that the widget
                                            // exists, then select-all so
                                            // typing replaces the default.
                                            if self.group_rename_focus {
                                                self.group_rename_focus = false;
                                                child.memory_mut(|m| m.request_focus(rename_id));
                                                let len = self.group_rename_draft.chars().count();
                                                if let Some(mut state) = egui::TextEdit::load_state(
                                                    child.ctx(),
                                                    rename_id,
                                                ) {
                                                    state.cursor.set_char_range(Some(
                                                        egui::text::CCursorRange::two(
                                                            egui::text::CCursor::new(0),
                                                            egui::text::CCursor::new(len),
                                                        ),
                                                    ));
                                                    egui::TextEdit::store_state(
                                                        child.ctx(),
                                                        rename_id,
                                                        state,
                                                    );
                                                }
                                            }
                                            return;
                                        }
                                        child.spacing_mut().item_spacing.x = 2.0;
                                        child.add_space(depth as f32 * 14.0);
                                        if has_children {
                                            let caret = if expanded {
                                                icon::CARET_DOWN
                                            } else {
                                                icon::CARET_RIGHT
                                            };
                                            full_width_row_label(
                                                child,
                                                RichText::new(caret).size(14.0).color(row_fg),
                                            );
                                        } else {
                                            child.add_space(14.0);
                                        }
                                        // Long names truncate with an ellipsis
                                        // instead of spilling past the row
                                        // highlight; the full name shows on
                                        // hover (tooltips wait ~0.5s).
                                        let full_label = format!("{}  {}", glyph, name);
                                        let label_color = row_fg;
                                        let room = child.available_width() - 4.0;
                                        let full_width = child.fonts_mut(|f| {
                                            f.layout(
                                                full_label.clone(),
                                                egui::FontId::proportional(15.0),
                                                label_color,
                                                f32::INFINITY,
                                            )
                                            .rect
                                            .width()
                                        });
                                        name_clipped = full_width > room;
                                        let mut group_label = egui::Label::new(
                                            RichText::new(full_label).size(15.0).color(label_color),
                                        )
                                        .selectable(false)
                                        .sense(egui::Sense::hover());
                                        if name_clipped {
                                            group_label = group_label.truncate();
                                        }
                                        child.add(group_label);
                                        child.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(group_sheet_count.to_string())
                                                        .size(9.5)
                                                        .color(if selected { row_fg } else { dim }),
                                                );
                                            },
                                        );
                                    },
                                );
                                let in_caret = has_children
                                    && ui.ctx().pointer_interact_pos().is_some_and(|p| {
                                        resp.rect.contains(p) && p.x < caret_right
                                    });
                                if in_caret {
                                    resp = resp.on_hover_text(if expanded {
                                        "Collapse group"
                                    } else {
                                        "Expand group"
                                    });
                                } else if name_clipped {
                                    resp = resp.on_hover_text(name.clone());
                                }
                                if resp.clicked() {
                                    action = Some(if in_caret {
                                        TreeAction::Toggle(gi)
                                    } else {
                                        TreeAction::Select(SidebarSelection::Group(gi))
                                    });
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("Rename group").clicked() {
                                        action = Some(TreeAction::RenameGroup(gi));
                                        ui.close();
                                    }
                                    if ui.button("New subgroup here").clicked() {
                                        action = Some(TreeAction::NewSubgroup(gi));
                                        ui.close();
                                    }
                                    let style = self.group_style(gi);
                                    ui.menu_button("Icon", |ui| {
                                        if ui
                                            .button(format!("{}  Default folder", icon::FOLDER))
                                            .clicked()
                                        {
                                            action = Some(TreeAction::SetGroupIcon(gi, None));
                                            ui.close();
                                        }
                                        for (key, glyph, label) in GROUP_ICONS {
                                            let current = style.icon.as_deref() == Some(key);
                                            if ui
                                                .button(format!(
                                                    "{glyph}  {label}{}",
                                                    if current {
                                                        format!("  {}", icon::CHECK)
                                                    } else {
                                                        String::new()
                                                    }
                                                ))
                                                .clicked()
                                            {
                                                action = Some(TreeAction::SetGroupIcon(
                                                    gi,
                                                    Some(key.to_string()),
                                                ));
                                                ui.close();
                                            }
                                        }
                                    });
                                    ui.menu_button("Color", |ui| {
                                        if ui.button("No color").clicked() {
                                            action = Some(TreeAction::SetGroupColor(gi, None));
                                            ui.close();
                                        }
                                        for (hex, label) in GROUP_COLORS {
                                            let c = Self::present_color_from_hex(hex)
                                                .unwrap_or(Color32::GRAY);
                                            let current = style.color.as_deref() == Some(hex);
                                            if ui
                                                .button(
                                                    RichText::new(format!(
                                                        "{}  {label}{}",
                                                        icon::CIRCLE,
                                                        if current {
                                                            format!("  {}", icon::CHECK)
                                                        } else {
                                                            String::new()
                                                        }
                                                    ))
                                                    .color(readable_group_color(
                                                        c,
                                                        self.theme.bg_panel(),
                                                    )),
                                                )
                                                .clicked()
                                            {
                                                action = Some(TreeAction::SetGroupColor(
                                                    gi,
                                                    Some(hex.to_string()),
                                                ));
                                                ui.close();
                                            }
                                        }
                                    });
                                    ui.menu_button("Sort sheets", |ui| {
                                        for sort in [
                                            GroupSort::Manual,
                                            GroupSort::Title,
                                            GroupSort::Modified,
                                            GroupSort::Created,
                                        ] {
                                            let current = style.sort == sort;
                                            if ui
                                                .button(format!(
                                                    "{}{}",
                                                    sort.title(),
                                                    if current {
                                                        format!("  {}", icon::CHECK)
                                                    } else {
                                                        String::new()
                                                    }
                                                ))
                                                .clicked()
                                            {
                                                action = Some(TreeAction::SetGroupSort(gi, sort));
                                                ui.close();
                                            }
                                        }
                                    });
                                    ui.separator();
                                    if ui.button("Delete group").clicked() {
                                        action = Some(TreeAction::DeleteGroup(gi));
                                        ui.close();
                                    }
                                });
                                if resp.hovered() {
                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                // Inline rename keys: Enter commits (blank
                                // reverts), Esc cancels, clicking away
                                // abandons. The field surrenders focus on
                                // commit/cancel so no dangling focus id
                                // outlives the editor.
                                if renaming {
                                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                    if esc {
                                        self.group_rename = None;
                                        ui.memory_mut(|m| m.surrender_focus(rename_id));
                                    } else if enter {
                                        let draft = std::mem::take(&mut self.group_rename_draft);
                                        self.group_rename = None;
                                        ui.memory_mut(|m| m.surrender_focus(rename_id));
                                        self.commit_group_rename(gi, &draft);
                                    } else if resp.lost_focus() {
                                        self.group_rename = None;
                                    }
                                }
                                // Drags engage with egui's grace (only after
                                // real movement), so clicks stay clicks.
                                if ui.ctx().is_being_dragged(drag_id) {
                                    egui::DragAndDrop::set_payload(ui.ctx(), GroupPayload(gi));
                                    Self::drag_ghost(ui, drag_id, |ui| {
                                        let style = self.group_style(gi);
                                        ui.label(
                                            RichText::new(format!(
                                                "{}  {}",
                                                group_icon_glyph(style.icon.as_deref()),
                                                name
                                            ))
                                            .size(15.0)
                                            .color(self.theme.text_bright()),
                                        );
                                    });
                                }
                                // Row zones: top third inserts before the row,
                                // middle third nests into it, bottom third
                                // inserts after it. The highlight always
                                // marks exactly where the drop lands.
                                let zone_at = |p: egui::Pos2| {
                                    Self::drop_zone(resp.rect.top(), resp.rect.height(), p.y, true)
                                };
                                let zone_target =
                                    |d: usize, zone: DropZone| -> Option<(Option<usize>, usize)> {
                                        match zone {
                                            DropZone::Before => {
                                                self.group_sibling_target(section, gi, d, false)
                                            }
                                            DropZone::After => {
                                                self.group_sibling_target(section, gi, d, true)
                                            }
                                            DropZone::Onto => {
                                                self.group_nest_target(section, gi, d)
                                            }
                                        }
                                    };
                                // Geometry-gated like the sheet cards above:
                                // the tooltip ghost occludes the rows for
                                // hit-testing, so `dnd_*_payload` never
                                // fires mid-drag. Test the pointer against
                                // this row's own rect instead.
                                if let Some(p) = ui.ctx().pointer_interact_pos() {
                                    if resp.rect.contains(p) {
                                        if let Some(dragged) =
                                            egui::DragAndDrop::payload::<GroupPayload>(ui.ctx())
                                        {
                                            let zone = zone_at(p);
                                            if zone_target(dragged.0, zone).is_some() {
                                                mark = Some((resp.rect, zone));
                                            }
                                        }
                                        if ui.ctx().input(|i| i.pointer.any_released()) {
                                            if let Some(dragged) =
                                                egui::DragAndDrop::take_payload::<GroupPayload>(
                                                    ui.ctx(),
                                                )
                                            {
                                                let zone = zone_at(p);
                                                if let Some((np, k)) = zone_target(dragged.0, zone)
                                                {
                                                    drop_request = Some((dragged.0, np, k));
                                                }
                                            }
                                        }
                                    }
                                } else if let Some(dragged) =
                                    resp.dnd_release_payload::<GroupPayload>()
                                {
                                    // No pointer position (touch release):
                                    // fall back to nesting.
                                    if let Some((np, k)) =
                                        self.group_nest_target(section, gi, dragged.0)
                                    {
                                        drop_request = Some((dragged.0, np, k));
                                    }
                                }
                                if resp.hovered() {
                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                            }
                            ui.add_space(8.0);
                        }
                        if let Some((rect, zone)) = mark {
                            let stroke = egui::Stroke::new(2.0_f32, self.theme.accent());
                            match zone {
                                DropZone::Before => {
                                    ui.painter().line_segment(
                                        [
                                            egui::Pos2::new(rect.left() + 6.0, rect.top()),
                                            egui::Pos2::new(rect.right() - 6.0, rect.top()),
                                        ],
                                        stroke,
                                    );
                                }
                                DropZone::After => {
                                    ui.painter().line_segment(
                                        [
                                            egui::Pos2::new(rect.left() + 6.0, rect.bottom()),
                                            egui::Pos2::new(rect.right() - 6.0, rect.bottom()),
                                        ],
                                        stroke,
                                    );
                                }
                                DropZone::Onto => {
                                    ui.painter().rect_stroke(
                                        rect.expand(1.0),
                                        4.0,
                                        stroke,
                                        egui::StrokeKind::Outside,
                                    );
                                }
                            }
                        }
                        ui.separator();
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{}  New from template…", icon::SPARKLE))
                                        .small()
                                        .color(self.theme.text_dim()),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            self.templates_open = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!(
                                        "{}  Import manuscript…",
                                        icon::FILE_DOC
                                    ))
                                    .small()
                                    .color(self.theme.text_dim()),
                                )
                                .frame(false),
                            )
                            .on_hover_text(
                                "Open a Word, OpenDocument, RTF, HTML or EPUB file as a sheet",
                            )
                            .clicked()
                        {
                            self.import_manuscript_dialog();
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(icon::CIRCLE)
                                    .size(9.0)
                                    .color(Color32::from_rgb(0x4f, 0xa8, 0x64)),
                            );
                            ui.label(
                                RichText::new("Changes saved")
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                        });
                    });
                    Self::autoscroll_while_dragging(
                        ctx,
                        &scroll,
                        egui::DragAndDrop::has_payload_of_type::<GroupPayload>(ctx),
                        &mut self.group_scroll_next,
                    );
                    if let Some((dragged, np, k)) = drop_request {
                        self.move_group(dragged, np, k);
                    }
                    match action {
                        Some(TreeAction::Select(sel)) => {
                            // Switching context abandons an in-progress rename.
                            self.group_rename = None;
                            self.pane_focus = PaneFocus::Library;
                            self.selection = sel;
                            match sel {
                                SidebarSelection::Filter(SmartFilter::Trash) => {
                                    self.status = "Trash is empty".to_string();
                                }
                                SidebarSelection::Filter(SmartFilter::Last7Days) => {
                                    self.status =
                                        "Sample sheets have no dates yet — showing everything"
                                            .to_string();
                                }
                                SidebarSelection::Filter(SmartFilter::Favorites) => {
                                    self.status = "Showing favorites".to_string();
                                }
                                SidebarSelection::Filter(SmartFilter::OpenFiles) => {
                                    self.status = "Showing the open sheet".to_string();
                                }
                                SidebarSelection::Filter(SmartFilter::All) => {
                                    self.status = "Showing the whole library".to_string();
                                }
                                SidebarSelection::Group(g) => {
                                    if let Some(gr) = self.groups.get_mut(g) {
                                        gr.expanded = true;
                                        self.status = format!("Opened {}", gr.name.clone());
                                    }
                                    let first = self
                                        .sheets
                                        .iter()
                                        .position(|s| !s.trashed && s.group == Some(g));
                                    if let Some(idx) = first {
                                        self.selected_sheet = idx;
                                    }
                                }
                                SidebarSelection::Sheet(s) => {
                                    self.select_single_sheet(s);
                                }
                            }
                            let visible = self.visible_sheets();
                            if !visible.contains(&self.selected_sheet) {
                                if let Some(first) = visible.first() {
                                    self.selected_sheet = *first;
                                }
                            }
                            self.selected_sheets.retain(|i| visible.contains(i));
                            if self.selected_sheets.is_empty()
                                && visible.contains(&self.selected_sheet)
                            {
                                self.selected_sheets = vec![self.selected_sheet];
                            }
                        }
                        Some(TreeAction::NewGroup(section)) => {
                            let idx = self.add_group(section);
                            if let Some(g) = self.groups.get(idx) {
                                let (id, name) = (g.id.clone(), g.name.clone());
                                self.start_group_rename(id, name);
                            }
                        }
                        Some(TreeAction::NewSubgroup(g)) => {
                            if let Some(idx) = self.add_subgroup(g) {
                                if let Some(gr) = self.groups.get(idx) {
                                    let (id, name) = (gr.id.clone(), gr.name.clone());
                                    self.start_group_rename(id, name);
                                }
                            }
                        }
                        Some(TreeAction::Toggle(g)) => {
                            if let Some(gr) = self.groups.get_mut(g) {
                                gr.expanded = !gr.expanded;
                            }
                        }
                        Some(TreeAction::DeleteGroup(g)) => {
                            self.delete_group(g);
                        }
                        Some(TreeAction::RenameGroup(g)) => {
                            self.begin_group_rename(g);
                        }
                        Some(TreeAction::SetGroupIcon(g, icon)) => {
                            self.set_group_icon(g, icon);
                        }
                        Some(TreeAction::SetGroupColor(g, color)) => {
                            self.set_group_color(g, color);
                        }
                        Some(TreeAction::SetGroupSort(g, sort)) => {
                            self.set_group_sort(g, sort);
                        }
                        None => {}
                    }
                },
            );
    }

    fn show_sheets_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        chrome_visible: bool,
        very_narrow_dashboard: bool,
        mods: egui::Modifiers,
    ) {
        let _ = egui::Panel::left("sheets")
            .resizable(true)
            .default_size(290.0)
            .min_size(230.0)
            .max_size(320.0)
            .frame(egui::Frame::new().fill(self.theme.bg_sheets()))
            .show_collapsible(
                ui,
                &mut (self.sheets_visible
                    && chrome_visible
                    && !self.zen_mode
                    && !very_narrow_dashboard),
                |ui| {
                    // Reserve the scrollbar lane inside the panel; otherwise
                    // the scroll area can expand the panel response by 8px
                    // and leave a dark gap before the editor.
                    // Hover paints one frame behind: read last frame's target
                    // while rendering, collect this frame's, commit at the end.
                    let mut hovered_now: Option<SheetHover> = None;
                    let context_name = self.context_name();
                    let in_trash =
                        matches!(self.selection, SidebarSelection::Filter(SmartFilter::Trash));
                    let show_new = !matches!(
                        self.selection,
                        SidebarSelection::Filter(SmartFilter::Trash)
                            | SidebarSelection::Filter(SmartFilter::OpenFiles)
                            | SidebarSelection::Filter(SmartFilter::Favorites)
                            | SidebarSelection::Filter(SmartFilter::Last7Days)
                    );
                    // Build the visible list once per frame. The header
                    // search field may change the query, so remember the
                    // value and refresh only when it did.
                    let search_epoch = self.search_query.clone();
                    let mut visible = self.current_visible_list();
                    let sheet_count = visible.len();
                    egui::Frame::new()
                        .fill(self.theme.bg_sheets_header())
                        .inner_margin(egui::Margin {
                            left: 14,
                            right: 12,
                            top: 12,
                            bottom: 10,
                        })
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new(&context_name)
                                            .strong()
                                            .size(20.0)
                                            .color(self.theme.text_bright()),
                                    );
                                    ui.label(
                                        RichText::new(if sheet_count == 1 {
                                            "1 sheet".to_string()
                                        } else {
                                            format!("{sheet_count} sheets")
                                        })
                                        .size(10.5)
                                        .color(self.theme.text_faint()),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if in_trash {
                                            let empty_hover =
                                                self.sheets_hover == Some(SheetHover::EmptyTrash);
                                            let empty_resp = ui.add(
                                                egui::Button::new(
                                                    RichText::new("Empty Trash").small().color(
                                                        if empty_hover {
                                                            self.theme.text_bright()
                                                        } else {
                                                            self.theme.text_faint()
                                                        },
                                                    ),
                                                )
                                                .frame(false),
                                            );
                                            if empty_resp.hovered() {
                                                hovered_now = Some(SheetHover::EmptyTrash);
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if empty_resp
                                                .on_hover_text(
                                                    "Delete everything in the trash forever",
                                                )
                                                .clicked()
                                            {
                                                self.confirm_delete =
                                                    Some(ConfirmDelete::EmptyTrash);
                                            }
                                        } else if show_new {
                                            let new_hover =
                                                self.sheets_hover == Some(SheetHover::NewSheet);
                                            let new_resp = ui.add(
                                                egui::Button::new(
                                                    RichText::new(icon::PLUS).size(14.0).color(
                                                        if new_hover {
                                                            self.theme.text_bright()
                                                        } else {
                                                            self.theme.text_faint()
                                                        },
                                                    ),
                                                )
                                                .frame(false),
                                            );
                                            if new_resp.hovered() {
                                                hovered_now = Some(SheetHover::NewSheet);
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if new_resp.on_hover_text("New sheet here").clicked() {
                                                self.create_sheet();
                                            }
                                        }
                                        // Sort and grouping, named where they apply.
                                        let sort_group = match self.selection {
                                            SidebarSelection::Group(g) => Some(g),
                                            SidebarSelection::Sheet(s) => {
                                                self.sheets.get(s).and_then(|sh| sh.group)
                                            }
                                            _ => None,
                                        };
                                        if let Some(g) = sort_group {
                                            let sort = self.group_style(g).sort;
                                            let label = match sort {
                                                GroupSort::Manual => "Manual",
                                                GroupSort::Title => "Title",
                                                GroupSort::Modified => "Edited",
                                                GroupSort::Created => "Created",
                                            };
                                            let grouped = self.group_material;
                                            ui.menu_button(
                                                RichText::new(format!(
                                                    "Group  {}",
                                                    icon::CARET_DOWN
                                                ))
                                                .size(9.5)
                                                .color(self.theme.text_faint()),
                                                |ui| {
                                                    if ui
                                                        .selectable_label(!grouped, "No grouping")
                                                        .clicked()
                                                    {
                                                        self.group_material = false;
                                                        self.save_library();
                                                        ui.close();
                                                    }
                                                    if ui
                                                        .selectable_label(grouped, "Material")
                                                        .clicked()
                                                    {
                                                        self.group_material = true;
                                                        self.save_library();
                                                        ui.close();
                                                    }
                                                },
                                            );
                                            ui.menu_button(
                                                RichText::new(format!(
                                                    "{label}  {}",
                                                    icon::CARET_DOWN
                                                ))
                                                .size(9.5)
                                                .color(self.theme.text_faint()),
                                                |ui| {
                                                    for option in [
                                                        GroupSort::Manual,
                                                        GroupSort::Title,
                                                        GroupSort::Modified,
                                                        GroupSort::Created,
                                                    ] {
                                                        if ui
                                                            .selectable_label(
                                                                sort == option,
                                                                option.title(),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.set_group_sort(g, option);
                                                            ui.close();
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                    },
                                );
                            });
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                let search_width = (ui.available_width() - 28.0).max(80.0);
                                let search = ui.add(
                                    egui::TextEdit::singleline(&mut self.search_query)
                                        .hint_text(format!("Search {context_name}"))
                                        .desired_width(search_width)
                                        .margin(Vec2::new(7.0, 4.0)),
                                );
                                if !self.search_query.is_empty()
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(icon::X)
                                                    .size(11.0)
                                                    .color(self.theme.text_faint()),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                {
                                    self.search_query.clear();
                                    self.search_open = false;
                                }
                                if search.changed() {
                                    self.search_cursor = 0;
                                }
                            });
                        });
                    ui.separator();
                    // Text search overrides the smart filter: matches come from
                    // the whole library (never trashed ones).
                    let searching = !self.search_query.trim().is_empty();
                    if searching {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Search results")
                                    .small()
                                    .color(self.theme.text_faint()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Clear").clicked() {
                                        self.search_query.clear();
                                        self.search_open = false;
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                    if self.search_query != search_epoch {
                        visible = self.current_visible_list();
                    }
                    if visible.is_empty() {
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(if in_trash {
                                    "Trash is empty"
                                } else if searching {
                                    "No sheets match"
                                } else {
                                    "No sheets here yet"
                                })
                                .small()
                                .color(self.theme.text_dim()),
                            );
                        });
                        return;
                    }
                    let mut pick: Option<usize> = None;
                    let mut pick_extend = false;
                    let mut pick_toggle = false;
                    // Material sheets sit in their own section at the end of
                    // the list. Search and Trash keep the plain result order.
                    let grouped_material = self.group_material && !searching && !in_trash;
                    let display_visible: Vec<usize> = if grouped_material {
                        visible
                            .iter()
                            .copied()
                            .filter(|i| self.sheets.get(*i).map(|s| !s.material).unwrap_or(true))
                            .chain(visible.iter().copied().filter(|i| {
                                self.sheets.get(*i).map(|s| s.material).unwrap_or(false)
                            }))
                            .collect()
                    } else {
                        visible.clone()
                    };
                    enum CardAction {
                        Delete(usize),
                        Restore(usize),
                        DeleteForever(usize),
                        ToggleMaterial(usize),
                        ToggleFavorite(usize),
                    }
                    let mut card_action: Option<CardAction> = None;
                    // Drag-and-drop reorder only makes sense where the list order
                    // is the stored order: not in search results, Trash, or the
                    // date/open-files smart views.
                    let dnd_enabled = !searching
                        && !in_trash
                        && !matches!(
                            self.selection,
                            SidebarSelection::Filter(
                                SmartFilter::Last7Days
                                    | SmartFilter::OpenFiles
                                    | SmartFilter::Favorites
                            )
                        );
                    // Whole cards are drop targets: top half inserts before the
                    // card, bottom half after it. The highlight always marks
                    // exactly where the drop lands.
                    let mut drop_request: Option<(usize, Option<usize>, bool)> = None;
                    // Insertion mark: card rect plus whether the line goes
                    // below (true) or above it.
                    let mut mark: Option<(egui::Rect, bool)> = None;
                    let scroll_width = (ui.available_width() - 8.0).max(0.0);
                    let mut sheet_area = ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .max_width(scroll_width);
                    if let Some(y) = self.sheet_scroll_next.take() {
                        sheet_area = sheet_area.vertical_scroll_offset(y);
                    }
                    let scroll = sheet_area.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let mut material_header = false;
                        for idx in display_visible.clone() {
                            let card = self.sheet_title_preview(idx);
                            let display_title = card.0.clone();
                            let preview = card.1.clone();
                            let selected = self.is_selected(idx);
                            let width = ui.available_width();
                            let (words, _) = self.sheet_metrics(idx);
                            let material =
                                self.sheets.get(idx).map(|s| s.material).unwrap_or(false);
                            let favorite =
                                self.sheets.get(idx).map(|s| s.favorite).unwrap_or(false);
                            if grouped_material && material && !material_header {
                                material_header = true;
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("MATERIAL")
                                        .size(9.2)
                                        .strong()
                                        .color(self.theme.text_faint()),
                                );
                                ui.add_space(2.0);
                            }
                            let reading = Self::reading_minutes(words);
                            let age = self
                                .sheets
                                .get(idx)
                                .map(|s| {
                                    let at = s
                                        .modified
                                        .duration_since(UNIX_EPOCH)
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0);
                                    Self::snapshot_age(Self::now_secs(), at)
                                })
                                .unwrap_or_default();
                            let bg = if selected {
                                // Opaque: a translucent tint paints over whatever
                                // is behind it, and a second coat (selection, hover)
                                // doubles it into a fill the text cannot sit on.
                                flatten_over(self.theme.accent_soft(), self.theme.bg_sheets())
                            } else if self.sheets_hover == Some(SheetHover::Card(idx)) {
                                self.theme.card_hover()
                            } else {
                                self.theme.bg_sheets()
                            };
                            let render_card = |ui: &mut egui::Ui| {
                                egui::Frame::new()
                                    .fill(bg)
                                    .corner_radius(8.0)
                                    .inner_margin(egui::Margin {
                                        left: 12,
                                        right: 12,
                                        top: 7,
                                        bottom: 7,
                                    })
                                    .outer_margin(egui::Margin {
                                        left: 8,
                                        right: 8,
                                        top: 1,
                                        bottom: 1,
                                    })
                                    .show(ui, |ui| {
                                        // 12+12 inner and 8+8 outer come out of
                                        // the row width; subtract all of it.
                                        const CARD_CHROME: f32 = 40.0;
                                        ui.set_min_width(width - CARD_CHROME);
                                        ui.set_max_width(width - CARD_CHROME);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(display_title.clone())
                                                        .strong()
                                                        .size(12.5)
                                                        .color(self.theme.text_bright()),
                                                );
                                                let mut meta =
                                                    format!("{words} words · {reading} min");
                                                if favorite {
                                                    meta = format!("{} {meta}", icon::STAR);
                                                }
                                                if material {
                                                    meta.push_str(" · Material");
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(meta).size(9.5).color(
                                                                if material {
                                                                    self.theme.accent()
                                                                } else {
                                                                    self.theme.text_dim()
                                                                },
                                                            ),
                                                        );
                                                    },
                                                );
                                            });
                                            // One line, cut at the pane edge: the
                                            // preview is how a sheet is recognised.
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(preview.clone())
                                                        .size(10.5)
                                                        .color(self.theme.text_faint()),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    })
                                    .response
                            };
                            // One click-and-drag interaction for the whole card,
                            // so egui applies its press-then-decide grace:
                            // plain clicks select, real drags reorder.
                            let card_resp = render_card(ui).on_hover_text(format!("Edited {age}"));
                            let card_rect = card_resp.rect;
                            if selected {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(
                                        card_rect.left_top() + egui::vec2(2.0, 10.0),
                                        egui::vec2(3.0, (card_rect.height() - 20.0).max(8.0)),
                                    ),
                                    1.5,
                                    self.theme.accent(),
                                );
                            }
                            let resp = if dnd_enabled {
                                ui.interact(
                                    card_rect,
                                    egui::Id::unique(("sheet-drag", idx)),
                                    egui::Sense::click_and_drag(),
                                )
                            } else {
                                card_resp.interact(egui::Sense::click())
                            };
                            // Grace means is_being_dragged is only true after
                            // real movement, so the ghost never flashes on a
                            // plain click.
                            if dnd_enabled
                                && ui
                                    .ctx()
                                    .is_being_dragged(egui::Id::unique(("sheet-drag", idx)))
                            {
                                egui::DragAndDrop::set_payload(ui.ctx(), idx);
                                Self::drag_ghost(ui, egui::Id::unique(("sheet-drag", idx)), |ui| {
                                    render_card(ui);
                                });
                            }
                            // The card halves are the drop zones: top half
                            // inserts before, bottom half after. Highlight
                            // always marks exactly where the drop lands.
                            //
                            // Geometry-gated, not `dnd_hover_payload`-gated:
                            // the tooltip drag ghost covers the pointer, so
                            // egui hit-testing clears `contains_pointer`
                            // for the cards below it and those helpers never
                            // fire mid-drag. The pointer position plus this
                            // card's own rect is the same test without the
                            // occlusion problem.
                            if dnd_enabled {
                                let zone_at = |p: egui::Pos2| {
                                    Self::drop_zone(card_rect.top(), card_rect.height(), p.y, false)
                                };
                                if let Some(p) = ui.ctx().pointer_interact_pos() {
                                    if card_rect.contains(p) {
                                        if let Some(dragged) =
                                            egui::DragAndDrop::payload::<usize>(ui.ctx())
                                        {
                                            let after = zone_at(p) == DropZone::After;
                                            let moving =
                                                self.move_block(&display_visible, *dragged);
                                            if Self::reordered_visible(
                                                &visible,
                                                &moving,
                                                Some(idx),
                                                after,
                                            )
                                            .is_some()
                                            {
                                                mark = Some((card_rect, after));
                                            }
                                        }
                                        if ui.ctx().input(|i| i.pointer.any_released()) {
                                            if let Some(dragged) =
                                                egui::DragAndDrop::take_payload::<usize>(ui.ctx())
                                            {
                                                let after = zone_at(p) == DropZone::After;
                                                let moving =
                                                    self.move_block(&display_visible, *dragged);
                                                if Self::reordered_visible(
                                                    &visible,
                                                    &moving,
                                                    Some(idx),
                                                    after,
                                                )
                                                .is_some()
                                                {
                                                    drop_request =
                                                        Some((*dragged, Some(idx), after));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if resp.clicked() {
                                pick = Some(idx);
                                pick_extend = mods.shift;
                                pick_toggle = mods.command || mods.ctrl;
                            }
                            resp.context_menu(|ui| {
                                if !in_trash {
                                    let is_material =
                                        self.sheets.get(idx).map(|s| s.material).unwrap_or(false);
                                    if ui
                                        .button(if is_material {
                                            "Mark as sheet"
                                        } else {
                                            "Mark as material"
                                        })
                                        .clicked()
                                    {
                                        card_action = Some(CardAction::ToggleMaterial(idx));
                                        ui.close();
                                    }
                                    let is_favorite =
                                        self.sheets.get(idx).map(|s| s.favorite).unwrap_or(false);
                                    if ui
                                        .button(if is_favorite {
                                            "Remove from favorites"
                                        } else {
                                            "Add to favorites"
                                        })
                                        .clicked()
                                    {
                                        card_action = Some(CardAction::ToggleFavorite(idx));
                                        ui.close();
                                    }
                                    if ui.button("Move to Trash").clicked() {
                                        card_action = Some(CardAction::Delete(idx));
                                        ui.close();
                                    }
                                } else {
                                    if ui.button("Restore").clicked() {
                                        card_action = Some(CardAction::Restore(idx));
                                        ui.close();
                                    }
                                    if ui.button("Delete forever").clicked() {
                                        card_action = Some(CardAction::DeleteForever(idx));
                                        ui.close();
                                    }
                                }
                            });
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                hovered_now = Some(SheetHover::Card(idx));
                            }
                        }
                        if let Some((rect, after)) = mark {
                            let y = if after { rect.bottom() } else { rect.top() };
                            ui.painter().line_segment(
                                [
                                    egui::Pos2::new(rect.left() + 6.0, y),
                                    egui::Pos2::new(rect.right() - 6.0, y),
                                ],
                                egui::Stroke::new(2.0_f32, self.theme.accent()),
                            );
                        }
                    });
                    // Commit this frame's hover target for next frame's paint.
                    self.sheets_hover = hovered_now;
                    Self::autoscroll_while_dragging(
                        ctx,
                        &scroll,
                        egui::DragAndDrop::has_payload_of_type::<usize>(ctx),
                        &mut self.sheet_scroll_next,
                    );
                    if let Some((dragged, over, after)) = drop_request {
                        let moving = self.move_block(&display_visible, dragged);
                        if let Some(new_visible) =
                            Self::reordered_visible(&display_visible, &moving, over, after)
                        {
                            self.apply_sheet_order(
                                &display_visible,
                                &new_visible,
                                dragged,
                                &moving,
                            );
                        }
                    }
                    if let Some(idx) = pick {
                        self.pane_focus = PaneFocus::Sheets;
                        if pick_extend {
                            self.extend_sheet_selection(idx);
                        } else if pick_toggle {
                            self.toggle_sheet_selection(idx);
                        } else {
                            self.select_single_sheet(idx);
                        }
                    }
                    match card_action {
                        Some(CardAction::Delete(idx)) => self.trash_sheet(idx),
                        Some(CardAction::Restore(idx)) => self.restore_sheet(idx),
                        Some(CardAction::DeleteForever(idx)) => {
                            if let Some(sheet) = self.sheets.get(idx) {
                                self.confirm_delete =
                                    Some(ConfirmDelete::SheetForever(sheet.id.clone()));
                            }
                        }
                        Some(CardAction::ToggleMaterial(idx)) => {
                            let material = if let Some(sheet) = self.sheets.get_mut(idx) {
                                sheet.material = !sheet.material;
                                sheet.modified = SystemTime::now();
                                Some(sheet.material)
                            } else {
                                None
                            };
                            if let Some(material) = material {
                                self.status = if material {
                                    "Marked as material".to_string()
                                } else {
                                    "Marked as sheet".to_string()
                                };
                                self.reset_word_baseline();
                                self.save_library();
                            }
                        }
                        Some(CardAction::ToggleFavorite(idx)) => {
                            let favorite = if let Some(sheet) = self.sheets.get_mut(idx) {
                                sheet.favorite = !sheet.favorite;
                                sheet.modified = SystemTime::now();
                                Some(sheet.favorite)
                            } else {
                                None
                            };
                            if let Some(favorite) = favorite {
                                self.status = if favorite {
                                    "Added to favorites".to_string()
                                } else {
                                    "Removed from favorites".to_string()
                                };
                                self.save_library();
                            }
                        }
                        None => {}
                    }
                },
            );
    }

    fn show_dashboard_panel(&mut self, ui: &mut egui::Ui, dashboard_open: bool) {
        let _ = egui::Panel::right("dashboard")
            .resizable(true)
            .default_size(300.0)
            .min_size(260.0)
            .max_size(320.0)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_sheets_header())
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 10,
                        top: 10,
                        bottom: 8,
                    }),
            )
            .show_collapsible(ui, &mut (dashboard_open && !self.zen_mode), |ui| {
                self.show_dashboard_sidebar(ui);
            });
    }

    fn show_status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_panel())
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show_collapsible(
                ui,
                &mut (!self.zen_mode && !self.present_window_open),
                |ui| {
                    // Count what is open, including material sheets; unlike goals
                    // and export, the status line is about the text in front of you.
                    let targets = self.editor_targets();
                    let mut words = 0usize;
                    let mut chars = 0usize;
                    for i in &targets {
                        let (w, c) = self.sheet_metrics(*i);
                        words += w;
                        chars += c;
                    }
                    ui.horizontal(|ui| {
                        let (dot, label, hover) = if let Some(err) = &self.save_error {
                            (
                                Color32::from_rgb(0xd0, 0x6a, 0x3a),
                                "Not saved",
                                format!("Could not save: {err}\nRetrying automatically…"),
                            )
                        } else if let Some((_, err)) = &self.mirror_error {
                            (
                                Color32::from_rgb(0xd1, 0x9a, 0x66),
                                "Not synced",
                                format!(
                                    "A synced copy is out of date: {err}\n\
                                 The local library is saved; retrying on the next save"
                                ),
                            )
                        } else if self.save_pending {
                            (
                                Color32::from_rgb(0xd1, 0x9a, 0x66),
                                "Saving…",
                                "Saving changes…".to_string(),
                            )
                        } else {
                            (
                                Color32::from_rgb(0x4f, 0xa8, 0x64),
                                "Saved",
                                if self.status.is_empty() {
                                    "Changes are saved".to_string()
                                } else {
                                    self.status.clone()
                                },
                            )
                        };
                        ui.label(RichText::new(icon::CIRCLE).size(9.0).color(dot));
                        ui.label(RichText::new(label).size(10.5).color(self.theme.text_dim()))
                            .on_hover_text(hover);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} min read", Self::reading_minutes(words)))
                                    .size(10.5)
                                    .color(self.theme.text_faint()),
                            );
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(format!("{chars} characters"))
                                    .size(10.5)
                                    .color(self.theme.text_dim()),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("{words} words"))
                                    .size(10.5)
                                    .color(self.theme.text_dim()),
                            );
                        });
                    });
                },
            );
    }

    fn show_central_panel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_app())
                    .inner_margin(0.0),
            )
            .show(ui, |ui| {
                let frame = egui::Frame::new().fill(self.theme.bg_app()).inner_margin(
                    if self.present_window_open {
                        egui::Margin {
                            left: 18,
                            right: 18,
                            top: 14,
                            bottom: 14,
                        }
                    } else if self.split_open {
                        egui::Margin {
                            left: 10,
                            right: 10,
                            top: 8,
                            bottom: 8,
                        }
                    } else {
                        egui::Margin {
                            left: 54,
                            right: 54,
                            top: 54,
                            bottom: 54,
                        }
                    },
                );
                frame.show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    if self.present_window_open {
                        self.show_presenter_console(ctx, ui);
                    } else {
                        if self.find_open {
                            self.show_find_bar(ui);
                        }
                        // Hide the native caret: egui stretches it to the full row
                        // height, which looks absurd on tall paragraph-gap rows. A
                        // fixed-height caret is drawn in the overlay below instead.
                        ui.style_mut().visuals.text_cursor.stroke =
                            egui::Stroke::new(0.0, Color32::TRANSPARENT);
                        let targets = self.editor_targets();
                        if !self.split_open && !targets.is_empty() {
                            if let Some(sheet) = self.sheets.get(targets[0]) {
                                let group = sheet
                                    .group
                                    .and_then(|g| self.groups.get(g))
                                    .map(|g| g.name.to_uppercase())
                                    .unwrap_or_else(|| {
                                        sheet.section.sidebar_title().to_uppercase()
                                    });
                                let at = sheet
                                    .modified
                                    .duration_since(UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0);
                                let edited =
                                    Self::snapshot_age(Self::now_secs(), at).to_uppercase();
                                Self::measure_column(ui, 720.0, |ui| {
                                    ui.label(
                                        RichText::new(format!("{group}  /  EDITED {edited}"))
                                            .size(9.5)
                                            .color(self.theme.text_faint()),
                                    );
                                });
                                ui.add_space(12.0);
                            }
                        }
                        if self.split_open {
                            self.show_split_editors(ui);
                        } else if targets.is_empty() {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    RichText::new("No sheets here yet")
                                        .small()
                                        .color(self.theme.text_dim()),
                                );
                            });
                        } else if targets.len() == 1 {
                            let sel = targets[0];
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    Self::measure_column(ui, 720.0, |ui| {
                                        if self.typewriter {
                                            Self::typewriter_pad(ui);
                                        }
                                        self.edit_sheet_body(ui, sel, true);
                                        if self.typewriter {
                                            Self::typewriter_pad(ui);
                                        }
                                    });
                                });
                        } else {
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if self.typewriter {
                                        Self::typewriter_pad(ui);
                                    }
                                    for (n, idx) in targets.iter().enumerate() {
                                        if n > 0 {
                                            ui.add_space(16.0);
                                            ui.separator();
                                            ui.add_space(8.0);
                                        }
                                        Self::measure_column(ui, 720.0, |ui| {
                                            let title = self
                                                .sheets
                                                .get(*idx)
                                                .map(|s| Self::inferred_title(&s.content))
                                                .unwrap_or_else(|| "Untitled".to_string());
                                            ui.label(
                                                RichText::new(title)
                                                    .strong()
                                                    .size(20.0)
                                                    .color(self.theme.text_bright()),
                                            );
                                            ui.add_space(4.0);
                                            self.edit_sheet_body(ui, *idx, false);
                                        });
                                    }
                                    if self.typewriter {
                                        Self::typewriter_pad(ui);
                                    }
                                });
                        }
                    } // else: not presenting — show the editor above.
                });
            });
    }

    fn show_overlays(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.show_style_editor(ctx);
        self.show_export_popover(ctx);
        self.show_template_popup(ctx);
        self.show_table_editor(ctx);
        self.show_keyword_manager(ctx);
        self.show_search_popup(ctx);
        self.show_outline_popup(ctx);
        self.show_settings_popup(ctx);
        self.show_theme_editor(ctx);
        self.show_conflicts_popup(ctx);
        self.show_preview_window(ctx);
        self.show_present_windows(ctx);
        self.show_confirm_delete(ctx);
        #[cfg(feature = "dialogs")]
        self.dialogs.show_pending(Some(frame));
        // Window-wide drop hint, painted above everything else.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let theme = self.theme;
            egui::Area::new(egui::Id::unique("drop overlay"))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    let screen = ctx.input(|i| {
                        i.raw.screen_rect.unwrap_or(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(800.0, 600.0),
                        ))
                    });
                    ui.painter().rect_filled(screen, 0.0, theme.accent_soft());
                    ui.painter().text(
                        screen.center(),
                        egui::Align2::CENTER_CENTER,
                        "Drop images, Markdown, or a project archive",
                        FontId::proportional(18.0),
                        theme.text_bright(),
                    );
                });
        }
    }
}
