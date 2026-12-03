//! Persisted window geometry and the display preferences that live with it.

use serde::{Deserialize, Serialize};

use crate::{default_scroll_speed, default_ui_scale, sanitize_scroll_speed, sanitize_ui_scale};

/// Persisted main-window geometry: content size plus outer position.
/// Lives in `window.json` next to `library.json` (never synced), so the
/// app reopens where the user left it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowState {
    pub(crate) width: f32,
    pub(crate) height: f32,
    #[serde(default)]
    pub(crate) x: Option<f32>,
    #[serde(default)]
    pub(crate) y: Option<f32>,
    #[serde(default)]
    pub(crate) maximized: bool,
    /// Interface scale for this display. Lives with the window geometry
    /// because it is a per-machine/display preference, not library data.
    #[serde(default = "default_ui_scale")]
    pub(crate) ui_scale: f32,
    /// Multiplier applied to wheel/trackpad scrolling.
    #[serde(default = "default_scroll_speed")]
    pub(crate) scroll_speed: f32,
}

impl WindowState {
    /// Inner size handed to the viewport builder. Width/height are stored
    /// as logical points at `ui_scale`, but winit interprets the builder in
    /// native-scale points, so the zoom is undone here. Without this, every
    /// restart would open a window `ui_scale` times too small and each
    /// restart would shrink it again.
    pub(crate) fn builder_size(self) -> egui::Vec2 {
        let z = sanitize_ui_scale(self.ui_scale);
        egui::Vec2::new(self.width * z, self.height * z)
    }

    /// Outer position for the viewport builder, in the same native-scale
    /// points as [`Self::builder_size`].
    pub(crate) fn builder_pos(self) -> Option<egui::Vec2> {
        let z = sanitize_ui_scale(self.ui_scale);
        Some(egui::Vec2::new(self.x? * z, self.y? * z))
    }

    /// Validate loaded values: sizes must be finite (clamped to sane
    /// bounds), positions must be finite or dropped. Returns `None` when
    /// the size itself is unusable.
    pub(crate) fn sanitized(mut self) -> Option<Self> {
        if !self.width.is_finite() || !self.height.is_finite() {
            return None;
        }
        self.width = self.width.clamp(400.0, 5000.0);
        self.height = self.height.clamp(300.0, 5000.0);
        self.ui_scale = sanitize_ui_scale(self.ui_scale);
        self.scroll_speed = sanitize_scroll_speed(self.scroll_speed);
        if let Some(x) = self.x {
            if !x.is_finite() || x < -10000.0 || x > 10000.0 {
                self.x = None;
            }
        }
        if let Some(y) = self.y {
            if !y.is_finite() || y < -10000.0 || y > 10000.0 {
                self.y = None;
            }
        }
        Some(self)
    }
}
