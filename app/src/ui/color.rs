//! Colour maths (contrast, lifting, tinting) and the full-width library row
//! that all the panels draw their rows with.

use crate::ResolvedTheme;
use egui::Color32;

/// One full-width library row: reserves a `height`-tall rect spanning the
/// available width, paints the hover/selection background first (so it stays
/// behind the text), then draws `add_contents` on top via a non-allocating
/// child UI. Returns the row interaction response.
///
/// Row contents must be hover-only and non-selectable labels: egui unions a
/// label's sense with click-and-drag when text selection is on, and anything
/// painted after (on top of) the interaction rect steals presses. Use
/// [`full_width_row_label`] for the text.
pub(crate) fn full_width_row(
    ui: &mut egui::Ui,
    id: egui::Id,
    sense: egui::Sense,
    height: f32,
    selected: bool,
    selected_fill: Option<Color32>,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let full_w = ui.available_width();
    let cursor = ui.available_rect_before_wrap();
    let row_rect = egui::Rect::from_min_size(cursor.min, egui::vec2(full_w, height));
    ui.advance_cursor_after_rect(row_rect);
    let resp = ui.interact(row_rect, id, sense);
    if selected || resp.hovered() {
        let visuals = ui.style().interact_selectable(&resp, selected);
        let fill = if selected {
            selected_fill.unwrap_or(visuals.weak_bg_fill)
        } else {
            visuals.weak_bg_fill
        };
        let highlight = egui::Rect::from_min_max(
            row_rect.min + egui::vec2(4.0, 1.0),
            row_rect.max - egui::vec2(4.0, 1.0),
        );
        ui.painter().rect(
            highlight,
            6.0,
            fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id.with("row-ui"))
                .max_rect(row_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        add_contents(&mut child);
    }
    resp
}

/// WCAG relative luminance for a color (sRGB linearized).
pub(crate) fn relative_luminance(c: Color32) -> f32 {
    fn channel(v: u8) -> f32 {
        let v = v as f32 / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG contrast ratio between two colors, from 1.0 to 21.0.
pub(crate) fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Flatten a translucent fill over an opaque background the way the painter
/// composites it, so contrast checks measure the color the eye sees.
pub(crate) fn flatten_over(fill: Color32, bg: Color32) -> Color32 {
    let a = fill.a() as f32 / 255.0;
    let mix = |f: u8, b: u8| (f as f32 * a + b as f32 * (1.0 - a)).round() as u8;
    Color32::from_rgb(
        mix(fill.r(), bg.r()),
        mix(fill.g(), bg.g()),
        mix(fill.b(), bg.b()),
    )
}

/// Text color that stays readable on a custom row/group highlight.
pub(crate) fn contrasting_text(bg: Color32) -> Color32 {
    let dark = Color32::from_rgb(24, 24, 28);
    let light = Color32::WHITE;
    if contrast_ratio(light, bg) >= contrast_ratio(dark, bg) {
        light
    } else {
        dark
    }
}

/// Adjust a group color for use as text on the library background. Light
/// themes darken washed-out colors; dark themes lighten them. The returned
/// color meets at least a 4.5:1 contrast ratio with `bg` when possible.
pub(crate) fn readable_group_color(color: Color32, bg: Color32) -> Color32 {
    readable_on(color, bg, 4.5)
}

/// Lifts `color` toward black or white until it meets `min` contrast on `bg`.
/// Used where a theme's own text colour is too close to its own surface.
pub(crate) fn readable_on(color: Color32, bg: Color32, min: f32) -> Color32 {
    if contrast_ratio(color, bg) >= min {
        return color;
    }
    let target = if relative_luminance(bg) < 0.4 {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        let blend = Color32::from_rgb(
            (color.r() as f32 + (target.r() as f32 - color.r() as f32) * t) as u8,
            (color.g() as f32 + (target.g() as f32 - color.g() as f32) * t) as u8,
            (color.b() as f32 + (target.b() as f32 - color.b() as f32) * t) as u8,
        );
        if contrast_ratio(blend, bg) >= min {
            return blend;
        }
    }
    target
}

/// Fill and label for a small category badge (STYLE / SPELLING / GRAMMAR):
/// a translucent tint of `raw` flattened over the card, with the label
/// lifted to at least 4.5:1 on that fill.
pub(crate) fn tinted_badge(raw: Color32, card: Color32) -> (Color32, Color32) {
    let bg = flatten_over(
        Color32::from_rgba_unmultiplied(raw.r(), raw.g(), raw.b(), 32),
        card,
    );
    (bg, readable_group_color(raw, bg))
}

/// Fill, label, and border for a Review filter chip. Inactive chips are dim
/// text on the opaque card; the active chip is accent on the soft accent
/// laid over the panel. Both labels are lifted to 4.5:1.
pub(crate) fn review_chip_colors(
    theme: ResolvedTheme,
    active: bool,
) -> (Color32, Color32, Color32) {
    if active {
        let bg = flatten_over(theme.accent_soft(), theme.bg_sheets_header());
        (
            theme.accent_soft(),
            readable_group_color(theme.accent(), bg),
            theme.accent(),
        )
    } else {
        (
            theme.card_selected(),
            readable_group_color(theme.text_dim(), theme.card_selected()),
            theme.bg_sheets_header(),
        )
    }
}

/// Plain row text that never steals presses from its [`full_width_row`]:
/// hover-only and explicitly non-selectable (selectable labels union
/// click-and-drag into their sense and would sit on top of the row).
pub(crate) fn full_width_row_label(ui: &mut egui::Ui, text: egui::RichText) {
    ui.add(
        egui::Label::new(text)
            .selectable(false)
            .sense(egui::Sense::hover()),
    );
}
