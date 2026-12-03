//! Interface preferences: scale, scroll speed, theme refresh, update checks.

use crate::{
    custom_theme, sanitize_scroll_speed, sanitize_ui_scale, update, ResolvedTheme, UpdateStatus,
    WindowState, WritingApp,
};

impl WritingApp {
    /// Set the interface scale (zoom factor), keeping it in the persisted
    /// window state so it survives restarts on this display.
    pub(crate) fn set_ui_scale(&mut self, scale: f32) {
        let scale = sanitize_ui_scale(scale);
        if (scale - self.ui_scale).abs() < 0.001 {
            return;
        }
        self.ui_scale = scale;
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::store_text(crate::web::UI_SCALE_KEY, &format!("{scale}"));
        }
        self.persist_view_prefs();
        self.status = format!("Interface scale: {:.0}%", scale * 100.0);
    }

    /// Set the wheel/trackpad scroll multiplier.
    pub(crate) fn set_scroll_speed(&mut self, speed: f32) {
        let speed = sanitize_scroll_speed(speed);
        self.scroll_speed = speed;
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::store_text(crate::web::SCROLL_SPEED_KEY, &format!("{speed}"));
        }
        self.persist_view_prefs();
        self.status = format!("Scroll speed: {speed:.2}×");
    }

    /// Write interface preferences into the window state as soon as they
    /// change, not only on a clean exit: a crash, logout, or window-manager
    /// kill must not drop the scale/scroll settings. Geometry stays as
    /// last tracked; the next tracking pass refreshes it.
    pub(crate) fn persist_view_prefs(&mut self) {
        if self.screenshot_path.is_some() {
            return;
        }
        let mut state = match self.last_window_state.or_else(Self::load_window_state) {
            Some(state) => state,
            // No tracked geometry yet: build one from this frame's size so
            // a scale change in the first second still persists (and so
            // Wayland, which reports no window position, still gets a file).
            None => WindowState {
                width: self.last_viewport_size.x,
                height: self.last_viewport_size.y,
                x: None,
                y: None,
                maximized: false,
                ui_scale: self.ui_scale,
                scroll_speed: self.scroll_speed,
            },
        };
        if state.width < 100.0 || state.height < 100.0 {
            // No size observed yet; the tracking pass will write these
            // preferences with the geometry on its next save.
            return;
        }
        state.ui_scale = self.ui_scale;
        state.scroll_speed = self.scroll_speed;
        Self::save_window_state_quick(&state);
        self.last_window_state = Some(state);
    }

    /// Recompute the effectively active chrome: the editor draft wins
    /// while open, else the active custom theme, else the built-in.
    pub(crate) fn refresh_theme(&mut self) {
        if let Some(keys) = &self.theme_draft {
            let (palette, dark) = custom_theme::resolve(keys);
            self.theme = ResolvedTheme { palette, dark };
            return;
        }
        let custom = self.active_custom.as_ref().and_then(|id| {
            self.custom_themes
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.keys)
        });
        if let Some(keys) = custom {
            let (palette, dark) = custom_theme::resolve(&keys);
            self.theme = ResolvedTheme { palette, dark };
        } else {
            self.theme = self.app_theme.resolved();
        }
    }

    /// Persist custom themes and the active selection (per-machine file).
    pub(crate) fn save_custom_themes(&mut self) {
        custom_theme::save_all(
            Self::library_dir(),
            &self.custom_themes,
            self.active_custom.as_deref(),
        );
    }

    /// Whether in-app update checks may run. Headless screenshot runs,
    /// `ARIADNE_NO_UPDATE_CHECK=1` runs, and unit tests never touch the
    /// network. The browser build never checks: it is served, not installed.
    pub(crate) fn updates_enabled(&self) -> bool {
        if cfg!(target_arch = "wasm32") {
            return false;
        }
        !cfg!(test)
            && self.screenshot_path.is_none()
            && std::env::var("ARIADNE_NO_UPDATE_CHECK").is_err()
    }

    /// Start an update check on a background thread. No-op while a check
    /// is already in flight.
    pub(crate) fn update_check_now(&mut self) {
        if !self.updates_enabled() {
            return;
        }
        if matches!(self.update_state.status, UpdateStatus::Checking) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_state.rx = Some(rx);
        self.update_state.status = UpdateStatus::Checking;
        std::thread::spawn(move || {
            let _ = tx.send(update::fetch_latest());
        });
    }

    /// Drain a finished check and fire the automatic startup check once:
    /// a few seconds after launch, when auto-check is on and the last
    /// check is over a day old.
    pub(crate) fn update_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.update_state.rx.as_ref() {
            let mut last = None;
            for r in rx.try_iter() {
                last = Some(r);
            }
            if let Some(result) = last {
                self.update_state.rx = None;
                let checked_unix = update::now_unix();
                self.update_state.prefs.last_check_unix = checked_unix;
                update::save_prefs(Self::library_dir(), &self.update_state.prefs);
                match result {
                    Ok(info) => {
                        if update::is_newer(update::current_version(), &info.tag) {
                            self.update_state.status = UpdateStatus::Available { info };
                            self.status = "A new version of Ariadne is available".to_string();
                        } else {
                            self.update_state.status = UpdateStatus::UpToDate { checked_unix };
                        }
                    }
                    Err(msg) => {
                        self.update_state.status = UpdateStatus::Failed(msg.clone());
                        self.status = format!("Update check failed: {msg}");
                    }
                }
            } else if matches!(self.update_state.status, UpdateStatus::Checking) {
                ctx.request_repaint();
            }
        }
        if !self.update_state.auto_attempted {
            // `ctx.time()` counts from process start; wait a few seconds
            // so the check never delays first paint. No repaint is
            // requested here: like the background sync ticks, the check
            // fires on the next frame after the delay (any interaction
            // or worker repaint drives frames).
            if ctx.input(|i| i.time) > 5.0 {
                self.update_state.auto_attempted = true;
                let stale = update::now_unix()
                    .saturating_sub(self.update_state.prefs.last_check_unix)
                    >= update::AUTO_CHECK_INTERVAL_SECS;
                if self.update_state.prefs.auto_check && stale {
                    self.update_check_now();
                }
            }
        }
    }
}

impl WritingApp {
    pub(crate) fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        self.frame_count = self.frame_count.saturating_add(1);
        let shot_frame = std::env::var("ARIADNE_SCREENSHOT_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(120);
        if self.frame_count == shot_frame && !self.screenshot_requested {
            self.screenshot_requested = true;
            // The image arrives in this callback now, not as an input event.
            // The request itself does not repaint, so the close is nudged.
            let path = path.clone();
            let ctx_for_close = ctx.clone();
            ctx.request_screenshot(move |image| {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let pixels: Vec<u8> = image
                    .pixels
                    .iter()
                    .flat_map(|c| [c.r(), c.g(), c.b(), c.a()])
                    .collect();
                if let Some(img) =
                    image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, pixels)
                {
                    let _ = img.save(&path);
                }
                ctx_for_close.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx_for_close.request_repaint();
            });
        }
    }
}
