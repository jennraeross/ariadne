//! Reading the desktop's (Omarchy) palette and turning it into a theme.

use egui::Color32;

use super::{AppTheme, ThemePalette};
use crate::ui::color::readable_on;

/// The desktop palette, resolved once at startup. `None` when there is no
/// Omarchy theme (or on wasm), in which case "Follow desktop" shows the dark one.
pub(crate) static DESKTOP_THEME: std::sync::OnceLock<Option<(ThemePalette, bool)>> =
    std::sync::OnceLock::new();

pub(crate) fn desktop_theme() -> Option<(ThemePalette, bool)> {
    DESKTOP_THEME.get().copied().flatten()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_desktop_theme() {
    let _ = DESKTOP_THEME.set(omarchy_theme::discover(None).and_then(|files| {
        let text = std::fs::read_to_string(&files.colors).ok()?;
        let map = omarchy_theme::parse_pairs(&text);
        let dark = map
            .get("mode")
            .map(|mode| !mode.eq_ignore_ascii_case("light"))
            .unwrap_or(true);
        let color = |key: &str| {
            map.get(key)
                .and_then(|hex| omarchy_theme::parse_hex(hex))
                .map(|c| Color32::from_rgba_unmultiplied(c.0, c.1, c.2, c.3))
        };
        Some((omarchy_palette(dark, color), dark))
    }));
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn load_desktop_theme() {
    let _ = DESKTOP_THEME.set(None);
}

/// Linear mix of two colours; used for the card states, which must stay ordered
/// (rest → hover → selected) whatever the theme's contrast.
pub(crate) fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 * (1.0 - t) + b as f32 * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

/// Maps the desktop's roles onto this app's. Surfaces come from the theme's
/// three background levels; text and accents are lifted until they are readable
/// on the surface they sit on, because a terminal palette's colours are chosen
/// for a terminal's own background, not for this app's panels.
pub(crate) fn omarchy_palette(dark: bool, color: impl Fn(&str) -> Option<Color32>) -> ThemePalette {
    let base = if dark {
        AppTheme::Dark.palette()
    } else {
        AppTheme::Light.palette()
    };
    let pick = |key: &str, fallback: Color32| color(key).unwrap_or(fallback);

    let bg_app = pick("darker_background", pick("background", base.bg_app));
    let bg_panel = pick("dark_background", pick("background", base.bg_panel));
    let bg_sheets = pick("background", base.bg_sheets);
    let ed_code_bg = pick(
        "darker_background",
        pick("dark_background", base.ed_code_bg),
    );

    let text_main = readable_on(pick("foreground", base.text_main), bg_app, 7.0);
    let ed_text = readable_on(pick("foreground", base.ed_text), bg_sheets, 7.0);
    let muted = pick("muted", base.text_dim);
    let accent = readable_on(pick("accent", base.accent), bg_app, 4.5);

    ThemePalette {
        bg_app,
        bg_panel,
        text_main,
        text_bright: readable_on(
            pick("bright_foreground", pick("foreground", base.text_bright)),
            bg_app,
            10.0,
        ),
        text_dim: readable_on(muted, bg_app, 4.5),
        accent,
        ed_text,
        ed_marker: readable_on(muted, bg_sheets, 3.0),
        ed_heading: readable_on(pick("yellow", base.ed_heading), bg_sheets, 4.5),
        ed_code: readable_on(pick("green", base.ed_code), bg_sheets, 4.5),
        ed_code_bg,
        ed_code_underline: readable_on(muted, bg_sheets, 3.0),
        ed_quote: readable_on(pick("blue", base.ed_quote), bg_sheets, 4.5),
        ed_link_url: readable_on(pick("blue", base.ed_link_url), bg_sheets, 4.5),
        ed_dim2: readable_on(muted, bg_sheets, 3.0),
        ed_strike: readable_on(pick("red", base.ed_strike), bg_sheets, 4.5),
        ed_italic: ed_text,
        ed_caret: pick("accent", base.ed_caret),
        grammar_spelling: readable_on(pick("red", base.grammar_spelling), bg_sheets, 4.5),
        ed_margin_mark: readable_on(muted, bg_sheets, 3.0),
        text_faint: readable_on(muted, bg_app, 3.0),
        card_selected: mix_rgb(bg_sheets, ed_text, 0.16),
        card_hover: mix_rgb(bg_sheets, ed_text, 0.08),
        bg_sheets,
        bg_sheets_header: pick("dark_background", base.bg_sheets_header),
        bg_sidebar: pick("darker_background", base.bg_sidebar),
    }
}
