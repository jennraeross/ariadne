//! Small shared helpers: dates, persisted defaults and value sanitisers,
//! plus the screenshot determinism switch.

use crate::{SystemTime, UNIX_EPOCH};
use std::time::Duration;

/// Screenshot runs need identical pixels: animations settle instantly and the
/// caret holds still. Read once; the harness is the only thing that sets it.
pub(crate) fn screenshot_deterministic() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ARIADNE_SCREENSHOT_DETERMINISTIC").is_some())
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// civil-from-days algorithm). Used for created-date editing without
/// pulling in a calendar crate.
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`]: `(year, month, day)` for a day count.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

/// Parse a user-entered creation date as `YYYY-MM-DD`, optionally followed
/// by `HH:MM` (24-hour). Returns a UTC `SystemTime`; invalid dates (31st of
/// February, out-of-range fields) are rejected so a typo can't shift a
/// sheet into the year 30000.
pub(crate) fn parse_created_date(input: &str) -> Option<SystemTime> {
    let text = input.trim();
    let (date, time) = match text.split_once([' ', 'T']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (text, None),
    };
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.trim().parse().ok()?;
    let month: u32 = parts.next()?.trim().parse().ok()?;
    let day: u32 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Reject dates that normalize into another month (e.g. Feb 30).
    let (_, check_month, check_day) = civil_from_days(days_from_civil(year, month, day));
    if check_month != month || check_day != day {
        return None;
    }
    let (mut hour, mut minute) = (0u32, 0u32);
    if let Some(time) = time {
        let mut tparts = time.split(':');
        hour = tparts.next()?.trim().parse().ok()?;
        minute = tparts.next().unwrap_or("0").trim().parse().ok()?;
        if tparts.next().is_some() || hour > 23 || minute > 59 {
            return None;
        }
    }
    let secs = days_from_civil(year, month, day) as i128 * 86_400
        + hour as i128 * 3_600
        + minute as i128 * 60;
    if secs < 0 || secs > u64::MAX as i128 {
        return None;
    }
    UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
}

/// Format a timestamp as `YYYY-MM-DD` for the created-date editor.
pub(crate) fn format_created_date(at: SystemTime) -> String {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// RFC 3339 in UTC from a system clock, for EPUB's `dcterms:modified`.
/// Uses the same civil-date conversion as `format_created_date`, so it works
/// on wasm where `std::time::now` panics.
pub(crate) fn format_utc_timestamp(at: SystemTime) -> String {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

pub(crate) fn default_export_language() -> String {
    "en".to_string()
}

pub(crate) fn default_style_name() -> String {
    "Built-in".to_string()
}
/// Missing booleans from older saves default to visible sidebars.
pub(crate) fn default_true() -> bool {
    true
}

/// Editor text size for saves that predate the Style control.
pub(crate) fn default_editor_font_size() -> f32 {
    17.0
}

/// Interface scale for saves/window files that predate the setting.
pub(crate) fn default_ui_scale() -> f32 {
    1.0
}

/// Keep interface scaling inside usable bounds (75%–200%).
pub(crate) fn sanitize_ui_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.75, 2.0)
    } else {
        1.0
    }
}

/// Scroll multiplier for saves that predate the setting. Native egui uses
/// 40 pt per wheel line; 1.75 keeps desktop scrolling responsive.
pub(crate) fn default_scroll_speed() -> f32 {
    1.75
}

pub(crate) fn sanitize_scroll_speed(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.25, 4.0)
    } else {
        default_scroll_speed()
    }
}

/// Keep a loaded or restored font size inside sane bounds.
pub(crate) fn sanitize_editor_font_size(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(8.0, 32.0)
    } else {
        default_editor_font_size()
    }
}
