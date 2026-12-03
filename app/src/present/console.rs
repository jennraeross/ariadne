//! The presenter console: the stage, the filmstrip, the notes, and the
//! style sidebar, plus the viewports both windows open into.

use egui::{Color32, FontId, RichText, ScrollArea, Vec2};

use crate::icons as icon;
use crate::{Block, PresentAspect, PresentTab, Slide, SlideLayout, WritingApp};

impl WritingApp {
    /// Drive the audience window: open centered on the main window, close with
    /// the OS chrome, keep the elapsed timer ticking.
    pub(crate) fn show_present_windows(&mut self, ctx: &egui::Context) {
        if !self.present_window_open {
            return;
        }
        // The audience window only launches on the Slides tab: the Style
        // tab is for setup (and opening it shouldn't freeze on a second
        // window). Skipping the viewport here closes it when leaving
        // Slides, and reopens it when returning.
        if self.present_tab != PresentTab::Slides {
            return;
        }
        // Browser build: eframe serves a single canvas, so the audience
        // renders as a fullscreen modal over the console instead of a
        // second OS window. Esc / Exit returns to the console.
        if cfg!(target_arch = "wasm32") {
            if self.present_started_at.is_none() {
                self.present_started_at = Some(ctx.input(|i| i.time));
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            // screen_rect is the canvas rect: always available on web,
            // where viewport inner_rect is empty.
            let full = ctx.viewport_rect().size();
            let bg = self.theme.bg_app();
            let mut open = true;
            let mut do_close = false;
            egui::Window::new("Present")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .frame(
                    egui::Frame::new()
                        .fill(bg)
                        .inner_margin(egui::Margin::same(0)),
                )
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(full)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_size(ui.available_size());
                    // No title bar on web: an explicit way back that
                    // doesn't depend on the Esc key reaching the canvas.
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if ui.small_button("Exit (Esc)").clicked() {
                                do_close = true;
                            }
                        });
                    });
                    self.render_audience_viewport(ctx, ui);
                });
            if !open || do_close {
                self.close_present();
            }
            return;
        }
        if self.present_started_at.is_none() {
            self.present_started_at = Some(ctx.input(|i| i.time));
        }
        // Tick the console timer about once a second.
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let closed = ctx.input(|i| {
            i.raw
                .viewports
                .get(&Self::present_viewport_id())
                .map(|v| v.close_requested())
                .unwrap_or(false)
        });
        if closed {
            self.close_present();
            return;
        }
        let title = match self.present_sheet.and_then(|i| self.sheets.get(i)) {
            Some(sheet) => format!("Present — {}", Self::inferred_title(&sheet.content)),
            None => "Present".to_string(),
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([480.0, 320.0]);
        if !self.present_window_placed {
            if let Some(outer) = ctx.input(|i| i.raw.viewport().outer_rect) {
                let c = outer.center();
                builder = builder.with_position([(c.x - 480.0).max(0.0), (c.y - 320.0).max(0.0)]);
            }
            self.present_window_placed = true;
        }
        // Fill + margin live on the panel frame itself: CentralPanel
        // adds its own 8px inset, which would ring bleed images.
        // Image layouts bleed edge-to-edge like the PDF/PPTX exports;
        // text-only slides keep the padded look.
        let (bg, edge_to_edge) = {
            let total = self.present_count_cached();
            if total == 0 {
                (self.theme.bg_app(), false)
            } else {
                let idx = self.present_index.min(total - 1);
                let layouts = self.present_layouts_cached();
                let edge = matches!(
                    layouts.get(idx).copied().unwrap_or(SlideLayout::Stacked),
                    SlideLayout::FullBleed | SlideLayout::Grid | SlideLayout::Split { .. }
                );
                (
                    self.slide_scheme(idx).bg.unwrap_or(self.theme.bg_app()),
                    edge,
                )
            }
        };
        ctx.show_viewport_immediate(Self::present_viewport_id(), builder, |ui, _| {
            // The callback owns the viewport's Ui in 0.37; the context comes
            // from it so input can be read while the panel borrows the Ui.
            let vctx = ui.ctx().clone();
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(bg).inner_margin(if edge_to_edge {
                    egui::Margin::same(0)
                } else {
                    egui::Margin::symmetric(32, 24)
                }))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    // Audience viewport input: arrows/space advance, Esc ends.
                    if vctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                        self.close_present();
                        return;
                    }
                    let total = self.present_count_cached();
                    if vctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
                    }) {
                        self.present_step(1, total);
                    }
                    if vctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp)
                    }) {
                        self.present_step(-1, total);
                    }
                    if self.present_black {
                        let rect = ui.available_rect_before_wrap();
                        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
                    } else {
                        self.render_audience_viewport(&vctx, ui);
                    }
                });
        });
    }

    /// Presenter console: replaces the editor in the main window while
    /// presenting. Opens on the Style tab for setup; the Slides tab shows
    /// the console plus the audience window. Fills the window: console on
    /// the left with a teleprompter that takes the leftover height,
    /// filmstrip in a right column when room permits, else a horizontal
    /// row below. The Style tab edits the slide theme (font + rotating
    /// background colors) with a live filmstrip preview.
    pub(crate) fn show_presenter_console(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // The clock runs whether or not the pointer moves.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        // Audience-first: decode the current slide before the filmstrip
        // below can spend the frame's image budget, so the separate
        // audience viewport (rendered later this frame) hits warm textures.
        self.warm_present_current_images(ctx);
        let slides = self.present_slides_cached();
        let total = slides.len();
        if total == 0 {
            ui.centered_and_justified(|ui| {
                ui.label("Nothing to present.");
                if ui.button("End presentation").clicked() {
                    self.close_present();
                }
            });
            return;
        }
        if self.present_index >= total {
            self.present_index = total - 1;
        }
        // Console keys: slides move, B blacks the audience out, T pauses
        // the clock, Esc ends. The audience viewport has its own handlers.
        if self.present_tab == PresentTab::Slides {
            let now = ctx.input(|i| i.time);
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::B)) {
                self.present_black = !self.present_black;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::T)) {
                self.present_toggle_pause(now);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)
            }) {
                self.present_step(1, total);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp)
            }) {
                self.present_step(-1, total);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.close_present();
                return;
            }
        }
        let layouts = self.present_layouts_cached();
        self.presenter_console_top_bar(ctx, ui, total);
        ui.add_space(10.0);
        if self.present_tab == PresentTab::Slides {
            // The console proper: notes are the widest thing on screen. A
            // narrow window moves the clock rail under them rather than
            // falling back to the old stage.
            self.presenter_console_body(ctx, ui, slides.as_slice(), layouts.as_slice(), total);
        } else {
            let body_h = (ui.available_height() - 210.0).max(300.0);
            if ui.available_width() > 620.0 {
                let sidebar_w = if ui.available_width() < 900.0 {
                    320.0
                } else {
                    380.0
                };
                let stage_w = (ui.available_width() - sidebar_w - 14.0).max(300.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(stage_w, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            self.presenter_console_stage(
                                ctx,
                                ui,
                                slides.as_slice(),
                                layouts.as_slice(),
                                body_h,
                                self.present_tab == PresentTab::Style,
                            );
                        },
                    );
                    ui.add_space(14.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(sidebar_w, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            if self.present_tab == PresentTab::Style {
                                self.presenter_style_sidebar(ctx, ui, slides.as_slice(), body_h);
                            } else {
                                self.presenter_console_sidebar(ctx, ui, slides.as_slice(), body_h);
                            }
                        },
                    );
                });
            } else {
                self.presenter_console_stage(
                    ctx,
                    ui,
                    slides.as_slice(),
                    layouts.as_slice(),
                    body_h,
                    self.present_tab == PresentTab::Style,
                );
                ui.add_space(10.0);
                if self.present_tab == PresentTab::Style {
                    self.presenter_style_sidebar(ctx, ui, slides.as_slice(), body_h);
                } else {
                    self.presenter_console_sidebar(ctx, ui, slides.as_slice(), body_h);
                }
            }
            ui.add_space(10.0);
            self.presenter_filmstrip(ctx, ui, slides.as_slice(), layouts.as_slice(), false);
        }
    }

    /// The presenter console at its designed proportions: now/next
    /// thumbnails, speaker notes as the widest text, a clock rail and one
    /// centred transport bar. Fixed-point layout, no new widgets.
    pub(crate) fn presenter_console_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        layouts: &[SlideLayout],
        total: usize,
    ) {
        let theme = self.theme;
        let index = self.present_index.min(total.saturating_sub(1));
        let now = ctx.input(|i| i.time);
        let area = ui.available_rect_before_wrap();
        let narrow = area.width() < 980.0;
        let bar_h = 64.0_f32;
        let bar_top = (area.max.y - bar_h).max(area.min.y + 200.0);
        // Thumbnails keep their aspect but shrink to leave room when the
        // window is narrow; the rail moves under the notes there.
        let now_w = if narrow {
            (area.width() * 0.32).clamp(150.0, 260.0)
        } else {
            300.0
        };
        let now_h = now_w * 146.0 / 300.0;
        let next_w = now_w * 0.5;
        let next_h = next_w * 86.0 / 150.0;
        let rail_band = if narrow { 110.0 } else { 0.0 };
        let rail_x = if narrow {
            0.0
        } else {
            (area.width() - 380.0)
                .max(720.0)
                .min((area.width() - 260.0).max(320.0))
        };
        let rail = area.min.x + rail_x;
        let notes_w = if narrow {
            area.width() - 40.0
        } else {
            (rail_x - 40.0).max(260.0)
        };
        let notes_top = area.min.y + 72.0 + now_h + 34.0;
        let notes_bottom = bar_top - rail_band - 12.0;

        // NOW and NEXT, the existing slide render at thumbnail size.
        let now_rect =
            egui::Rect::from_min_size(area.min + egui::vec2(20.0, 72.0), egui::vec2(now_w, now_h));
        self.presenter_thumb(ctx, ui, slides, layouts, index, now_rect, true);
        self.presenter_text(
            ui,
            egui::pos2(area.min.x + 20.0, area.min.y + 76.0 + now_h),
            &format!("Slide {} of {total}", index + 1),
            8.5,
            theme.text_faint(),
            false,
        );
        if index + 1 < total {
            let next_rect = egui::Rect::from_min_size(
                area.min + egui::vec2(20.0 + now_w + 20.0, 72.0),
                egui::vec2(next_w, next_h),
            );
            self.presenter_thumb(ctx, ui, slides, layouts, index + 1, next_rect, false);
            self.presenter_text(
                ui,
                egui::pos2(area.min.x + 20.0 + now_w + 20.0, area.min.y + 76.0 + next_h),
                &format!("Slide {}", index + 2),
                8.5,
                theme.text_faint(),
                false,
            );
        }

        // Notes: the widest text on screen, which is the point.
        self.presenter_text(
            ui,
            egui::pos2(area.min.x + 20.0, notes_top),
            &format!("NOTES \u{00B7} SLIDE {}", index + 1),
            7.5,
            theme.accent(),
            true,
        );
        let notes = slides[index].notes_text();
        let notes_empty = notes.is_empty();
        let notes_rect = egui::Rect::from_min_max(
            egui::pos2(area.min.x + 20.0, notes_top + 16.0),
            egui::pos2(area.min.x + 20.0 + notes_w, notes_bottom),
        );
        let mut notes_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(notes_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        notes_ui.set_clip_rect(notes_rect.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt("presenter-console-notes")
            .max_height(notes_rect.height())
            .auto_shrink([false, false])
            .show(&mut notes_ui, |ui| {
                ui.set_max_width(notes_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(if notes.is_empty() {
                            "No notes for this slide.".to_string()
                        } else {
                            notes
                        })
                        .size(15.0)
                        .line_height(Some(26.25))
                        .color(if notes_empty {
                            theme.text_faint()
                        } else {
                            theme.text_main()
                        }),
                    )
                    .wrap(),
                );
            });

        // Clock rail: beside the notes where there is room, as a band under
        // them when there is not.
        let elapsed = self.present_elapsed_secs(now);
        let target = self.present_talk_target();
        let pause_reset_black = |ui: &mut egui::Ui,
                                 paused: bool,
                                 toggle: &mut bool,
                                 reset: &mut bool,
                                 black: &mut bool| {
            if ui
                .add_sized(
                    [70.0, 26.0],
                    egui::Button::new(
                        RichText::new(if paused { "Resume" } else { "Pause" }).size(10.0),
                    ),
                )
                .clicked()
            {
                *toggle = true;
            }
            if ui
                .add_sized(
                    [64.0, 26.0],
                    egui::Button::new(RichText::new("Reset").size(10.0)),
                )
                .clicked()
            {
                *reset = true;
            }
            if ui
                .add_sized(
                    [64.0, 26.0],
                    egui::Button::new(RichText::new("Black").size(10.0)),
                )
                .clicked()
            {
                *black = true;
            }
        };
        let mut do_pause = false;
        let mut do_reset = false;
        let mut do_black = false;
        if narrow {
            let band = bar_top - 100.0;
            self.presenter_text(
                ui,
                egui::pos2(area.min.x + 20.0, band),
                "ELAPSED",
                7.5,
                theme.text_faint(),
                true,
            );
            self.presenter_text(
                ui,
                egui::pos2(area.min.x + 20.0, band + 10.0),
                &Self::clock_text(elapsed),
                26.0,
                theme.text_bright(),
                true,
            );
            let buttons = egui::Rect::from_min_size(
                egui::pos2(area.min.x + 150.0, band + 6.0),
                egui::vec2(300.0, 26.0),
            );
            let mut controls = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(buttons)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            controls.spacing_mut().item_spacing.x = 8.0;
            pause_reset_black(
                &mut controls,
                self.present_paused,
                &mut do_pause,
                &mut do_reset,
                &mut do_black,
            );
            if let Some(target) = target {
                let average = target / total.max(1) as f64;
                self.presenter_text(
                    ui,
                    egui::pos2(area.min.x + 20.0, band + 42.0),
                    &format!(
                        "of {} talk \u{00B7} {} a slide on average",
                        Self::clock_text(target),
                        Self::clock_text(average.round())
                    ),
                    8.5,
                    theme.text_dim(),
                    false,
                );
            }
            let tick_y = band + 58.0;
            for i in 0..total.min(8) {
                let tick = egui::Rect::from_min_size(
                    egui::pos2(area.min.x + 20.0 + i as f32 * 35.0, tick_y),
                    egui::vec2(28.0, 4.0),
                );
                ui.painter().rect_filled(
                    tick,
                    2.0,
                    if i <= index {
                        theme.accent()
                    } else {
                        theme.card_selected()
                    },
                );
            }
            self.presenter_text(
                ui,
                egui::pos2(area.min.x + 20.0, band + 70.0),
                &format!(
                    "{} {} change slide \u{00B7} B black \u{00B7} T pause clock \u{00B7} Esc end",
                    icon::ARROW_LEFT,
                    icon::ARROW_RIGHT
                ),
                8.0,
                theme.text_faint(),
                false,
            );
        } else {
            self.presenter_text(
                ui,
                egui::pos2(rail, area.min.y + 58.0),
                "ELAPSED",
                7.5,
                theme.text_faint(),
                true,
            );
            self.presenter_text(
                ui,
                egui::pos2(rail, area.min.y + 70.0),
                &Self::clock_text(elapsed),
                34.0,
                theme.text_bright(),
                true,
            );
            if let Some(target) = target {
                let average = target / total.max(1) as f64;
                self.presenter_text(
                    ui,
                    egui::pos2(rail, area.min.y + 112.0),
                    &format!(
                        "of {} talk \u{00B7} {} a slide on average",
                        Self::clock_text(target),
                        Self::clock_text(average.round())
                    ),
                    8.5,
                    theme.text_dim(),
                    false,
                );
                let frac = (elapsed / target).clamp(0.0, 1.0) as f32;
                let track = egui::Rect::from_min_size(
                    egui::pos2(rail, area.min.y + 130.0),
                    egui::vec2(340.0, 4.0),
                );
                ui.painter()
                    .rect_filled(track, 2.0, theme.bg_sheets_header());
                let mut fill = track;
                fill.set_width(track.width() * frac);
                ui.painter().rect_filled(fill, 2.0, theme.accent());
            }
            let buttons = egui::Rect::from_min_size(
                egui::pos2(rail, area.min.y + 146.0),
                egui::vec2(340.0, 26.0),
            );
            let mut controls = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(buttons)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            controls.spacing_mut().item_spacing.x = 8.0;
            pause_reset_black(
                &mut controls,
                self.present_paused,
                &mut do_pause,
                &mut do_reset,
                &mut do_black,
            );
            self.presenter_text(
                ui,
                egui::pos2(rail, area.min.y + 186.0),
                "PROGRESS",
                7.5,
                theme.text_faint(),
                true,
            );
            for i in 0..total.min(8) {
                let tick = egui::Rect::from_min_size(
                    egui::pos2(rail + i as f32 * 43.0, area.min.y + 200.0),
                    egui::vec2(36.0, 4.0),
                );
                ui.painter().rect_filled(
                    tick,
                    2.0,
                    if i <= index {
                        theme.accent()
                    } else {
                        theme.card_selected()
                    },
                );
            }
            self.presenter_text(
                ui,
                egui::pos2(rail, area.min.y + 216.0),
                &format!(
                    "{} {} change slide \u{00B7} B black \u{00B7} T pause clock \u{00B7} Esc end",
                    icon::ARROW_LEFT,
                    icon::ARROW_RIGHT
                ),
                8.0,
                theme.text_faint(),
                false,
            );
        }
        if do_pause {
            self.present_toggle_pause(now);
        }
        if do_reset {
            self.present_started_at = Some(now);
            self.present_paused = false;
            self.present_paused_at = None;
            self.present_paused_total = 0.0;
        }
        if do_black {
            self.present_black = !self.present_black;
        }

        // One centred transport bar where the hands are.
        ui.painter().hline(
            area.x_range(),
            bar_top,
            egui::Stroke::new(1.0, theme.bg_sheets_header()),
        );
        let cx = area.center().x;
        let prev = egui::Rect::from_min_size(
            egui::pos2(cx - 170.0, bar_top + 17.0),
            egui::vec2(140.0, 30.0),
        );
        let next = egui::Rect::from_min_size(
            egui::pos2(cx - 18.0, bar_top + 17.0),
            egui::vec2(140.0, 30.0),
        );
        let mut transport = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(prev)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if transport
            .add_sized(
                [140.0, 30.0],
                egui::Button::new(
                    RichText::new(format!("{}  Previous", icon::ARROW_LEFT)).size(10.5),
                )
                .fill(theme.card_selected())
                .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header())),
            )
            .clicked()
        {
            self.present_step(-1, total);
        }
        let mut transport = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(next)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if transport
            .add_sized(
                [140.0, 30.0],
                egui::Button::new(
                    RichText::new(format!("Next  {}", icon::ARROW_RIGHT))
                        .size(10.5)
                        .strong()
                        .color(theme.bg_app()),
                )
                .fill(theme.accent()),
            )
            .clicked()
        {
            self.present_step(1, total);
        }
        self.presenter_text(
            ui,
            egui::pos2(cx + 140.0, bar_top + 25.0),
            &format!("{} / {total}", index + 1),
            10.0,
            theme.text_dim(),
            false,
        );
    }

    /// One slide as a read-only thumbnail with its border.
    pub(crate) fn presenter_thumb(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        layouts: &[SlideLayout],
        index: usize,
        rect: egui::Rect,
        current: bool,
    ) {
        let theme = self.theme;
        let scheme = self.slide_scheme(index);
        ui.painter()
            .rect_filled(rect, 4.0, scheme.bg.unwrap_or(theme.card_selected()));
        ui.painter().rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(
                if current { 2.0 } else { 1.0 },
                if current {
                    theme.accent()
                } else {
                    theme.bg_sheets_header()
                },
            ),
            egui::StrokeKind::Inside,
        );
        // Inset the slide from the frame: the thumbnail is a page, not a
        // clipped edge-to-edge crop.
        let inner = rect.shrink(6.0);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        self.render_slide(
            ctx,
            &mut child,
            &slides[index],
            index,
            (inner.width() / 900.0).clamp(0.15, 1.0),
            layouts.get(index).copied().unwrap_or(SlideLayout::Stacked),
            inner.height(),
        );
    }

    /// A single short label at a point, used by the console's fixed layout.
    pub(crate) fn presenter_text(
        &self,
        ui: &mut egui::Ui,
        pos: egui::Pos2,
        text: &str,
        size: f32,
        color: Color32,
        strong: bool,
    ) {
        let rect = egui::Rect::from_min_size(pos, egui::vec2(360.0, size * 1.6));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Min)),
        );
        let mut rich = RichText::new(text).size(size).color(color);
        if strong {
            rich = rich.strong();
        }
        child.add(egui::Label::new(rich).selectable(false));
    }

    /// Presenter top bar: title, centered timer and slide count, audience
    /// status, and the End action.
    pub(crate) fn presenter_console_top_bar(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        total: usize,
    ) {
        let theme = self.theme;
        let index = self.present_index.min(total.saturating_sub(1));
        let frame = egui::Frame::new()
            .fill(theme.bg_panel())
            .inner_margin(egui::Margin {
                left: 18,
                right: 14,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Presenter")
                            .size(14.0)
                            .strong()
                            .color(theme.text_bright()),
                    );
                    let title = self
                        .present_sheet
                        .and_then(|i| self.sheets.get(i))
                        .map(|s| Self::inferred_title(&Self::present_source(&s.content)))
                        .unwrap_or_default();
                    if !title.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(title).size(10.0).color(theme.text_dim()));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("End")
                                        .size(11.0)
                                        .strong()
                                        .color(theme.bg_app()),
                                )
                                .fill(theme.text_bright())
                                .min_size(Vec2::new(76.0, 32.0)),
                            )
                            .clicked()
                        {
                            self.close_present();
                        }
                        ui.add_space(10.0);
                        let (dot, label) = if self.present_window_open {
                            (Color32::from_rgb(0x4f, 0xa8, 0x64), "Audience connected")
                        } else {
                            (theme.text_faint(), "Audience closed")
                        };
                        ui.label(RichText::new(label).size(10.0).color(theme.text_dim()));
                        ui.label(RichText::new(icon::CIRCLE).size(9.0).color(dot));
                        if self.present_tab == PresentTab::Slides {
                            ui.add_space(10.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("{}  Style", icon::PALETTE))
                                            .size(10.5)
                                            .color(theme.text_dim()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Slide style and theme")
                                .clicked()
                            {
                                self.present_tab = PresentTab::Style;
                            }
                        }
                    });
                });
            });
        let rect = frame.response.rect;
        let timer = self.present_elapsed(ctx.input(|i| i.time));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{timer}    SLIDE {} / {total}", index + 1),
            FontId::proportional(13.0),
            theme.text_bright(),
        );
    }

    /// The slide stage. In Style mode it becomes the live theme preview.
    pub(crate) fn presenter_console_stage(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        layouts: &[SlideLayout],
        height: f32,
        caption: bool,
    ) {
        let theme = self.theme;
        let index = self.present_index.min(slides.len().saturating_sub(1));
        let layout = layouts.get(index).copied().unwrap_or(SlideLayout::Stacked);
        let scheme = self.slide_scheme(index);
        let slide_bg = scheme.bg.unwrap_or(theme.card_selected());
        egui::Frame::new()
            .fill(theme.bg_sidebar())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(14.0)
            .inner_margin(egui::Margin::symmetric(18, 16))
            .show(ui, |ui| {
                ui.set_height((height - 32.0).max(160.0));
                if caption {
                    ui.label(
                        RichText::new("LIVE PREVIEW")
                            .size(9.5)
                            .strong()
                            .color(theme.text_faint()),
                    );
                    ui.add_space(6.0);
                }
                let avail = ui.available_size();
                let mut w = avail.x.max(120.0);
                let mut h = w * 9.0 / 16.0;
                if h > avail.y {
                    h = avail.y.max(80.0);
                    w = h * 16.0 / 9.0;
                }
                let top = ((avail.y - h) / 2.0).max(0.0);
                ui.add_space(top);
                ui.horizontal(|ui| {
                    ui.add_space(((avail.x - w) / 2.0).max(0.0));
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 8.0, slide_bg);
                    ui.painter().rect_stroke(
                        rect,
                        8.0,
                        egui::Stroke::new(1.0, theme.bg_sheets_header()),
                        egui::StrokeKind::Inside,
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.set_clip_rect(rect.intersect(ui.clip_rect()));
                    self.render_slide(
                        ctx,
                        &mut child,
                        &slides[index],
                        index,
                        (w / 900.0).clamp(0.5, 1.6),
                        layout,
                        h,
                    );
                });
            });
    }

    /// Slides-tab sidebar: tabs, current title, notes, next slide, timer,
    /// transport, and audience state.
    pub(crate) fn presenter_console_sidebar(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        height: f32,
    ) {
        let theme = self.theme;
        let total = slides.len();
        let index = self.present_index.min(total.saturating_sub(1));
        egui::Frame::new()
            .fill(theme.bg_sidebar())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(12.0)
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_height((height - 24.0).max(200.0));
                ui.add_space(4.0);
                Self::dashboard_section(ui, theme, "NOW");
                let title = if slides[index].title.is_empty() {
                    "(untitled slide)".to_string()
                } else {
                    slides[index].title.clone()
                };
                ui.label(
                    RichText::new(title)
                        .size(16.0)
                        .strong()
                        .color(theme.text_bright()),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    Self::dashboard_section(ui, theme, "SPEAKER NOTES");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if self.present_notes_visible {
                                        icon::EYE
                                    } else {
                                        icon::EYE_SLASH
                                    })
                                    .size(13.0)
                                    .color(theme.text_faint()),
                                )
                                .frame(false),
                            )
                            .on_hover_text(if self.present_notes_visible {
                                "Hide notes"
                            } else {
                                "Show notes"
                            })
                            .clicked()
                        {
                            self.present_notes_visible = !self.present_notes_visible;
                        }
                    });
                });
                if self.present_notes_visible {
                    let notes = slides[index].notes_text();
                    ScrollArea::vertical()
                        .id_salt("present-sidebar-notes")
                        .max_height((height * 0.24).clamp(80.0, 150.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if notes.is_empty() {
                                    "No notes for this slide.".to_string()
                                } else {
                                    notes
                                })
                                .size(11.5)
                                .color(theme.text_main()),
                            );
                        });
                } else {
                    ui.label(
                        RichText::new("Notes hidden")
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                }
                ui.add_space(10.0);
                Self::dashboard_section(ui, theme, "UP NEXT");
                if index + 1 < total {
                    let next = &slides[index + 1];
                    egui::Frame::new()
                        .fill(theme.card_selected())
                        .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if next.title.is_empty() {
                                    "(untitled slide)".to_string()
                                } else {
                                    next.title.clone()
                                })
                                .size(12.0)
                                .strong()
                                .color(theme.text_bright()),
                            );
                            ui.label(
                                RichText::new(format!("Slide {}", index + 2))
                                    .size(9.5)
                                    .color(theme.text_faint()),
                            );
                        });
                } else {
                    ui.label(
                        RichText::new("End of deck")
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                }
                ui.add_space(10.0);
                Self::dashboard_section(ui, theme, "ELAPSED");
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.present_elapsed(ctx.input(|i| i.time)))
                            .size(26.0)
                            .strong()
                            .color(theme.text_bright()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Slide {} of {total}", index + 1))
                                .size(9.5)
                                .color(theme.text_faint()),
                        );
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            index > 0,
                            egui::Button::new(format!("{} Prev", icon::ARROW_LEFT))
                                .min_size(Vec2::new(86.0, 32.0)),
                        )
                        .clicked()
                    {
                        self.present_step(-1, total);
                    }
                    if ui
                        .add_enabled(
                            index + 1 < total,
                            egui::Button::new(format!("Next {}", icon::ARROW_RIGHT))
                                .fill(if index + 1 < total {
                                    theme.accent_soft()
                                } else {
                                    theme.card_hover()
                                })
                                .min_size(Vec2::new(86.0, 32.0)),
                        )
                        .clicked()
                    {
                        self.present_step(1, total);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::CIRCLE).size(8.0).color(
                        if self.present_window_open {
                            Color32::from_rgb(0x4f, 0xa8, 0x64)
                        } else {
                            theme.text_faint()
                        },
                    ));
                    ui.label(
                        RichText::new(if self.present_window_open {
                            "Audience window open"
                        } else {
                            "Audience window closed"
                        })
                        .size(9.5)
                        .color(theme.text_faint()),
                    );
                });
            });
    }

    /// Style-tab sidebar: the existing style controls in a scrollable panel.
    pub(crate) fn presenter_style_sidebar(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        _slides: &[Slide],
        height: f32,
    ) {
        let theme = self.theme;
        egui::Frame::new()
            .fill(theme.bg_sidebar())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(12.0)
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_height((height - 24.0).max(220.0));
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("present-style-sidebar")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.presenter_style(ctx, ui);
                    });
            });
    }

    /// Presenter console body: transport bar, current title, teleprompter
    /// notes, next-slide peek, and Prev/Next buttons. `notes_h` is the fixed
    /// teleprompter height, sized by the caller to fill the window.
    pub(crate) fn presenter_main(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        notes_h: f32,
    ) {
        let total = slides.len();
        let index = self.present_index;
        let theme = self.theme;
        // Transport bar.
        ui.horizontal(|ui| {
            if ui
                .button(format!("{}  End", icon::X))
                .on_hover_text("End presentation (Esc)")
                .clicked()
            {
                self.close_present();
                return;
            }
            ui.label(
                RichText::new(format!("{} / {total}", index + 1))
                    .strong()
                    .color(theme.text_bright()),
            );
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    icon::CLOCK_COUNTER_CLOCKWISE,
                    self.present_elapsed(ctx.input(|i| i.time))
                ))
                .color(theme.text_dim()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut visible = self.present_notes_visible;
                if ui
                    .checkbox(&mut visible, "Notes")
                    .on_hover_text("Show speaker notes here (never on the audience screen)")
                    .changed()
                {
                    self.present_notes_visible = visible;
                }
            });
        });
        ui.separator();
        ui.add_space(4.0);
        // Current slide title.
        let title = slides[index].title.clone();
        if title.is_empty() {
            ui.label(
                RichText::new("(untitled slide)")
                    .size(26.0)
                    .italics()
                    .color(theme.text_dim()),
            );
        } else {
            ui.label(
                RichText::new(title)
                    .size(30.0)
                    .strong()
                    .color(theme.text_bright()),
            );
        }
        ui.add_space(6.0);
        // Speaker notes teleprompter. Fixed height, sized by the caller to
        // fill the window (never shrink-to-fit: shrink measurement can
        // disagree with wrapped drawing and let the rows below overlap
        // long notes). Long notes scroll instead.
        if self.present_notes_visible {
            let notes = slides[index].notes_text();
            ScrollArea::vertical()
                .id_salt("present-notes")
                .min_scrolled_height(notes_h)
                .max_height(notes_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(if notes.is_empty() {
                            "No notes for this slide.".to_string()
                        } else {
                            notes
                        })
                        .size(17.0)
                        .color(theme.text_main()),
                    );
                });
            ui.add_space(4.0);
        }
        // Next slide peek.
        if index + 1 < total {
            let next_title = slides[index + 1].title.clone();
            ui.label(
                RichText::new(format!(
                    "Next: {}",
                    if next_title.is_empty() {
                        "(untitled slide)".to_string()
                    } else {
                        next_title
                    }
                ))
                .size(15.0)
                .color(theme.text_dim()),
            );
            ui.add_space(4.0);
        }
        // Transport buttons.
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    index > 0,
                    egui::Button::new(format!("{} Prev", icon::ARROW_LEFT)),
                )
                .clicked()
            {
                self.present_step(-1, total);
            }
            if ui
                .add_enabled(
                    index + 1 < total,
                    egui::Button::new(format!("Next {}", icon::ARROW_RIGHT)),
                )
                .clicked()
            {
                self.present_step(1, total);
            }
        });
    }

    /// One color-theme card in the presenter style panel.
    pub(crate) fn presenter_theme_card(
        &self,
        ui: &mut egui::Ui,
        name: &str,
        swatches: &[Color32],
        selected: bool,
    ) -> bool {
        let theme = self.theme;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(162.0, 52.0), egui::Sense::click());
        let fill = if selected {
            theme.accent_soft()
        } else if resp.hovered() {
            theme.card_hover()
        } else {
            theme.card_selected()
        };
        ui.painter().rect(
            rect,
            9.0,
            fill,
            egui::Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    theme.accent()
                } else {
                    theme.bg_sheets_header()
                },
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 10.0, rect.top() + 8.0),
            egui::Align2::LEFT_TOP,
            name,
            FontId::proportional(11.0),
            if selected {
                theme.accent()
            } else {
                theme.text_bright()
            },
        );
        for (i, color) in swatches.iter().take(5).enumerate() {
            let sw = egui::Rect::from_min_size(
                rect.left_top() + Vec2::new(10.0 + i as f32 * 15.0, 30.0),
                Vec2::new(11.0, 11.0),
            );
            ui.painter().rect_filled(sw, 3.0, *color);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    /// Presenter Style tab: header/body fonts plus rotating background
    /// colors. Empty colors follow the app theme; otherwise slide `i` uses
    /// `colors[i % len]`, so multiple colors rotate every slide.
    pub(crate) fn presenter_style(&mut self, _ctx: &egui::Context, ui: &mut egui::Ui) {
        let theme = self.theme;
        // Large Play button: moves to the Slides tab and launches the
        // audience window.
        ui.add_space(4.0);
        if ui
            .add_sized(
                egui::Vec2::new(ui.available_width(), 48.0),
                egui::Button::new(
                    RichText::new(format!("{}  Play", icon::PLAY))
                        .size(18.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(theme.accent()),
            )
            .on_hover_text("Start presenting: open the Slides tab and the audience window")
            .clicked()
        {
            self.present_tab = PresentTab::Slides;
            self.present_window_placed = false;
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Slide style")
                .size(22.0)
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
            RichText::new("Fonts and background colors for the audience window and minis.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(10.0);
        // Prebuilt color themes: a compact card grid, with the selected
        // preset (or the app theme) visible first and the rest behind a menu.
        Self::dashboard_section(ui, theme, "COLOR THEME");
        let matched = self.present_preset_match();
        let mut visible: Vec<(&'static str, [&'static str; 5])> = Vec::new();
        if let Some(name) = matched {
            if let Some(preset) = Self::PRESENT_THEMES.iter().find(|(n, _)| *n == name) {
                visible.push(*preset);
            }
        }
        for preset in Self::PRESENT_THEMES.iter() {
            if visible.len() >= 3 {
                break;
            }
            if !visible.iter().any(|(n, _)| *n == preset.0) {
                visible.push(*preset);
            }
        }
        let mut apply_preset: Option<Option<&'static str>> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let app_swatches = [
                theme.bg_app(),
                theme.bg_panel(),
                theme.accent(),
                theme.text_main(),
                theme.text_dim(),
            ];
            if self.presenter_theme_card(
                ui,
                "App theme",
                &app_swatches,
                self.present_colors.is_empty(),
            ) {
                apply_preset = Some(None);
            }
            for (name, cols) in &visible {
                let swatches: Vec<Color32> = cols
                    .iter()
                    .filter_map(|h| Self::present_color_from_hex(h))
                    .collect();
                if self.presenter_theme_card(ui, name, &swatches, matched == Some(*name)) {
                    apply_preset = Some(Some(*name));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.menu_button(
                RichText::new("More themes…")
                    .size(9.5)
                    .color(theme.accent()),
                |ui| {
                    for (name, cols) in Self::PRESENT_THEMES {
                        let swatches: Vec<Color32> = cols
                            .iter()
                            .filter_map(|h| Self::present_color_from_hex(h))
                            .collect();
                        ui.horizontal(|ui| {
                            for color in &swatches {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, 3.0, *color);
                            }
                            if ui.selectable_label(matched == Some(name), name).clicked() {
                                apply_preset = Some(Some(name));
                                ui.close();
                            }
                        });
                    }
                },
            );
            if !self.present_colors.is_empty() && matched.is_none() {
                ui.label(
                    RichText::new("Custom colors")
                        .size(9.5)
                        .color(theme.text_faint()),
                );
            }
        });
        if let Some(p) = apply_preset {
            match p {
                None => {
                    self.present_colors.clear();
                    self.save_library();
                }
                Some(name) => {
                    self.present_colors = Self::present_preset_colors(name);
                    self.save_library();
                }
            }
        }
        ui.add_space(12.0);
        // Header + body font pickers. Deferred apply so combo rows stay read-only.
        let families = self.system_font_families();
        ui.label(
            RichText::new("Header font")
                .strong()
                .color(theme.text_bright()),
        );
        let header_current = self
            .present_header_family()
            .unwrap_or_else(|| "Built-in".to_string());
        let mut apply_header: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("present header font")
            .selected_text(header_current)
            .width(200.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.present_header_family().is_none(), "Built-in")
                    .on_hover_text("The default proportional font")
                    .clicked()
                {
                    apply_header = Some(None);
                }
                for name in &families {
                    if ui
                        .selectable_label(
                            self.present_header_family().as_deref() == Some(name),
                            name,
                        )
                        .clicked()
                    {
                        apply_header = Some(Some(name.clone()));
                    }
                }
            });
        if let Some(f) = apply_header {
            self.present_header_font = f;
            // Legacy field stays empty going forward.
            self.present_font_family = None;
            self.save_library();
        }
        ui.label(
            RichText::new("Slide titles and subheadings.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("Body font")
                .strong()
                .color(theme.text_bright()),
        );
        let body_current = self
            .present_body_family()
            .unwrap_or_else(|| "Built-in".to_string());
        let mut apply_body: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("present body font")
            .selected_text(body_current)
            .width(200.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(self.present_body_family().is_none(), "Built-in")
                    .on_hover_text("The default proportional font")
                    .clicked()
                {
                    apply_body = Some(None);
                }
                for name in &families {
                    if ui
                        .selectable_label(self.present_body_family().as_deref() == Some(name), name)
                        .clicked()
                    {
                        apply_body = Some(Some(name.clone()));
                    }
                }
            });
        if let Some(f) = apply_body {
            self.present_body_font = f;
            self.present_font_family = None;
            self.save_library();
        }
        ui.label(
            RichText::new("Bullets, quotes, and placeholders; code stays monospace.")
                .small()
                .color(theme.text_dim()),
        );
        ui.add_space(12.0);
        // Background colors, rotating per slide.
        ui.label(
            RichText::new("Background colors")
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
        RichText::new(
            "Slides rotate through these: slide 1 uses color 1, slide 2 uses color 2, then repeats. Empty = the app theme.",
        )
        .small()
        .color(theme.text_dim()),
    );
        ui.add_space(4.0);
        let mut remove_idx: Option<usize> = None;
        let mut colors_dirty = false;
        for i in 0..self.present_colors.len() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}", i + 1))
                        .small()
                        .color(theme.text_dim()),
                );
                let mut col =
                    Self::present_color_from_hex(&self.present_colors[i]).unwrap_or(Color32::GRAY);
                if ui
                    .color_edit_button_srgba(&mut col)
                    .on_hover_text("Pick this slide color")
                    .changed()
                {
                    self.present_colors[i] = Self::present_color_hex(col);
                    colors_dirty = true;
                }
                // Hex field for precise edits and paste.
                let mut hex = self.present_colors[i].clone();
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut hex)
                        .desired_width(80.0)
                        .hint_text("#rrggbb"),
                );
                if resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                    let norm = if hex.starts_with('#') {
                        hex.clone()
                    } else {
                        format!("#{hex}")
                    };
                    if Self::present_color_from_hex(&norm).is_some() {
                        self.present_colors[i] = norm;
                        colors_dirty = true;
                    } else {
                        self.status = format!("Invalid color “{hex}” — use #rrggbb");
                    }
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove this color")
                    .clicked()
                {
                    remove_idx = Some(i);
                }
            });
        }
        if let Some(idx) = remove_idx {
            self.present_colors.remove(idx);
            self.save_library();
        } else if colors_dirty {
            self.save_library();
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .button("＋ Add color")
                .on_hover_text("Add another rotating background color")
                .clicked()
            {
                const PRESETS: [&str; 8] = [
                    "#1f2933", "#0f2a44", "#264653", "#5b2333", "#1e3a2f", "#3d2b56", "#7a2e2e",
                    "#134e4a",
                ];
                let next = PRESETS
                    .iter()
                    .find(|p| {
                        !self
                            .present_colors
                            .iter()
                            .any(|c| c.eq_ignore_ascii_case(*p))
                    })
                    .unwrap_or(&PRESETS[0]);
                self.present_colors.push(next.to_string());
                self.save_library();
            }
            if !self.present_colors.is_empty()
                && ui
                    .button("Use app theme")
                    .on_hover_text("Clear custom colors")
                    .clicked()
            {
                self.present_colors.clear();
                self.save_library();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Text contrast")
                    .strong()
                    .color(theme.text_bright()),
            );
            for color in [Color32::WHITE, Color32::from_rgb(24, 24, 24)] {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, color);
                ui.painter().rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.0, theme.bg_sheets_header()),
                    egui::StrokeKind::Inside,
                );
            }
            ui.label(
                RichText::new("Automatic")
                    .size(9.5)
                    .color(theme.text_faint()),
            );
        });
        ui.label(
            RichText::new("Light and dark text switch per background for contrast.")
                .size(9.5)
                .color(theme.text_faint()),
        );
        ui.add_space(8.0);
        // Coolors palette import: paste a coolors.co/palette/… link to
        // replace the colors above (offline string parsing, no network).
        ui.label(
            RichText::new("Import from Coolors")
                .strong()
                .color(theme.text_bright()),
        );
        ui.label(
        RichText::new("Paste a palette link, e.g. coolors.co/palette/ccd5ae-e9edc9-fefae0-faedcd-d4a373. Importing replaces the colors above.")
            .small()
            .color(theme.text_dim()),
    );
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.coolors_draft)
                    .desired_width(220.0)
                    .hint_text("coolors.co/palette/…"),
            );
            let import_clicked = ui
                .button("Import")
                .on_hover_text("Replace colors with the linked palette")
                .clicked();
            let enter_pressed =
                resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
            if import_clicked || enter_pressed {
                match Self::present_colors_from_coolors_link(&self.coolors_draft) {
                    Some(colors) => {
                        let n = colors.len();
                        self.present_colors = colors;
                        self.coolors_draft.clear();
                        self.save_library();
                        self.status = format!("Imported {n} colors from Coolors");
                    }
                    None => {
                        self.status =
                            "Couldn't find colors in that link — paste a coolors.co/palette/… link"
                                .to_string();
                    }
                }
            }
        });
        if !self.present_colors.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{} color{}: slide 1 uses {}, slide 2 uses {}, and so on.",
                    self.present_colors.len(),
                    if self.present_colors.len() == 1 {
                        ""
                    } else {
                        "s"
                    },
                    self.present_colors[0],
                    if self.present_colors.len() > 1 {
                        self.present_colors[1].as_str()
                    } else {
                        self.present_colors[0].as_str()
                    },
                ))
                .small()
                .color(theme.text_dim()),
            );
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(RichText::new("Export").strong().color(theme.text_bright()));
        ui.label(
        RichText::new("Save this deck with the style above: background colors, header/body fonts, and contrast text.")
            .small()
            .color(theme.text_dim()),
    );
        ui.label(
            RichText::new("Aspect ratio")
                .strong()
                .color(theme.text_bright()),
        );
        let aspect_title = self.present_aspect.hint().to_string();
        let mut apply_aspect: Option<PresentAspect> = None;
        egui::ComboBox::from_id_salt("present aspect")
            .selected_text(aspect_title)
            .width(200.0)
            .show_ui(ui, |ui| {
                for aspect in [PresentAspect::SixteenNine, PresentAspect::FourThree] {
                    if ui
                        .selectable_label(self.present_aspect == aspect, aspect.hint())
                        .on_hover_text(if aspect == PresentAspect::SixteenNine {
                            "Widescreen slides (13.33×7.5in)"
                        } else {
                            "Classic slides (10×7.5in)"
                        })
                        .clicked()
                    {
                        apply_aspect = Some(aspect);
                    }
                }
            });
        if let Some(aspect) = apply_aspect {
            self.present_aspect = aspect;
            self.save_library();
        }
        let aspect_hint = self.present_aspect.title();
        let busy = self.present_export_busy();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if ui
                    .button(format!("{} PDF", icon::FILE_PDF))
                    .on_hover_text(format!("One {aspect_hint} page per slide, no notes"))
                    .clicked()
                {
                    self.do_present_export(false);
                }
                if ui
                    .button(format!("{} PowerPoint", icon::FILE_DOC))
                    .on_hover_text(format!(
                        "Editable {aspect_hint} .pptx with real notes slides"
                    ))
                    .clicked()
                {
                    self.do_present_export(true);
                }
            });
            if busy {
                ui.spinner();
            }
        });
        ui.label(
        RichText::new("PDF has slides only; PowerPoint includes the speaker notes as real notes slides. Shapes stay editable.")
            .small()
            .color(theme.text_dim()),
    );
    }

    /// Filmstrip of slide miniatures for jumping anywhere in the deck:
    /// a right-hand column when `vertical`, a horizontal row otherwise.
    /// Large decks render lightweight cards (title + summary) instead of
    /// full slide layouts so opening never lays out hundreds of slides.
    pub(crate) fn presenter_filmstrip(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slides: &[Slide],
        layouts: &[SlideLayout],
        vertical: bool,
    ) {
        let theme = self.theme;
        let index = self.present_index;
        ui.label(RichText::new("Slides").small().color(theme.text_dim()));
        // Full miniature layouts cost a full text layout + image decode
        // per slide. Past ~40 slides that freezes opening, so use a cheap
        // summary card (no images, no per-block layout). Also stay simple
        // until the current audience slide is uploaded, so minis never
        // steal the decode budget from the first audience paint.
        let simple = slides.len() > 40 || !self.present_current_images_ready(slides, index);
        if vertical {
            ScrollArea::vertical()
                .id_salt("present-strip-v")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for ((i, slide), layout) in slides.iter().enumerate().zip(layouts) {
                        if simple {
                            self.show_slide_card_simple(ui, slide, i, i == index, 248.0);
                        } else {
                            self.show_slide_mini(ctx, ui, slide, i, i == index, 248.0, *layout);
                        }
                    }
                });
        } else {
            // Bottom row: fixed height so minis never push the layout
            // around; the strip scrolls horizontally.
            ScrollArea::horizontal()
                .id_salt("present-strip-h")
                .min_scrolled_height(172.0)
                .max_height(172.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        for ((i, slide), layout) in slides.iter().enumerate().zip(layouts) {
                            if simple {
                                self.show_slide_card_simple(ui, slide, i, i == index, 210.0);
                            } else {
                                self.show_slide_mini(ctx, ui, slide, i, i == index, 210.0, *layout);
                            }
                        }
                    });
                });
        }
    }

    /// One clickable slide miniature: the real slide rendered small on a
    /// fixed 16:9 card (traditional PowerPoint ratio), clipped like a slide
    /// sorter, with the selected slide outlined in the accent color.
    /// Wrapped in its own vertical layout: minis live in a horizontal
    /// filmstrip row, and a child Ui inherits the row's horizontal layout
    /// unless told otherwise — which would lay the slide out as one
    /// unwrapped line and stretch the card absurdly wide.
    pub(crate) fn show_slide_mini(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slide: &Slide,
        number: usize,
        selected: bool,
        width: f32,
        layout: SlideLayout,
    ) {
        ui.vertical(|ui| {
            self.show_slide_card(ctx, ui, slide, number, selected, width, layout);
        });
    }

    /// The miniature slide card itself: number label plus fixed-ratio
    /// clipped slide. Must run inside a vertical layout (see above).
    /// Lightweight summary card for large decks: title + visual summary,
    /// no per-block layout and no image decodes, at the same fixed size so
    /// the strip scans identically.
    pub(crate) fn show_slide_card_simple(
        &mut self,
        ui: &mut egui::Ui,
        slide: &Slide,
        number: usize,
        selected: bool,
        width: f32,
    ) {
        let theme = self.theme;
        let scheme = self.slide_scheme(number);
        ui.label(
            RichText::new(format!("{}", number + 1))
                .small()
                .color(theme.text_dim()),
        );
        let card_h = width * 9.0 / 16.0;
        let card_bg = scheme.bg.unwrap_or(if selected {
            theme.card_selected()
        } else {
            theme.bg_sheets()
        });
        let title = if slide.title.is_empty() {
            "(untitled)".to_string()
        } else {
            slide.title.clone()
        };
        let visuals = slide.visual.len();
        let images = slide
            .visual
            .iter()
            .filter(|b| matches!(b, Block::Image { .. }))
            .count();
        let summary = if images > 0 && visuals > images {
            format!("{visuals} blocks · {images} img")
        } else if images > 0 {
            format!("{images} image{}", if images == 1 { "" } else { "s" })
        } else if visuals == 0 {
            "notes only".to_string()
        } else {
            format!("{visuals} block{}", if visuals == 1 { "" } else { "s" })
        };
        let frame = egui::Frame::new()
            .fill(card_bg)
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(width);
                ui.set_min_height(card_h);
                ui.set_max_height(card_h);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).strong().color(scheme.bright));
                    ui.label(RichText::new(summary).small().color(scheme.dim));
                });
            });
        let resp = ui.interact(
            frame.response.rect,
            egui::Id::new(("present-mini", number)),
            egui::Sense::click(),
        );
        if selected {
            ui.painter().rect_stroke(
                frame.response.rect,
                6.0,
                egui::Stroke::new(2.0, theme.accent()),
                egui::StrokeKind::Outside,
            );
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.present_index = number;
        }
        ui.add_space(6.0);
    }

    /// The miniature slide card itself: number label plus fixed-ratio
    /// clipped slide. Must run inside a vertical layout (see above).
    pub(crate) fn show_slide_card(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        slide: &Slide,
        number: usize,
        selected: bool,
        width: f32,
        layout: SlideLayout,
    ) {
        let theme = self.theme;
        let scheme = self.slide_scheme(number);
        ui.label(
            RichText::new(format!("{}", number + 1))
                .small()
                .color(theme.text_dim()),
        );
        // Fixed slide ratio: overlong slides clip instead of stretching
        // the card, so the strip scans like PowerPoint's slide sorter.
        // Custom colors paint the card itself so the rotation is visible
        // in the sorter. Image slides bleed to the card edges like the
        // audience window; text slides keep the padded card look.
        let card_h = width * 9.0 / 16.0;
        let card_bg = scheme.bg.unwrap_or(if selected {
            theme.card_selected()
        } else {
            theme.bg_sheets()
        });
        let image_layout = !matches!(layout, SlideLayout::Stacked);
        let frame = egui::Frame::new()
            .fill(card_bg)
            .corner_radius(6.0)
            .inner_margin(if image_layout {
                egui::Margin::same(0)
            } else {
                egui::Margin::symmetric(10, 8)
            })
            .show(ui, |ui| {
                ui.set_width(width);
                ScrollArea::vertical()
                    .id_salt(("present-mini-clip", number))
                    .min_scrolled_width(width)
                    .max_width(width)
                    .min_scrolled_height(card_h)
                    .max_height(card_h)
                    .auto_shrink([false, false])
                    .scroll_source(egui::scroll_area::ScrollSource::NONE)
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            self.render_slide(ctx, ui, slide, number, 0.25, layout, card_h);
                        });
                    });
            });
        let resp = ui.interact(
            frame.response.rect,
            egui::Id::new(("present-mini", number)),
            egui::Sense::click(),
        );
        if selected {
            ui.painter().rect_stroke(
                frame.response.rect,
                6.0,
                egui::Stroke::new(2.0, theme.accent()),
                egui::StrokeKind::Outside,
            );
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.present_index = number;
        }
        ui.add_space(6.0);
    }

    /// Keyboard transport for presentation mode. Guarded so typing in the
    /// find bar, palette, or settings never advances slides.
    pub(crate) fn present_key_transport(&mut self, ctx: &egui::Context) {
        if !self.present_window_open || self.find_open || self.search_open || self.settings_open {
            return;
        }
        let total = self.present_count_cached();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_present();
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)
        }) {
            self.present_step(1, total);
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp)
        }) {
            self.present_step(-1, total);
        }
    }
}
