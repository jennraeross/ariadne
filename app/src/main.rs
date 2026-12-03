// Release builds on Windows are GUI-subsystem apps: no console window opens
// alongside Ariadne, and closing the app never depends on a terminal. Debug
// builds keep the console so `cargo run` and test output stay visible.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod icons;

use eframe::egui;
use egui::{Color32, FontId, RichText, ScrollArea, Vec2};
use icons as icon;
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
// std clocks panic on wasm; web_time mirrors the std API (browser clock)
// with a matching serde format.
use std::time::Duration;
// std clocks panic on wasm; web_time mirrors the std API (browser clock)
// with a matching serde format. Duration itself is platform-safe.
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(target_arch = "wasm32")]
use web_time::{Instant, SystemTime, UNIX_EPOCH};

mod archive;

mod grammar;

mod gdrive;

mod import;

mod update;

mod custom_theme;

mod model;

mod theme;

mod state;

mod editor;

mod fonts;

mod export;

mod present;

mod ui;

#[cfg(target_arch = "wasm32")]
mod web;

use editor::blocks::{Block, ExportAlign};
use export::styles::{is_reserved_style, virtual_style_css, STYLE_TEMPLATE, VIRTUAL_STYLES};
use gdrive::TokenStore as _;
use model::editor::{
    ExportFormat, FocusScope, MarkupKind, OutlineEntry, PaneFocus, PreviewCache, PreviewDoc,
    PreviewItem, ReviewFilter, Snapshot,
};
use model::library::SavedLibrary;
#[cfg(feature = "dialogs")]
use model::sheet::PendingDialog;
use model::sheet::{
    epoch_time, group_icon_glyph, new_group_id, new_sheet_id, DropZone, DroppedKind, Group,
    GroupPayload, GroupSort, GroupStyle, Section, Sheet, SidebarSelection, SmartFilter, Tombstone,
    GROUP_COLORS, GROUP_ICONS,
};
use model::templates::project_templates;
use present::{
    PresentAspect, PresentDecodedImage, PresentImageJob, PresentSlidesCache, PresentTab, Slide,
    SlideLayout, SlideScheme,
};
use state::window::WindowState;
use state::workers::{
    proof_language_label, proof_language_tag, CachedLint, FindUndo, GdriveMode, GdriveSync,
    GdriveWorker, GrammarAction, GrammarState, GrammarWorker, LintJob, LintResult, PaletteCommand,
    PendingLint, SettingsTab, SpellDialect, UpdateState, UpdateStatus, FIND_MATCH_LIMIT,
    GRAMMAR_IDLE, PROOF_LANGUAGES,
};
use theme::desktop::{desktop_theme, load_desktop_theme};
use theme::export::{
    pdf_family_for, ElStyle, EmbeddedFont, ExportTheme, PdfBlock, PdfFamily, PdfFontPlan,
    PdfFontWidths, PdfImage, PdfLine, PdfMetrics, PdfPlaced, PdfPlacedImage,
};
use theme::{AppTheme, ResolvedTheme, ThemePalette};
use ui::color::{
    contrasting_text, flatten_over, full_width_row, full_width_row_label, readable_group_color,
    review_chip_colors, tinted_badge,
};

fn load_app_icon() -> Arc<egui::IconData> {
    // Bundled 1024x1024 yarn-ball artwork (`assets/icon.png`).
    // Decoded at startup into the RGBA bytes `egui::IconData` expects for
    // the window / task-bar / alt-tab icon.
    let bytes = include_bytes!("../assets/icon.png");
    if let Ok(img) = image::load_from_memory(bytes) {
        let img = img.to_rgba8();
        let (width, height) = (img.width(), img.height());
        let rgba = img.into_raw();
        Arc::new(egui::IconData {
            rgba,
            width,
            height,
        })
    } else {
        Arc::new(egui::IconData::default())
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        main_native()
    }
    #[cfg(target_arch = "wasm32")]
    {
        main_web();
        Ok(())
    }
}

/// Browser entry point: the canvas in `index.html` hosts the app, and
/// persistence comes from `localStorage` instead of the OS app-data folder.
#[cfg(target_arch = "wasm32")]
fn main_web() {
    use wasm_bindgen::JsCast as _;
    eframe::WebLogger::init(log::LevelFilter::Debug).ok();
    let web_options = eframe::WebOptions::default();
    wasm_bindgen_futures::spawn_local(async move {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("no document");
        let canvas = document
            .get_element_by_id("ariadne_canvas")
            .expect("missing <canvas id=\"ariadne_canvas\">")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("ariadne_canvas is not a canvas");
        let runner = eframe::WebRunner::new();
        runner
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(WritingApp::new(cc, None)))),
            )
            .await
            .expect("failed to start Ariadne");
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn main_native() -> eframe::Result<()> {
    let args: Vec<String> = env::args().collect();
    let mut screenshot_path: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" {
            if i + 1 < args.len() {
                screenshot_path = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
        }
        i += 1;
    }

    let initial_window = WritingApp::load_window_state();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([700.0, 420.0])
        .with_title("Ariadne")
        .with_icon(load_app_icon());
    if let Some(ws) = initial_window {
        viewport = viewport.with_inner_size(ws.builder_size());
        if ws.maximized {
            viewport = viewport.with_maximized(true);
        } else if let Some(pos) = ws.builder_pos() {
            viewport = viewport.with_position([pos.x, pos.y]);
        }
    }
    // Docs/screenshot hook: pin the window size for a capture, since the
    // compositor otherwise decides the tile.
    if let Ok(sz) = std::env::var("ARIADNE_SCREENSHOT_SIZE") {
        if let Some((w, h)) = sz.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>()) {
                viewport = viewport
                    .with_inner_size([w, h])
                    .with_maximized(false)
                    .with_position([40.0, 40.0]);
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        // Ariadne's own `window.json` owns geometry and the interface
        // scale. eframe's parallel window-settings store would restore the
        // zoom-adjusted size first and undo the correction above.
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "Ariadne",
        options,
        Box::new(move |cc| Ok(Box::new(WritingApp::new(cc, screenshot_path.clone())))),
    )
}

/// Bytes a browser drag has finished reading. The frame never waits on a
/// file read: the read completes on the wasm task and lands here.
#[cfg(target_arch = "wasm32")]
static WEB_DROPS: std::sync::Mutex<Vec<(String, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());

#[cfg(target_arch = "wasm32")]
fn web_drops_spawn(file: egui::DroppedFileHandle, ctx: egui::Context) {
    let name = file
        .path()
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "image".to_string());
    wasm_bindgen_futures::spawn_local(async move {
        let read = file.bytes_async().await;
        if let Ok(bytes) = read {
            if let Ok(mut queue) = WEB_DROPS.lock() {
                queue.push((name, bytes));
            }
            // A repaint is what makes the next frame pick the bytes up.
            ctx.request_repaint();
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn web_drops_drain() -> Vec<(String, Vec<u8>)> {
    WEB_DROPS
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

/// Screenshot runs need identical pixels: animations settle instantly and the
/// caret holds still. Read once; the harness is the only thing that sets it.
fn screenshot_deterministic() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ARIADNE_SCREENSHOT_DETERMINISTIC").is_some())
}

/// Which sheets-panel control the pointer is over (last frame's hover).
/// Cards and header buttons read it for their hover styling; it resets
/// every frame before the panel paints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SheetHover {
    NewSheet,
    EmptyTrash,
    Card(usize),
}

/// One image attached to the library.
#[derive(Clone, Serialize, Deserialize)]
struct AttachedImage {
    /// Stable, filename-safe reference used as `attachment:<id>`.
    id: String,
    /// Original file name, for menus and export file names.
    name: String,
    /// Lowercase extension without the dot, e.g. `png`.
    ext: String,
}

/// Presentation for one library-wide keyword (by lowercased text).
#[derive(Clone, Serialize, Deserialize)]
struct KeywordStyle {
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    favorite: bool,
    /// When this style last changed, for newest-wins sync.
    #[serde(default = "epoch_time")]
    modified: SystemTime,
}

impl Default for KeywordStyle {
    fn default() -> Self {
        Self {
            color: None,
            favorite: false,
            modified: UNIX_EPOCH,
        }
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// civil-from-days algorithm). Used for created-date editing without
/// pulling in a calendar crate.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`]: `(year, month, day)` for a day count.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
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
fn parse_created_date(input: &str) -> Option<SystemTime> {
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
fn format_created_date(at: SystemTime) -> String {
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
fn format_utc_timestamp(at: SystemTime) -> String {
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

fn default_export_language() -> String {
    "en".to_string()
}

fn default_style_name() -> String {
    "Built-in".to_string()
}
/// Missing booleans from older saves default to visible sidebars.
fn default_true() -> bool {
    true
}

/// Editor text size for saves that predate the Style control.
fn default_editor_font_size() -> f32 {
    17.0
}

/// Interface scale for saves/window files that predate the setting.
fn default_ui_scale() -> f32 {
    1.0
}

/// Keep interface scaling inside usable bounds (75%–200%).
fn sanitize_ui_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.75, 2.0)
    } else {
        1.0
    }
}

/// Scroll multiplier for saves that predate the setting. Native egui uses
/// 40 pt per wheel line; 1.75 keeps desktop scrolling responsive.
fn default_scroll_speed() -> f32 {
    1.75
}

fn sanitize_scroll_speed(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.25, 4.0)
    } else {
        default_scroll_speed()
    }
}

/// Keep a loaded or restored font size inside sane bounds.
fn sanitize_editor_font_size(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(8.0, 32.0)
    } else {
        default_editor_font_size()
    }
}

/// An in-app style editing session (not persisted).
struct StyleEditState {
    /// File name without extension. Empty for a brand-new style.
    name: String,
    /// Full CSS text being edited.
    content: String,
    /// True when saving must pick an unused file name.
    is_new: bool,
}

/// An in-app theme editing session. The draft keys live here and are
/// mirrored into `theme_draft` for live preview; saving persists.
struct ThemeEditorState {
    /// Edited theme id, or `None` for a brand-new theme.
    id: Option<String>,
    /// Draft display name.
    name: String,
    /// Draft key colors (live-previewed).
    keys: custom_theme::CustomKeys,
}

/// Last-written state of one iCloud/Drive mirror file, so unchanged saves
/// can skip re-reading it. Keyed by the destination path.
struct MirrorFileState {
    // File metadata uses std's clock even on wasm (our `SystemTime` alias
    // is web_time there, which is a different type).
    mtime: Option<std::time::SystemTime>,
    len: u64,
    hash: u64,
}

/// Last-copied state of one mirrored attachment. Both source and
/// destination metadata are compared, so a changed file is re-copied.
struct MirrorAssetState {
    src_mtime: Option<std::time::SystemTime>,
    src_len: u64,
    dst_mtime: Option<std::time::SystemTime>,
    dst_len: u64,
}

/// Irreversible action waiting for the confirmation modal.
enum ConfirmDelete {
    /// Permanently delete one sheet, identified by UUID so list shifts
    /// while the modal is open cannot target the wrong sheet.
    SheetForever(String),
    EmptyTrash,
}

struct WritingApp {
    groups: Vec<Group>,
    sheets: Vec<Sheet>,
    selection: SidebarSelection,
    selected_sheet: usize,
    /// Multi-selection for the middle panel / editor / export. `selected_sheet`
    /// stays the focused (primary) sheet so old save files keep working.
    selected_sheets: Vec<usize>,
    /// Sheet UUIDs visited before/after the current one, for Back/Forward.
    /// Session-only: resolved by UUID so reorders and merges cannot misjump.
    nav_back: Vec<String>,
    nav_forward: Vec<String>,
    /// Whether material sheets are grouped in their own section of the
    /// sheets list (persisted). On unless turned off.
    group_material: bool,
    /// Raw user-supplied CSS restyling exports. Empty = built-in style.
    export_css: String,
    /// Display name of the loaded style (file name or "Built-in").
    export_css_name: String,
    /// Author and language written into exported metadata, and an optional
    /// attachment id used as the EPUB cover.
    export_author: String,
    export_language: String,
    export_cover: Option<String>,
    /// Render straight quotes as typographic ones in exports (the sheet
    /// itself is never rewritten).
    smart_quotes: bool,
    /// Whether the style guide sheet has been added, so existing libraries
    /// get it exactly once and deleting it is respected.
    style_guide_added: bool,
    /// Whether the presentation demo sheet has been added, so existing
    /// libraries get it exactly once and deleting it is respected.
    present_demo_added: bool,
    /// Guide content revision (2 documents `font-family`).
    style_guide_version: u32,
    /// User-attached font files (absolute paths), matched by family name
    /// ahead of system fonts. Bytes are read at export time, never stored.
    attached_fonts: Vec<String>,
    /// Image registry. The files live in the assets folder; sheets refer to
    /// them as `![alt](attachment:<id>)`.
    attached_images: Vec<AttachedImage>,
    /// Lazily built system font index. Skipped when it would be empty.
    font_db: Option<fontdb::Database>,
    /// GPU textures for previewed images, keyed by content hash.
    image_textures: std::collections::HashMap<String, egui::TextureHandle>,
    /// Open in-app style editor, if any.
    style_editor: Option<StyleEditState>,
    /// Format preselected in the export popover.
    export_format: ExportFormat,
    /// Editor text size in points. Adjustable from Settings.
    editor_font_size: f32,
    /// Interface scale (zoom factor) for this display. Persisted with the
    /// window geometry so different screens can use different scales.
    ui_scale: f32,
    /// Last scale applied to egui, so setting it does not fight in-session
    /// Ctrl+Plus/Minus zoom. Session-only.
    applied_ui_scale: f32,
    /// Multiplier applied to smooth wheel/trackpad scrolling.
    scroll_speed: f32,
    /// Inner window size in points from the current frame. Wayland gives
    /// clients no window position, so egui's `viewport().inner_rect` is
    /// absent there; this is the fallback size used to persist geometry
    /// and preferences. Session-only.
    last_viewport_size: Vec2,
    /// Typewriter scrolling: keep the caret line centered. Remembered.
    typewriter: bool,
    /// Focus mode: dim paragraphs outside the caret's. Remembered.
    focus_mode: bool,
    /// Region focus mode keeps bright (paragraph, line, or sentence).
    focus_scope: FocusScope,
    /// Zen mode: hide all chrome (headerbar, sidebars, status bar) and
    /// show only the editor. Session-only: always starts off, never
    /// persisted, so a restart can never trap the app chromeless.
    zen_mode: bool,
    /// Whether the library sidebar is shown. Remembered across runs;
    /// toggled from the headerbar or with a two-finger swipe.
    library_visible: bool,
    /// Whether the sheets sidebar is shown. Remembered across runs;
    /// the swipe gesture opens this one first and closes it last.
    sheets_visible: bool,
    /// Target word count for the writing-goal sidebar. `0` = no goal set.
    /// Remembered across runs.
    word_goal: u32,
    /// Daily word target. `0` = no daily goal. Remembered across runs.
    daily_goal: u32,
    /// Optional project deadline (UTC date). Remembered across runs.
    deadline: Option<SystemTime>,
    /// Total word target for the deadline. `0` = not set.
    deadline_target: u32,
    /// Positive words added per day (`YYYY-MM-DD` UTC). Persisted and
    /// included in project archives; the chart and daily goal read it.
    daily_words: std::collections::HashMap<String, u64>,
    /// Library word count at the last metric tick, for turning edits into
    /// a daily words-written delta. Session-only.
    last_counted_words: Option<u64>,
    /// `ctx.time()` of the last metric tick (throttles the full recount).
    last_metrics_tick: f64,
    /// `ctx.time()` of the last daily-store save (throttles disk writes).
    last_metrics_save: f64,
    /// Whether the writing-goal sidebar is shown. Session-only: always
    /// starts collapsed and is never persisted.
    goals_visible: bool,
    /// Sheets-panel hover target from the previous frame (cards and header
    /// buttons brighten on hover). Session-only, reset every frame before
    /// the panel paints.
    sheets_hover: Option<SheetHover>,
    /// Creation timestamps keyed by sheet UUID. Missing entries fall back
    /// to `modified` (older saves never recorded a creation date).
    created_dates: std::collections::HashMap<String, SystemTime>,
    /// Per-group icon, color and sheet ordering keyed by group UUID.
    group_styles: std::collections::HashMap<String, GroupStyle>,
    /// Library-wide keyword colors and favorites keyed by lowercased text.
    keyword_styles: std::collections::HashMap<String, KeywordStyle>,
    /// Whether the keyword manager window is open. Session-only.
    keywords_open: bool,
    /// Pane owning arrow-key navigation (library, sheets, or editor).
    /// Session-only; the focused text editor always takes precedence.
    pane_focus: PaneFocus,
    /// Whether the starter-project template picker is open. Session-only.
    templates_open: bool,
    /// Whether the two-editor split view is open. Session-only.
    split_open: bool,
    /// Side-by-side (true) or stacked (false) split layout.
    split_side_by_side: bool,
    /// Sheet shown in the secondary pane. Session-only.
    split_sheet: Option<usize>,
    /// Open table editor, if any. Session-only.
    table_editor: Option<TableEditorState>,
    /// Focused review state: dims the text, hides the library pane, and
    /// opens the Review tab. Session-only (never persisted); the previous
    /// pane/mode state is restored when it is turned off.
    revision_mode: bool,
    /// Saved UI state to restore when revision mode ends:
    /// (library_visible, sheets_visible, focus_mode, goals, style, history).
    revision_prev: Option<(bool, bool, bool, bool, bool, bool)>,
    /// App chrome color scheme. Remembered across runs.
    app_theme: AppTheme,
    /// Effectively active chrome (built-in or custom), recomputed every
    /// frame. Paint code reads this; the setting above stays untouched.
    theme: ResolvedTheme,
    /// User-built themes, persisted per-machine in `themes.json`.
    custom_themes: Vec<custom_theme::CustomTheme>,
    /// Active custom theme id, if any. `None` = the built-in `app_theme`.
    active_custom: Option<String>,
    /// Live preview keys while the theme editor is open. Session-only.
    theme_draft: Option<custom_theme::CustomKeys>,
    /// Open theme editor state, if any. Session-only.
    theme_editor: Option<ThemeEditorState>,
    /// Editor font family (a system font name). `None` = built-in font.
    /// Remembered across runs.
    editor_font_family: Option<String>,
    /// Explicit iCloud store directory override (Settings → Move). Mirrors
    /// the persisted anchor in the local library file. `None` = automatic.
    icloud_dir: Option<String>,
    /// Which family is currently loaded into egui, if any. Session-only:
    /// reloaded from `editor_font_family` after restarts.
    loaded_editor_font: Option<String>,
    /// Preview families already queued for loading (binding applies the
    /// next pass; see `preview_font`). Session-only.
    preview_fonts_queued: std::collections::HashSet<String>,
    /// Whether the settings window is open. Session-only.
    settings_open: bool,
    /// Selected tab in the settings window. Session-only.
    settings_tab: SettingsTab,
    /// Uncommitted word-goal text typed in the goals sidebar. Committed
    /// with Set/Enter so typing never fights live updates. Session-only.
    goal_draft: String,
    /// Whether the outline popup is open. Session-only.
    outline_open: bool,
    /// Two-finger swipe accumulator (device px) for sidebar control.
    swipe_accum_x: f32,
    swipe_accum_y: f32,
    /// `ctx.time()` until which swipe input is swallowed (post-fire momentum).
    swipe_cooldown_until: f64,
    /// Whether the export popover is open.
    show_export_popover: bool,
    /// Whether the sheet search popup is open. Session-only.
    search_open: bool,
    /// Current search text; while non-empty the sheets panel shows only
    /// matches. Session-only: cleared when the popup closes.
    search_query: String,
    /// Highlighted search result for arrow-key navigation. Session-only:
    /// reset whenever the query changes.
    search_cursor: usize,
    /// In-document find bar: open state, query, case toggle, current hit,
    /// and highlight ranges for the selected sheet. Session-only.
    find_open: bool,
    find_query: String,
    /// Replacement text for the find bar's Replace actions. Session-only.
    find_replace: String,
    /// One-step undo for find-bar replaces: the sheet plus its content
    /// before and after. Applies only if the sheet is otherwise untouched.
    /// Session-only, cleared on close.
    find_undo: Option<FindUndo>,
    find_case: bool,
    /// Whole-word matching in the find bar (session).
    find_whole_word: bool,
    /// Treat the find text as a regular expression (session).
    find_regex: bool,
    /// Search every sheet instead of the open one (session).
    find_all_sheets: bool,
    /// The replace row is open (session).
    find_replace_open: bool,
    /// Matches across sheets for the all-sheets scope: (sheet, start, end).
    find_global: Vec<(usize, usize, usize)>,
    /// Position in `find_global`.
    find_global_index: usize,
    find_index: usize,
    find_matches: Vec<(usize, usize)>,
    find_scroll: bool,
    /// Typewriter scrolling + focus mode (Settings → Editor). Remembered.
    /// Last centered (sheet, galley row), so scrolling only recenters on
    /// caret moves and never fights the mouse wheel. Session-only.
    typewriter_last: Option<(usize, usize)>,
    /// Request keyboard focus in the search field on the next frame.
    search_focus: bool,
    /// Whether the history popup is open. Session-only.
    history_open: bool,
    /// Group being renamed inline in the library list, if any.
    /// Stored by UUID so list reorders can't desync it. Session-only:
    /// cancelled on selection change, never persisted.
    group_rename: Option<String>,
    /// Editable draft of the renamed group's title.
    group_rename_draft: String,
    /// Request keyboard focus (plus select-all) in the rename field once.
    group_rename_focus: bool,
    /// Saved versions of sheet contents, keyed by sheet index. Bounded per
    /// sheet; persisted to a sidecar file next to the library.
    history: std::collections::HashMap<usize, Vec<Snapshot>>,
    /// Whether the live export preview window (separate OS window) is open.
    /// Session-only: never persisted, never screenshotted.
    preview_window_open: bool,
    /// Set once per opening so the window is placed beside the main one
    /// without being repositioned every frame.
    preview_window_placed: bool,
    /// Whether the presentation audience window (separate OS window) is
    /// open. Session-only: the main window becomes the presenter console
    /// while this is open.
    present_window_open: bool,
    /// Set once per opening so the audience window is placed beside the
    /// main one without being repositioned every frame.
    present_window_placed: bool,
    /// Sheet under presentation (`sheets` index at open time). `None` when
    /// the sheet list is empty.
    present_sheet: Option<usize>,
    /// Current slide index within the live slide list.
    present_index: usize,
    /// Whether speaker notes show in the presenter console. Session-only.
    present_notes_visible: bool,
    /// `ctx.input(|i| i.time)` snapshot when the current presentation
    /// started, for the elapsed timer. Session-only.
    present_started_at: Option<f64>,
    /// Clock paused and when; the elapsed time excludes the paused spans.
    present_paused: bool,
    present_paused_at: Option<f64>,
    present_paused_total: f64,
    /// Audience window blacked out (B). Session-only.
    present_black: bool,
    /// Export toggle: emit the handout article (one section per slide with
    /// speaker notes as body text) instead of the plain export.
    /// Session-only.
    handout_notes: bool,
    /// Custom slide background colors as `#rrggbb`. Slides rotate through
    /// them; empty means the app theme. Remembered across runs.
    present_colors: Vec<String>,
    /// Legacy single slide font (replaced by header/body). Kept for
    /// migration; new saves leave it as `None`.
    present_font_family: Option<String>,
    /// Custom slide header font family (a system font name). `None` = built-in.
    /// Remembered across runs.
    present_header_font: Option<String>,
    /// Custom slide body font family (a system font name). `None` = built-in.
    /// Remembered across runs.
    present_body_font: Option<String>,
    /// Slide aspect ratio for presenter exports. Remembered across runs.
    present_aspect: PresentAspect,
    /// Selected tab in the presenter console. Session-only.
    present_tab: PresentTab,
    /// Draft Coolors palette link typed in the Style tab. Session-only:
    /// never persisted; cleared after a successful import.
    coolors_draft: String,
    /// Laid-out live preview, rebuilt when the inputs change.
    preview_cache: PreviewCache,
    /// Cached presenter deck (parsed slides + layouts). Session-only.
    present_slides_cache: Option<PresentSlidesCache>,
    /// Sorted system font families, cached after first load. Session-only.
    cached_font_families: Option<Vec<String>>,
    /// Background system-font scan receiver. Session-only.
    font_db_rx: Option<std::sync::mpsc::Receiver<fontdb::Database>>,
    /// Finished presenter export bytes from the worker thread. Session-only.
    present_export_rx: Option<std::sync::mpsc::Receiver<PresentExportResult>>,
    /// Save metadata while the worker thread renders. Session-only.
    present_export_pending: Option<PresentExportPending>,
    /// Finished document-export bytes from the worker thread. Session-only.
    export_rx: Option<std::sync::mpsc::Receiver<ExportWorkerResult>>,
    /// Where the finished document export should go. Session-only.
    export_pending: Option<ExportPending>,
    /// Image decodes allowed this frame (budget spreads work). Session-only.
    image_decodes_this_frame: usize,
    /// Background presenter-image decode worker. Session-only.
    present_image_tx: Option<std::sync::mpsc::Sender<PresentImageJob>>,
    /// Finished background decodes, uploaded on the UI thread. Session-only.
    present_image_rx: Option<std::sync::mpsc::Receiver<PresentDecodedImage>>,
    /// Image `src`s with a decode in flight (never double-queue). Session-only.
    present_image_pending: std::collections::HashSet<String>,
    /// Image `src`s proven missing/undecodable (permanent placeholder,
    /// never requeued). Session-only.
    present_image_failed: std::collections::HashSet<String>,
    /// Frames since presenter mode opened. Images are not even queued until
    /// the shell has painted (~2 frames), so the console + audience window
    /// appear instantly with placeholders and images pop in after.
    /// Session-only.
    present_open_ticks: usize,
    /// Resolved image bytes cache (`src` -> bytes + kind). Session-only.
    image_bytes_cache:
        std::cell::RefCell<std::collections::HashMap<String, Option<(Vec<u8>, String)>>>,
    /// Decoded image dimensions cache (`src` -> w/h). Session-only.
    image_dims_cache: std::cell::RefCell<std::collections::HashMap<String, Option<(u32, u32)>>>,
    /// Last local-save failure, if any. Drives the status bar and retry.
    /// Session-only: cleared by the next successful write.
    save_error: Option<String>,
    /// An autosave is scheduled but not written yet. Session-only.
    save_pending: bool,
    /// When the deferred autosave becomes due. Session-only.
    save_due: Option<Instant>,
    /// Earliest time to retry after a failed save. Session-only.
    save_retry_at: Option<Instant>,
    /// Mirror files last written, so an unchanged save only stats them
    /// instead of re-reading every `.md`. Session-only.
    mirror_files: std::collections::HashMap<PathBuf, MirrorFileState>,
    /// Mirror attachments last copied, keyed by destination path.
    mirror_assets: std::collections::HashMap<PathBuf, MirrorAssetState>,
    /// Pending irreversible action awaiting confirmation. Session-only.
    confirm_delete: Option<ConfirmDelete>,
    /// Per-sheet metrics (words, chars) keyed by UUID. Session-only.
    metrics_cache:
        std::cell::RefCell<std::collections::HashMap<String, (SystemTime, usize, usize)>>,
    /// Per-sheet card title + preview keyed by UUID. Session-only.
    card_cache:
        std::cell::RefCell<std::collections::HashMap<String, (SystemTime, Arc<(String, String)>)>>,
    /// Per-sheet lowercased body, for search without re-lowercasing every
    /// frame. Session-only.
    lower_cache: std::cell::RefCell<std::collections::HashMap<String, (SystemTime, Arc<String>)>>,
    /// Per-sheet parsed internal links keyed by UUID. Session-only.
    links_cache: std::cell::RefCell<
        std::collections::HashMap<String, (SystemTime, Arc<Vec<(String, String)>>)>,
    >,
    /// Dashboard backlink scan for one target sheet, keyed by a library
    /// stamp and target UUID. Session-only.
    backlinks_cache: std::cell::RefCell<Option<(u64, String, Arc<Vec<(String, String)>>)>>,
    status: String,
    screenshot_path: Option<PathBuf>,
    frame_count: u32,
    screenshot_requested: bool,
    caret_blink_start: f64,
    caret_key: (usize, usize),
    /// Pending autoscroll target for each sidebar list, applied to the
    /// ScrollArea on the next frame (`State` has no public setter in 0.37).
    group_scroll_next: Option<f32>,
    sheet_scroll_next: Option<f32>,
    /// Native pickers that never block the frame: requests are queued and
    /// answers arrive through `take_answers` (craft-dialogs).
    #[cfg(feature = "dialogs")]
    dialogs: craft_dialogs::Dialogs<PendingDialog>,
    /// Deleted sheet/group UUIDs with their sections. Saved split by
    /// section into each store file. Session-persisted via save/load.
    tombstones: Vec<Tombstone>,
    /// Last seen content hash per store ("local", "icloud"). Detects
    /// external changes (another device) before each save so merges run
    /// instead of blind overwrites. Session-only.
    sync_hashes: std::collections::HashMap<String, u64>,
    /// `ctx.time()` of the last background sync check. Session-only.
    last_sync_check: f64,
    /// Whether the sync-conflict review popup is open. Session-only.
    show_conflicts: bool,
    /// Google Drive sync session. Session-only: tokens stay in the keychain.
    gdrive: GdriveSync,
    /// In-app update check state. Prefs persist in `update.json`; the
    /// check result itself is session-only.
    update_state: UpdateState,
    /// Grammar state: checker, per-sheet lint cache, ignores. The
    /// dictionary words themselves live here too (persisted + synced).
    grammar: GrammarState,
    /// Last persisted main-window geometry. Session-only: seeded from
    /// `window.json` at startup, updated as the window moves/resizes.
    last_window_state: Option<WindowState>,
    /// `ctx.time()` of the last window-geometry write. Throttles drags.
    last_window_save: f64,
    /// `ctx.time()` of the first window-geometry observation. Disk writes
    /// are skipped for ~1s after startup so transient first frames can
    /// never clobber a good `window.json`.
    window_t0: Option<f64>,
}

/// Owned inputs for a presenter PDF/PPTX render. Everything the worker
/// thread needs; all `Send`, no egui handles.
#[derive(Clone)]
struct PresentExportSnapshot {
    content: String,
    aspect: PresentAspect,
    header_family: Option<String>,
    body_family: Option<String>,
    present_colors: Vec<String>,
    theme_bg: Color32,
    theme_bright: Color32,
    theme_main: Color32,
    theme_dim: Color32,
    attached_images: Vec<AttachedImage>,
    attached_fonts: Vec<String>,
    icloud_dir: Option<String>,
}

/// Finished presenter bytes from the worker thread.
struct PresentExportResult {
    pptx: bool,
    bytes: Vec<u8>,
    warnings: Vec<String>,
    filename: String,
}

/// Finished document-export bytes from the worker thread.
struct ExportWorkerResult {
    bytes: Vec<u8>,
    warnings: Vec<String>,
}

/// What to do with a finished document export.
struct ExportPending {
    filename: String,
    fmt: ExportFormat,
    /// Open with the default app instead of asking where to save.
    open_with_app: bool,
}

/// Pending save metadata while the worker thread renders.
struct PresentExportPending {
    pptx: bool,
    filename: String,
    label: String,
}

/// One resolved export image.
struct ExportImage {
    name: String,
    bytes: Vec<u8>,
    mime: &'static str,
    data_uri: String,
}

/// Deduped image files collected during one export.
#[derive(Default)]
struct ImageStore {
    items: Vec<ExportImage>,
    by_src: std::collections::HashMap<String, usize>,
}

impl ImageStore {
    fn mime_for(ext: &str) -> &'static str {
        match ext {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            _ => "application/octet-stream",
        }
    }

    /// Add image bytes, returning the item index. The same `src` twice
    /// reuses one entry, so repeated images are stored once.
    fn add(&mut self, src: &str, bytes: Vec<u8>, ext: &str) -> usize {
        if let Some(&i) = self.by_src.get(src) {
            return i;
        }
        let mime = Self::mime_for(ext);
        use base64::Engine as _;
        let data_uri = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let i = self.items.len();
        self.items.push(ExportImage {
            name: format!("img{i}.{ext}"),
            bytes,
            mime,
            data_uri,
        });
        self.by_src.insert(src.to_string(), i);
        i
    }
}

struct Span {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    href: Option<String>,
}

/// Open table-editing session: a grid of cell text, edited in a modal and
/// written back as Markdown. `replace` holds char offsets of the table
/// under the caret; `insert_at` is used for a new table.
struct TableEditorState {
    sheet: usize,
    replace: Option<(usize, usize)>,
    insert_at: usize,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    aligns: Vec<ExportAlign>,
}

/// What a merge changed. Drives status notes, mirror refreshes, and
/// whether a fresh load must immediately save the converged state.
#[derive(Default)]
struct MergeReport {
    adopted_sheets: usize,
    adopted_groups: usize,
    conflict_copies: usize,
    updated_in_place: usize,
    dropped_tombstoned: usize,
}

impl MergeReport {
    fn changed(&self) -> bool {
        self.adopted_sheets > 0
            || self.adopted_groups > 0
            || self.conflict_copies > 0
            || self.updated_in_place > 0
            || self.dropped_tombstoned > 0
    }

    fn absorb(&mut self, other: MergeReport) {
        self.adopted_sheets += other.adopted_sheets;
        self.adopted_groups += other.adopted_groups;
        self.conflict_copies += other.conflict_copies;
        self.updated_in_place += other.updated_in_place;
        self.dropped_tombstoned += other.dropped_tombstoned;
    }
}

impl WritingApp {
    fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
        load_desktop_theme();
        #[cfg(feature = "dialogs")]
        let dialogs = {
            let ctx = cc.egui_ctx.clone();
            craft_dialogs::Dialogs::new(craft_dialogs::Wake::new(move || ctx.request_repaint()))
        };
        let mut fonts = egui::FontDefinitions::default();
        icons::add_to_fonts(&mut fonts);
        cc.egui_ctx.set_fonts(fonts);
        // A missing glyph must draw tofu, never take the app down.
        cc.egui_ctx
            .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
        if screenshot_deterministic() {
            cc.egui_ctx
                .all_styles_mut(|style| style.animation_time = 0.0);
        }
        // Staggered sample dates so Last 7 Days filters meaningfully.
        let now = SystemTime::now();
        let day = Duration::from_secs(24 * 60 * 60);
        let mut app = Self {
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
                    name: "Drafts".to_string(),
                    section: Section::Documents,
                    expanded: false,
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
                    section: Section::Documents,
                    id: new_sheet_id(),
                    conflict_of: None,
                    content: "# Welcome\n\nThis is a pure Rust, cross-platform writing workspace.\n\n## What you can do\n- Browse groups and sheets in the sidebar\n- Write and edit Markdown text\n- Add a new sheet\n- See word and character counts\n- Drag and drop images to attach them\n\n*This is a starter version built in clean room with placeholder sample content.*\n"
                        .to_string(),
                    group: Some(0),
                    trashed: false,
                    modified: now.checked_sub(day).unwrap_or(now),

                    material: false,

                    favorite: false,
                    keywords: Vec::new(),},
                Sheet {
                    section: Section::Documents,
                    id: new_sheet_id(),
                    conflict_of: None,
                    content: "## Ideas\n\n- Draft chapters\n- Collect notes\n- Revise with focus\n\n> A calm place to write.\n"
                        .to_string(),
                    group: Some(0),
                    trashed: false,
                    modified: now.checked_sub(day * 3).unwrap_or(now),

                    material: false,

                    favorite: false,
                    keywords: Vec::new(),},
                Sheet {
                    section: Section::Documents,
                    id: new_sheet_id(),
                    conflict_of: None,
                    content: "- [ ] Outline the next section\n- [ ] Edit for clarity\n- [x] Open the writing workspace\n".to_string(),
                    group: Some(1),
                    trashed: false,
                    modified: now.checked_sub(day * 10).unwrap_or(now),

                    material: false,

                    favorite: false,
                    keywords: Vec::new(),},
                Self::export_style_guide_sheet(Some(0)),
                Self::present_demo_sheet(Some(0)),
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
            export_cover: None,            smart_quotes: false,
            style_guide_added: true,
            style_guide_version: 15,
            present_demo_added: true,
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
            last_viewport_size: Vec2::ZERO,
            library_visible: true,
            sheets_visible: true,
            word_goal: 0,
            daily_goal: 0,
            deadline: None,
            deadline_target: 0,
            daily_words: std::collections::HashMap::new(),
            app_theme: AppTheme::default(),
            editor_font_family: None,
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
            // Docs hook: set ARIADNE_SCREENSHOT_POPOVER=1 to open the
            // export popover from the first frame for screenshots.
            show_export_popover: std::env::var("ARIADNE_SCREENSHOT_POPOVER").is_ok(),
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
            present_colors: Vec::new(),
            present_font_family: None,
            present_header_font: None,
            present_body_font: None,
            present_aspect: PresentAspect::default(),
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
            confirm_delete: None,
            metrics_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            card_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            lower_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            links_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            backlinks_cache: std::cell::RefCell::new(None),
            status: "Ready".to_string(),
            screenshot_path,
            frame_count: 0,
            screenshot_requested: false,
            caret_blink_start: 0.0,
            caret_key: (usize::MAX, usize::MAX),
            group_scroll_next: None,
            sheet_scroll_next: None,
            #[cfg(feature = "dialogs")]
            dialogs,
            tombstones: Vec::new(),
            sync_hashes: std::collections::HashMap::new(),
            last_sync_check: 0.0,
            show_conflicts: false,
            gdrive: GdriveSync::default(),
            update_state: UpdateState {
                prefs: update::load_prefs(Self::library_dir()),
                ..Default::default()
            },
            grammar: GrammarState::default(),
            icloud_dir: None,
            last_window_state: Self::load_window_state(),
            last_window_save: 0.0,
            window_t0: None,
            custom_themes: Vec::new(),
            active_custom: None,
            theme_draft: None,
            theme_editor: None,
            theme: ResolvedTheme::default(),
        };
        if let Some(window) = app.last_window_state {
            app.ui_scale = sanitize_ui_scale(window.ui_scale);
            app.scroll_speed = sanitize_scroll_speed(window.scroll_speed);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(text) = crate::web::load_text(crate::web::UI_SCALE_KEY) {
            if let Ok(scale) = text.parse::<f32>() {
                app.ui_scale = sanitize_ui_scale(scale);
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(text) = crate::web::load_text(crate::web::SCROLL_SPEED_KEY) {
            if let Ok(speed) = text.parse::<f32>() {
                app.scroll_speed = sanitize_scroll_speed(speed);
            }
        }
        // Browser build: hydrate the in-memory image and style stores from
        // localStorage before anything resolves them.
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::images_hydrate();
            crate::web::styles_hydrate();
        }
        // Custom themes live in a per-machine sidecar file.
        {
            let (themes, active) = custom_theme::load_all(Self::library_dir());
            app.custom_themes = themes;
            app.active_custom = active;
            app.refresh_theme();
        }
        // Checking is on for fresh installs; a saved preference (if any)
        // overrides below.
        app.grammar.enabled = true;
        let mut dirty_after_load = false;
        if let Some(saved) = Self::load_library() {
            app.groups = saved.groups;
            app.sheets = saved.sheets;
            app.selection = saved.selection;
            app.selected_sheet = saved.selected_sheet;
            app.selected_sheets = saved.selected_sheets;
            app.group_material = saved.group_material;
            app.export_css = saved.export_css;
            app.export_css_name = saved.export_css_name;
            app.export_author = saved.export_author;
            app.export_language = saved.export_language;
            app.export_cover = saved.export_cover;
            app.smart_quotes = saved.smart_quotes;
            app.style_guide_added = saved.style_guide_added;
            app.style_guide_version = saved.style_guide_version;
            app.present_demo_added = saved.present_demo_added;
            app.attached_fonts = saved.attached_fonts;
            app.attached_images = saved.attached_images;
            app.export_format = saved.export_format;
            app.editor_font_size = sanitize_editor_font_size(saved.editor_font_size);
            // Pre-split saves only have the single legacy flag, which
            // applies to both sidebars.
            app.library_visible = saved.library_visible.unwrap_or(saved.sidebars_visible);
            app.sheets_visible = saved.sheets_visible.unwrap_or(saved.sidebars_visible);
            app.word_goal = saved.word_goal;
            app.daily_goal = saved.daily_goal;
            app.deadline = saved.deadline;
            app.deadline_target = saved.deadline_target;
            app.daily_words = saved.daily_words;
            app.app_theme = saved.app_theme;
            app.editor_font_family = saved.editor_font_family;
            app.present_colors = saved.present_colors;
            app.present_font_family = saved.present_font_family.clone();
            app.present_header_font = saved.present_header_font;
            app.present_body_font = saved.present_body_font;
            app.present_aspect = saved.present_aspect;
            // Migrate the legacy single slide font: older saves set it for
            // both header and body when the split fields are still empty.
            if app.present_header_font.is_none() && app.present_body_font.is_none() {
                if let Some(legacy) = saved.present_font_family {
                    app.present_header_font = Some(legacy.clone());
                    app.present_body_font = Some(legacy);
                }
            }
            app.tombstones = saved.tombstones;
            app.icloud_dir = saved.icloud_dir;
            app.created_dates = saved.created_dates;
            app.group_styles = saved.group_styles;
            app.keyword_styles = saved.keyword_styles;
            app.grammar.enabled = saved.grammar_enabled;
            app.grammar.dialect = saved.spell_dialect;
            app.grammar.language = saved.proof_language;
            app.typewriter = saved.typewriter;
            app.focus_mode = saved.focus_mode;
            app.focus_scope = saved.focus_scope;
            app.grammar.style_visible = saved.style_visible;
            app.grammar.dict_adds = saved.dictionary_adds.into_iter().collect();
            app.grammar.dict_removes = saved.dictionary_removes.into_iter().collect();
            // A load that merged remote changes converges the stores below.
            dirty_after_load = saved.dirty;
            // The goals sidebar is session-only: it always starts collapsed.
            // Sanitize references that may no longer line up.
            for sheet in app.sheets.iter_mut() {
                if let Some(g) = sheet.group {
                    if g >= app.groups.len() {
                        sheet.group = None;
                    }
                }
            }
            let groups_len = app.groups.len();
            let sheets_len = app.sheets.len();
            app.selection = match app.selection {
                SidebarSelection::Group(g) if g < groups_len => SidebarSelection::Group(g),
                SidebarSelection::Sheet(s) if s < sheets_len => {
                    let group = app.sheets[s].group;
                    if app.sheets[s].trashed {
                        group
                            .filter(|g| *g < groups_len)
                            .map(SidebarSelection::Group)
                            .unwrap_or(SidebarSelection::Filter(SmartFilter::All))
                    } else {
                        SidebarSelection::Sheet(s)
                    }
                }
                SidebarSelection::Filter(f) => SidebarSelection::Filter(f),
                _ => SidebarSelection::Filter(SmartFilter::All),
            };
            if app.selected_sheet >= sheets_len {
                app.selected_sheet = 0;
            }
            // Old save files predate multi-select: fall back to the focused sheet.
            app.selected_sheets.retain(|i| *i < sheets_len);
            if app.selected_sheets.is_empty() && !app.sheets.is_empty() {
                app.selected_sheets = vec![app.selected_sheet.min(sheets_len - 1)];
            }
            // Libraries saved before the style guide get it appended once.
            let guide_added = app.ensure_style_guide();
            // Libraries saved before the presentation demo get it appended
            // once; deleting it afterwards is respected.
            let demo_added = app.ensure_present_demo();
            // Older guides get their known lines refreshed in place.
            let guide_refreshed = app.ensure_style_guide_v2()
                | app.ensure_style_guide_v3()
                | app.ensure_style_guide_v4()
                | app.ensure_style_guide_v5()
                | app.ensure_style_guide_v6()
                | app.ensure_style_guide_v7()
                | app.ensure_style_guide_v8()
                | app.ensure_style_guide_v9()
                | app.ensure_style_guide_v10()
                | app.ensure_style_guide_v11()
                | app.ensure_style_guide_v12()
                | app.ensure_style_guide_v13()
                | app.ensure_style_guide_v14()
                | app.ensure_style_guide_v15();
            app.ensure_visible_selection();
            if app.sheets.is_empty() {
                app.selected_sheet = 0;
            }
            if guide_added || demo_added || guide_refreshed {
                app.save_library();
            }
            app.status = "Library restored".to_string();
        } else {
            // First run: persist the starter library right away.
            app.save_library();
            #[cfg(target_arch = "wasm32")]
            if crate::web::load_text(crate::web::LIBRARY_BACKUP_KEY).is_some() {
                app.status = "Could not read the saved library; a recovery copy is available \
                             from the command palette"
                    .to_string();
            }
        }
        // Baseline content hashes so the next save can tell external edits
        // (another device) apart from our own writes.
        if let Some(path) = Self::library_path() {
            if let Ok(bytes) = std::fs::read(&path) {
                app.sync_hashes
                    .insert("local".to_string(), Self::hash_bytes(&bytes));
            }
        }
        if let Some(ipath) = Self::icloud_library_path(app.icloud_dir.as_deref()) {
            if let Ok(bytes) = std::fs::read(&ipath) {
                app.sync_hashes
                    .insert("icloud".to_string(), Self::hash_bytes(&bytes));
            }
        }
        // A load that merged remote changes converges the stores at once.
        if dirty_after_load {
            app.save_library();
        }
        app.load_history();
        // Screenshot docs hooks (all session-only, never persisted).
        // Each is independent so one `--screenshot` run captures one view.
        if let Ok(tab) = std::env::var("ARIADNE_SCREENSHOT_SETTINGS") {
            app.settings_open = true;
            let t = tab.to_lowercase();
            app.settings_tab = if t.contains("editor") {
                SettingsTab::Editor
            } else if t.contains("check") {
                SettingsTab::Checking
            } else if t.contains("sync") {
                SettingsTab::Sync
            } else if t.contains("update") {
                SettingsTab::Updates
            } else {
                SettingsTab::Appearance
            };
        }
        if std::env::var("ARIADNE_SCREENSHOT_SEARCH").is_ok() {
            app.search_open = true;
            app.search_focus = true;
        }
        if std::env::var("ARIADNE_SCREENSHOT_STYLE").is_ok() {
            app.grammar.style_visible = true;
            app.goals_visible = false;
        }
        if std::env::var("ARIADNE_SCREENSHOT_GOALS").is_ok() {
            app.goals_visible = true;
            app.grammar.style_visible = false;
        }
        if std::env::var("ARIADNE_SCREENSHOT_HISTORY").is_ok() {
            app.history_open = true;
        }
        if let Ok(theme) = std::env::var("ARIADNE_SCREENSHOT_THEME") {
            app.app_theme = match theme.as_str() {
                "light" => AppTheme::Light,
                _ => AppTheme::Dark,
            };
        }
        if let Ok(mode) = std::env::var("ARIADNE_SCREENSHOT_SPLIT") {
            let alive = |i: usize| app.sheets.get(i).is_some_and(|sheet| !sheet.trashed);
            let primary = if alive(app.selected_sheet) {
                Some(app.selected_sheet)
            } else {
                app.sheets.iter().position(|sheet| !sheet.trashed)
            };
            if let Some(primary) = primary {
                app.selected_sheet = primary;
                app.selected_sheets = vec![primary];
                let group = app.sheets[primary].group;
                let section = app.sheets[primary].section;
                let second = app
                    .sheets
                    .iter()
                    .enumerate()
                    .find(|(index, sheet)| {
                        *index != primary
                            && !sheet.trashed
                            && group.is_some()
                            && sheet.group == group
                    })
                    .map(|(index, _)| index)
                    .or_else(|| {
                        app.sheets
                            .iter()
                            .enumerate()
                            .find(|(index, sheet)| {
                                *index != primary && !sheet.trashed && sheet.section == section
                            })
                            .map(|(index, _)| index)
                    })
                    .or_else(|| {
                        app.sheets
                            .iter()
                            .enumerate()
                            .find(|(index, sheet)| *index != primary && !sheet.trashed)
                            .map(|(index, _)| index)
                    });
                if let Some(second) = second {
                    app.split_open = true;
                    app.split_side_by_side = mode != "stack";
                    app.split_sheet = Some(second);
                }
            }
        }
        // Proofing dictionaries live beside the library, so a user can drop
        // a Hunspell .aff/.dic pair there without hunting for the system
        // folder. craft-proof also looks in the usual system locations.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = Self::library_path()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .map(|d| d.join("dictionaries"))
        {
            let _ = std::fs::create_dir_all(&dir);
            craft_proof::set_dictionaries_folder(Some(dir));
        }
        app
    }

    fn counts(text: &str) -> (usize, usize) {
        let chars = text.chars().count();
        let words = text.lines().map(Self::count_line_words).sum();
        (words, chars)
    }

    /// Word count for one Markdown line: strip the structural marker(s)
    /// (`#`, `>`, list/task bullets, ordered numbers, fences) and ignore
    /// punctuation-only tokens. Characters stay raw source characters;
    /// this only keeps `-`, `---`, `|` and `#` from inflating word goals.
    fn count_line_words(line: &str) -> usize {
        let mut t = line.trim();
        if t.is_empty() || t.starts_with("```") || Self::is_image_line(t) {
            return 0;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes > 0 {
            let rest = &t[hashes..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                t = rest.trim_start();
            }
        }
        while let Some(rest) = t.strip_prefix('>') {
            t = rest.trim_start();
        }
        for prefix in [
            "- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "* [X] ", "+ [ ] ", "- ", "* ", "+ ",
        ] {
            if let Some(rest) = t.strip_prefix(prefix) {
                t = rest.trim_start();
                break;
            }
        }
        if let Some(pos) = t.find(|c| c == '.' || c == ')') {
            if pos <= 3
                && t[..pos].chars().all(|c| c.is_ascii_digit())
                && t[pos + 1..].starts_with(' ')
            {
                t = t[pos + 2..].trim_start();
            }
        }
        t.split_whitespace()
            .filter(|word| word.chars().any(|c| c.is_alphanumeric()))
            .count()
    }

    /// Cached (words, chars) for a sheet. Invalidated by `modified`, so
    /// typing recomputes one sheet instead of every visible card.
    fn sheet_metrics(&self, idx: usize) -> (usize, usize) {
        let Some(sheet) = self.sheets.get(idx) else {
            return (0, 0);
        };
        if let Some((modified, words, chars)) = self.metrics_cache.borrow().get(&sheet.id).copied()
        {
            if modified == sheet.modified {
                return (words, chars);
            }
        }
        let (words, chars) = Self::counts(&sheet.content);
        self.metrics_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, words, chars));
        (words, chars)
    }

    /// Cached title + preview for a sheet card.
    fn sheet_title_preview(&self, idx: usize) -> Arc<(String, String)> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(("Untitled".to_string(), "Empty sheet".to_string()));
        };
        if let Some((modified, value)) = self.card_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let title = Self::inferred_title(&sheet.content);
        let preview = Self::sheet_preview(&title, &sheet.content);
        let value = Arc::new((title, preview));
        self.card_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    fn sheet_title(&self, idx: usize) -> String {
        self.sheet_title_preview(idx).0.clone()
    }

    /// Cached lowercased body, for sheet search.
    fn sheet_lower(&self, idx: usize) -> Arc<String> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(String::new());
        };
        if let Some((modified, value)) = self.lower_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let value = Arc::new(sheet.content.to_lowercase());
        self.lower_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    /// Search predicate using the cached title/body, so a search box open
    /// over a large library does not re-lowercase every sheet each frame.
    fn sheet_matches_cached(&self, idx: usize, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let Some(sheet) = self.sheets.get(idx) else {
            return false;
        };
        if self.sheet_lower(idx).as_str().contains(&q) {
            return true;
        }
        if self.sheet_title(idx).to_lowercase().contains(&q) {
            return true;
        }
        sheet.keywords.iter().any(|k| k.to_lowercase().contains(&q))
    }

    /// Cached Markdown links for a sheet, reused by backlinks.
    fn sheet_links(&self, idx: usize) -> Arc<Vec<(String, String)>> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(Vec::new());
        };
        if let Some((modified, value)) = self.links_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let value = Arc::new(Self::internal_links_in(&sheet.content));
        self.links_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    /// Cheap fingerprint of sheet ids+modified times, used to cache the
    /// dashboard's backlink scan.
    fn library_stamp(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for sheet in &self.sheets {
            for b in sheet.id.as_bytes() {
                h ^= *b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            let t = sheet
                .modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            h ^= t;
            h = h.wrapping_mul(0x100000001b3);
            h ^= sheet.content.len() as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Reading time at a relaxed 220 words/minute; 0 words reads as 0 min.
    fn reading_minutes(words: usize) -> usize {
        if words == 0 {
            0
        } else {
            ((words as f32) / 220.0).ceil() as usize
        }
    }

    /// Group digits for the dashboard facts (1,208 rather than 1208).
    fn thousands(n: usize) -> String {
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    /// A circular goal gauge: track, progress arc, and a centred label
    /// plus optional caption. Sized by `diameter` and painted with the
    /// caller's theme colours.
    fn progress_ring(
        ui: &mut egui::Ui,
        diameter: f32,
        fraction: f32,
        label: &str,
        caption: &str,
        accent: Color32,
        track: Color32,
        text: Color32,
        dim: Color32,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), egui::Sense::hover());
        let stroke = (diameter * 0.09).clamp(3.0, 7.0);
        let radius = (diameter - stroke) * 0.5;
        let center = rect.center();
        let painter = ui.painter();
        painter.circle_stroke(center, radius, egui::Stroke::new(stroke, track));
        let sweep = (fraction.clamp(0.0, 1.0) * std::f32::consts::TAU).max(0.0);
        if sweep > 0.001 {
            let steps = (sweep * 18.0).ceil().max(8.0) as usize;
            let mut points = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let angle = -std::f32::consts::FRAC_PI_2 + sweep * (i as f32 / steps as f32);
                points.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
            }
            painter.add(egui::Shape::line(points, egui::Stroke::new(stroke, accent)));
        }
        if caption.is_empty() {
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional((diameter * 0.24).clamp(10.0, 17.0)),
                text,
            );
        } else {
            painter.text(
                center + egui::vec2(0.0, -diameter * 0.06),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional((diameter * 0.22).clamp(10.0, 16.0)),
                text,
            );
            painter.text(
                center + egui::vec2(0.0, diameter * 0.18),
                egui::Align2::CENTER_CENTER,
                caption,
                FontId::proportional((diameter * 0.12).clamp(8.0, 10.0)),
                dim,
            );
        }
        response
    }

    fn first_documents_group(&self) -> usize {
        self.groups
            .iter()
            .position(|g| g.section == Section::Documents)
            .unwrap_or(0)
    }

    /// Built-in reference sheet documenting export stylesheets.
    const EXPORT_STYLE_GUIDE: &str = r#"# Export Style Guide

This sheet documents the CSS stylesheets you can use to restyle exports. It is a normal sheet: read it here, edit it, or move it to Trash.

## Managing styles

Export styles live as `.css` files in the app's styles folder, so they survive restarts and can be edited in any text editor.

1. Click the share/export button in the top bar to open the Export popover.
2. Pick a style from the style list on the left — Built-in (the default look), Manuscript (11pt Courier, double-spaced), Student (12pt Times, double-spaced), Paperback Novel (justified serif for print), Professional (a clean, sans-serif theme), or any saved style.
3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (each built-in style opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.
4. Pick a file format from the format grid on the right. The icons at the bottom preview the export, save it to a file, or share it (open with the default app).
5. `Preview` opens the export in a separate live window you can snap beside the app: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). It refreshes as you edit, restyle, or switch formats. The preview follows each format: web pages show quote borders, shaded code, and linked text, while PDF and Word show plain paragraphs, `---` rules, per-line code, and print-sized images within the true page margins. Markdown and Rich Text show source text, ePub a summary. `Save…`, `Open`, and `Copy` act on the current content.

Editing a `.css` file by hand works too: the app re-reads the active style on every export, so outside edits take effect immediately — no need to re-apply.

## Where export fonts come from

- **Built in.** PDF always has Helvetica, Times, and Courier; Word and Rich Text fall back to their defaults.
- **Installed on this computer.** If your stylesheet names a font you have installed — `font-family: Georgia` — exports use it automatically. PDF embeds just the glyphs it needs; Word and Rich Text refer to the font by name. Bold text picks the bold variant when the family has one, and otherwise renders in the regular face.
- **Attached by you.** In the export popover, `Attach…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.

## Images

Put an image on its own line like this:

`![A red sunset](attachment:abc123)`

- Drag and drop image files onto the window to attach them. The app copies the file into its library folder and inserts the reference for you.
- Attached files stay on your machine; sharing a sheet only shares the `attachment:` reference, which breaks elsewhere.
- A plain path works too (`![Alt](./photo.png)` resolves next to the library, absolute paths and `file://` URLs work as well), and web addresses (`https://…`) work in HTML and the preview.
- Only PNG, JPEG, and GIF files are supported. Anything else is skipped with a status note, as are images whose files go missing.
- In the editor, image lines stay as text; they render as pictures in the preview and in exports. Missing images show their alt text instead.

## What each format does with the style

- **Markdown (.md)** — plain text, so styles do not apply.
- **Web page (.html)** — your stylesheet is embedded verbatim after the built-in base, so everything CSS can do works, including `font-family` and layout.
- **ePub (.epub)** — your stylesheet ships inside the book as `stylesheet.css`, linked from every chapter. Same fidelity as HTML.
- **PDF, Word (.docx), Rich Text (.rtf)** — the supported subset below is mapped onto each format's native styling. PDF matches your family to its closest built-in font (Helvetica, Times, or Courier); Word and Rich Text use the named font directly, falling back to their defaults when it is not installed.

## Supported selectors

Style these elements: `body`, `p`, `li`, `ul`, `ol`, `h1`, `h2`, `h3`, `blockquote`, `pre`, `code`, `a`.

- Separate several selectors with commas: `h1, h2 { color: navy; }`.
- `h1` also styles each sheet's title.
- Elements with no color of their own inherit the body color.
- `/* comments */` are ignored, and so is anything the list above does not name.

## Supported properties

- `color` — a hex color (`#b00020`, `#f00`), `rgb(176, 0, 32)`, or a named color (`red`, `navy`, `orange`, and the other basic names).
- `font-size` — `14px`, `12pt`, `1.2em`, `120%`, or a bare number, which means points. Pixels are converted for print, so `16px` behaves like `12pt`.
- `font-weight` — `bold` (or `700` and up) turns it on; `normal` turns it back off.
- `font-style` — `italic` (or `oblique`).
- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.
- `text-indent` — first-line indent, e.g. `2em`. Negative values make hanging indents.
- `margin-left`, `margin-right` — indent a whole block from the sides, e.g. `margin-left: 72pt`. (On `@page` these set page margins instead.)
- `break-before`, `break-after` — `always` starts a new page before or after the block (`page-break-before` and `page-break-after` also work).
- `text-align` — `left`, `center`, `right`, or `justify`.
- `line-height` — a multiplier such as `1.7`, or a length. Blocks without one keep their default spacing.
- `margin-bottom` — extra space after a paragraph, such as `6pt`.

Anything else you write still applies to HTML and ePub exports.

## Page size and margins (`@page`)

PDF, Word, and Rich Text are paged formats, and `@page` controls their sheets:

```css
@page {
  size: A4;
  margin: 2cm;
}
```

- `size` — a named size (`A5`, `A4`, `A3`, `B5`, `B4`, `letter`, `legal`, `ledger`), optionally followed by `portrait` or `landscape` (`size: A4 landscape`), or one or two lengths (`size: 8.5in 11in`). Without one, PDF uses A4 and Word uses Letter.
- `margin` — one to four lengths, like normal CSS (`margin: 2cm` sets all sides; `margin: 1in 2cm` sets vertical and horizontal). `margin-top`, `margin-right`, `margin-bottom`, and `margin-left` override individual sides. Lengths accept `pt`, `px`, `in`, `cm`, `mm`, or a bare number (points). Sides you leave out keep each format's default.
- Only the plain `@page` rule is read. Named pages such as `@page :first` are ignored for now, as are margin boxes (`@top-center` and friends). `@page` does nothing for HTML and ePub.

## Example

```css
/* My export style — save as style.css and load it to try. */
body {
  color: #222233;
  font-size: 14px;
  font-family: Georgia, serif;
  line-height: 1.7;
}
h1 {
  color: #b00020;
  text-align: center;
}
h2 {
  color: #333366;
}
a {
  color: #0066cc;
}
blockquote {
  color: #555555;
  font-style: italic;
}
```

## Tips

- Export a single sheet to HTML first to preview a new style quickly.
- For print formats, prefer points over pixels: `12pt` means the same everywhere, while `px` is converted.
- If an export looks unstyled, check the menu shows your style name — re-apply it, or pick Built-in to reset.
- Attached font files are remembered by location: prefer installed fonts when you share a stylesheet.
"#;

    /// A fresh guide sheet for the given group.
    fn export_style_guide_sheet(group: Option<usize>) -> Sheet {
        Sheet {
            section: Section::Documents,
            id: new_sheet_id(),
            conflict_of: None,
            content: Self::EXPORT_STYLE_GUIDE.to_string(),
            group,
            trashed: false,
            material: false,
            favorite: false,
            keywords: Vec::new(),
            modified: SystemTime::now(),
        }
    }

    /// Add the style guide to libraries that predate it. Deleting the guide
    /// is respected: the flag stays set, so this only ever adds it once.
    fn ensure_style_guide(&mut self) -> bool {
        if self.style_guide_added {
            return false;
        }
        self.style_guide_added = true;
        self.style_guide_version = Self::STYLE_GUIDE_VERSION;
        let group = if self.groups.is_empty() {
            None
        } else {
            Some(self.first_documents_group().min(self.groups.len() - 1))
        };
        self.sheets.push(Self::export_style_guide_sheet(group));
        true
    }

    /// Current revision of the built-in guide text.
    const STYLE_GUIDE_VERSION: u32 = 15;

    /// The presentation demo talk. The Markdown file at the repository root
    /// is the single source of truth; it is baked in at compile time.
    const PRESENT_DEMO: &str = include_str!("../../example-slideshow.md");

    /// A fresh presentation demo sheet for the first Documents group.
    fn present_demo_sheet(group: Option<usize>) -> Sheet {
        Sheet {
            section: Section::Documents,
            id: new_sheet_id(),
            conflict_of: None,
            content: Self::PRESENT_DEMO.to_string(),
            group,
            trashed: false,
            material: false,
            favorite: false,
            keywords: Vec::new(),
            modified: SystemTime::now(),
        }
    }

    /// Add the presentation demo to libraries that predate it. Deleting the
    /// demo is respected: the flag stays set, so this only ever adds it
    /// once. Matches by title so a user-renamed copy is never duplicated.
    fn ensure_present_demo(&mut self) -> bool {
        if self.present_demo_added {
            return false;
        }
        self.present_demo_added = true;
        if self
            .sheets
            .iter()
            .any(|s| Self::inferred_title(&s.content) == "Write First, Present Later")
        {
            // Already present under its own title (e.g. pasted by hand):
            // claim it without duplicating. The flag flip is a change, so
            // the caller persists it.
            return true;
        }
        let group = if self.groups.is_empty() {
            None
        } else {
            Some(self.first_documents_group().min(self.groups.len() - 1))
        };
        self.sheets.push(Self::present_demo_sheet(group));
        true
    }

    /// Bring a revision-0/1 guide up to date. Only the known v1 lines are
    /// touched, so anything the person added or reworded is preserved. Any
    /// v1 line they already edited themselves is left alone.
    fn ensure_style_guide_v2(&mut self) -> bool {
        if self.style_guide_version >= 2 {
            return false;
        }
        self.style_guide_version = 2;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let v1_pdf = "Those formats always use Helvetica (code in Courier), so `font-family` is ignored there.";
            if sheet.content.contains(v1_pdf) {
                sheet.content = sheet.content.replace(
                    v1_pdf,
                    "PDF matches your family to its closest built-in font (Helvetica, Times, or Courier); Word and Rich Text use the named font directly, falling back to their defaults when it is not installed.",
                );
            }
            let v1_prop = "- `font-style` — `italic` (or `oblique`).\n";
            let v2_prop = "- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.\n";
            if sheet.content.contains(v1_prop) && !sheet.content.contains(v2_prop) {
                sheet.content = sheet
                    .content
                    .replace(v1_prop, &format!("{v1_prop}{v2_prop}"));
            }
            let v1_ex = "  color: #222233;\n  font-size: 14px;\n  line-height: 1.7;\n";
            if sheet.content.contains(v1_ex)
                && !sheet.content.contains("font-family: Georgia, serif;")
            {
                sheet.content = sheet.content.replace(
                    v1_ex,
                    "  color: #222233;\n  font-size: 14px;\n  font-family: Georgia, serif;\n  line-height: 1.7;\n",
                );
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-2 (or older) guide up to the font-sourcing revision.
    /// Like the v2 refresh, only known lines are touched.
    fn ensure_style_guide_v3(&mut self) -> bool {
        if self.style_guide_version >= 3 {
            return false;
        }
        self.style_guide_version = 3;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor =
                "The loaded style is saved with your library and stays active across restarts.\n";
            let section = "\n## Where export fonts come from\n\n- **Built in.** PDF always has Helvetica, Times, and Courier; Word and Rich Text fall back to their defaults.\n- **Installed on this computer.** If your stylesheet names a font you have installed — `font-family: Georgia` — exports use it automatically. PDF embeds just the glyphs it needs; Word and Rich Text refer to the font by name. Bold text picks the bold variant when the family has one, and otherwise renders in the regular face.\n- **Attached by you.** In the export menu, `Attach font file…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.\n";
            if sheet.content.contains(anchor)
                && !sheet.content.contains("## Where export fonts come from")
            {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            let tip_anchor = "- If an export looks unstyled, check the menu shows your style name — `Use built-in style` resets it.\n";
            let tip = "- Attached font files are remembered by location: prefer installed fonts when you share a stylesheet.\n";
            if sheet.content.contains(tip_anchor) && !sheet.content.contains(tip) {
                sheet.content = sheet
                    .content
                    .replace(tip_anchor, &format!("{tip_anchor}{tip}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-3 (or older) guide up to the `@page` revision. Like
    /// the earlier refreshes, only known lines are touched.
    fn ensure_style_guide_v4(&mut self) -> bool {
        if self.style_guide_version >= 4 {
            return false;
        }
        self.style_guide_version = 4;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "Anything else you write still applies to HTML and ePub exports.\n";
            let section = "\n## Page size and margins (`@page`)\n\nPDF, Word, and Rich Text are paged formats, and `@page` controls their sheets:\n\n```css\n@page {\n  size: A4;\n  margin: 2cm;\n}\n```\n\n- `size` — a named size (`A5`, `A4`, `A3`, `B5`, `B4`, `letter`, `legal`, `ledger`), optionally followed by `portrait` or `landscape` (`size: A4 landscape`), or one or two lengths (`size: 8.5in 11in`). Without one, PDF uses A4 and Word uses Letter.\n- `margin` — one to four lengths, like normal CSS (`margin: 2cm` sets all sides; `margin: 1in 2cm` sets vertical and horizontal). `margin-top`, `margin-right`, `margin-bottom`, and `margin-left` override individual sides. Lengths accept `pt`, `px`, `in`, `cm`, `mm`, or a bare number (points). Sides you leave out keep each format's default.\n- Only the plain `@page` rule is read. Named pages such as `@page :first` are ignored for now, as are margin boxes (`@top-center` and friends). `@page` does nothing for HTML and ePub.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("## Page size and margins")
            {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-4 (or older) guide up to the indents-and-breaks
    /// revision. Like the earlier refreshes, only known lines are touched.
    fn ensure_style_guide_v5(&mut self) -> bool {
        if self.style_guide_version >= 5 {
            return false;
        }
        self.style_guide_version = 5;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.\n";
            let section = "- `text-indent` — first-line indent, e.g. `2em`. Negative values make hanging indents.\n- `margin-left`, `margin-right` — indent a whole block from the sides, e.g. `margin-left: 72pt`. (On `@page` these set page margins instead.)\n- `break-before`, `break-after` — `always` starts a new page before or after the block (`page-break-before` and `page-break-after` also work).\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("- `text-indent`") {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring older guides up to the images revision. Like the earlier
    /// refreshes, only known lines are touched.
    fn ensure_style_guide_v6(&mut self) -> bool {
        if self.style_guide_version >= 6 {
            return false;
        }
        self.style_guide_version = 6;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "- **Attached by you.** In the export menu, `Attach font file…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.\n";
            let section = "\n## Images\n\nPut an image on its own line like this:\n\n`![A red sunset](attachment:abc123)`\n\n- Drag and drop image files onto the window to attach them. The app copies the file into its library folder and inserts the reference for you.\n- Attached files stay on your machine; sharing a sheet only shares the `attachment:` reference, which breaks elsewhere.\n- A plain path works too (`![Alt](./photo.png)` resolves next to the library, absolute paths and `file://` URLs work as well), and web addresses (`https://…`) work in HTML and the preview.\n- Only PNG, JPEG, and GIF files are supported. Anything else is skipped with a status note, as are images whose files go missing.\n- In the editor, image lines stay as text; they render as pictures in the preview and in exports. Missing images show their alt text instead.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("## Images\n") {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }
    /// Bring a revision-6 (or older) guide up to the style-files revision.
    /// Like the earlier refreshes, only known lines are touched.
    fn ensure_style_guide_v7(&mut self) -> bool {
        if self.style_guide_version >= 7 {
            return false;
        }
        self.style_guide_version = 7;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "## Loading a stylesheet\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you load one.\n3. Choose `Load style (.css)…` and pick a `.css` file.\n4. Export as usual. The style applies to every export until you change it.\n5. Choose `Use built-in style` to go back to the default look.\n\nThe loaded style is saved with your library and stays active across restarts.\n";
            let section = "## Managing styles\n\nExport styles live as `.css` files in the app's styles folder, so they survive restarts and can be edited in any text editor.\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n3. `＋ New style…` starts one from a starter template: name it, write CSS, Save. `Edit…` on a style opens the same editor; Save writes it back.\n4. `Load style (.css)…` imports a file from anywhere into the styles folder.\n5. `Remove` deletes a style file for good; removing the active style returns to Built-in.\n6. Export as usual. The active style applies to every export until you change it.\n\nEditing a `.css` file by hand works too: the app re-reads the active style on every export, so outside edits take effect immediately — no need to re-apply.\n";
            if sheet.content.contains(&anchor) {
                sheet.content = sheet.content.replace(&anchor, &section);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-7 (or older) guide up to the style-files revision:
    /// built-in styles are documented and the stale `Use built-in style`
    /// tip is fixed. Like the earlier refreshes, only known lines change.
    fn ensure_style_guide_v8(&mut self) -> bool {
        if self.style_guide_version >= 8 {
            return false;
        }
        self.style_guide_version = 8;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n";
            let section = "2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n3. Two styles are always available: Built-in (the default look) and Professional (a clean, sans-serif theme). Professional's submenu offers `Edit as copy`, which opens it in the editor under a new name, ready to customize.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("Edit as copy") {
                sheet.content = sheet.content.replace(anchor, &section);
                // Renumber the steps that followed the insertion.
                sheet.content = sheet.content.replace(
                    "3. `＋ New style…` starts one",
                    "4. `＋ New style…` starts one",
                );
                sheet.content = sheet.content.replace(
                    "4. `Load style (.css)…` imports",
                    "5. `Load style (.css)…` imports",
                );
                sheet.content = sheet.content.replace(
                    "5. `Remove` deletes a style file for good",
                    "6. `Remove` deletes a style file for good",
                );
                sheet.content = sheet
                    .content
                    .replace("6. Export as usual.", "7. Export as usual.");
            }
            let old_tip = "- If an export looks unstyled, check the menu shows your style name — `Use built-in style` resets it.\n";
            let new_tip = "- If an export looks unstyled, check the menu shows your style name — re-apply it, or pick Built-in to reset.\n";
            if sheet.content.contains(old_tip) {
                sheet.content = sheet.content.replace(old_tip, new_tip);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-8 (or older) guide up to the export-popover
    /// revision: the Managing-styles steps describe the popover's Style and
    /// Format dropdowns plus Preview / Save / Share. Only known lines change.
    fn ensure_style_guide_v9(&mut self) -> bool {
        if self.style_guide_version >= 9 {
            return false;
        }
        self.style_guide_version = 9;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "1. Click the share/export button in the top bar.\n";
            let section = "1. Click the share/export button in the top bar to open the Export popover.\n2. Pick a style from the Style dropdown — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n3. Manage styles under the dropdown: `＋ New` starts one from a starter template (name it, write CSS, Save); `Edit` opens the active style in the same editor (Professional opens as a copy under a new name, ready to customize); `Import…` copies a `.css` file from anywhere into the styles folder; `Remove` deletes the active style file for good, returning to Built-in.\n4. Pick a file format from the Format dropdown.\n5. `Preview` shows the output before saving (full text for Markdown, web pages, and Rich Text; a summary for PDF, Word, and ePub) with Save, Open, and Copy actions. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            if sheet.content.contains(anchor)
                && !sheet.content.contains("to open the Export popover")
            {
                // Drop every old numbered step (2.–7.) that followed the anchor.
                let mut lines: Vec<&str> = sheet.content.lines().collect();
                let mut out: Vec<String> = Vec::with_capacity(lines.len() + 4);
                let mut skipping = false;
                for line in lines.drain(..) {
                    if line == "1. Click the share/export button in the top bar." {
                        out.push(section.trim_end().to_string());
                        skipping = true;
                        continue;
                    }
                    if skipping {
                        // Old steps start with "N. "; the paragraph after them
                        // ("Editing a `.css` file…") ends the run.
                        if line.len() > 3
                            && line.as_bytes()[0].is_ascii_digit()
                            && line.as_bytes()[1] == b'.'
                            && line.as_bytes()[2] == b' '
                        {
                            continue;
                        }
                        skipping = false;
                    }
                    out.push(line.to_string());
                }
                sheet.content = out.join("\n");
                if !sheet.content.ends_with('\n') {
                    sheet.content.push('\n');
                }
            }
            let old_font = "In the export menu, `Attach font file…` picks";
            let new_font = "In the export popover, `Attach…` picks";
            if sheet.content.contains(old_font) {
                sheet.content = sheet.content.replace(old_font, new_font);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-9 (or older) guide up to the rendered-preview
    /// revision: the Preview step describes the live page rendering and the
    /// estimated page breaks for PDF and Word. Only known lines change.
    fn ensure_style_guide_v10(&mut self) -> bool {
        if self.style_guide_version >= 10 {
            return false;
        }
        self.style_guide_version = 10;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` shows the output before saving (full text for Markdown, web pages, and Rich Text; a summary for PDF, Word, and ePub) with Save, Open, and Copy actions. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            let new = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-10 (or older) guide up to the per-format preview
    /// revision: the Preview step notes that quotes, code, rules, links,
    /// and images render the way each format exports them, on true page
    /// margins. Only known lines change.
    fn ensure_style_guide_v11(&mut self) -> bool {
        if self.style_guide_version >= 11 {
            return false;
        }
        self.style_guide_version = 11;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). Markdown and Rich Text show source text, ePub a summary.";
            let new = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). The preview follows each format: web pages show quote borders, shaded code, and linked text, while PDF and Word show plain paragraphs, `---` rules, per-line code, and print-sized images within the true page margins. Markdown and Rich Text show source text, ePub a summary.";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-11 (or older) guide up to the live-window preview
    /// revision: the Preview step opens a separate window that refreshes as
    /// you edit, with Save / Open / Copy acting on the current content.
    /// Only known lines change.
    fn ensure_style_guide_v12(&mut self) -> bool {
        if self.style_guide_version >= 12 {
            return false;
        }
        self.style_guide_version = 12;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules).";
            let new = "5. `Preview` opens the export in a separate live window you can snap beside the app: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). It refreshes as you edit, restyle, or switch formats.";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            let old_tail = "Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file. `Share` opens it with the default app.";
            let new_tail = "Markdown and Rich Text show source text, ePub a summary. `Save…`, `Open`, and `Copy` act on the current content.";
            if sheet.content.contains(old_tail) {
                sheet.content = sheet.content.replace(old_tail, new_tail);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-12 (or older) guide up to the two-pane popover
    /// revision: the Managing-styles steps describe the style list and the
    /// format grid with its preview/save/share icons instead of dropdowns.
    /// Only known lines change.
    fn ensure_style_guide_v13(&mut self) -> bool {
        if self.style_guide_version >= 13 {
            return false;
        }
        self.style_guide_version = 13;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_style = "2. Pick a style from the Style dropdown — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            let new_style = "2. Pick a style from the style list on the left — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            if sheet.content.contains(old_style) {
                sheet.content = sheet.content.replace(old_style, new_style);
            }
            let old_manage = "3. Manage styles under the dropdown: `＋ New` starts one from a starter template (name it, write CSS, Save); `Edit` opens the active style in the same editor (Professional opens as a copy under a new name, ready to customize); `Import…` copies a `.css` file from anywhere into the styles folder; `Remove` deletes the active style file for good, returning to Built-in.\n";
            let new_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (Professional opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            if sheet.content.contains(old_manage) {
                sheet.content = sheet.content.replace(old_manage, new_manage);
            }
            let old_format = "4. Pick a file format from the Format dropdown.\n";
            let new_format = "4. Pick a file format from the format grid on the right. The icons at the bottom preview the export, save it to a file, or share it (open with the default app).\n";
            if sheet.content.contains(old_format) {
                sheet.content = sheet.content.replace(old_format, new_format);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-13 (or older) guide up to the five-built-in
    /// revision: the Managing-styles steps list Manuscript, Student, and
    /// Paperback Novel alongside Professional, and editing notes cover
    /// built-in styles in general instead of Professional alone.
    /// Only known lines change.
    fn ensure_style_guide_v14(&mut self) -> bool {
        if self.style_guide_version >= 14 {
            return false;
        }
        self.style_guide_version = 14;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_style = "2. Pick a style from the style list on the left — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            let new_style = "2. Pick a style from the style list on the left — Built-in (the default look), Manuscript (11pt Courier, double-spaced), Student (12pt Times, double-spaced), Paperback Novel (justified serif for print), Professional (a clean, sans-serif theme), or any saved style.\n";
            if sheet.content.contains(old_style) {
                sheet.content = sheet.content.replace(old_style, new_style);
            }
            let old_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (Professional opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            let new_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (each built-in style opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            if sheet.content.contains(old_manage) {
                sheet.content = sheet.content.replace(old_manage, new_manage);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-14 (or older) guide up to the drag-and-drop images
    /// revision: the Images section no longer names the removed paperclip
    /// button. Only known lines change.
    fn ensure_style_guide_v15(&mut self) -> bool {
        if self.style_guide_version >= 15 {
            return false;
        }
        self.style_guide_version = 15;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_attach = "- Click the paperclip button in the top bar and pick a file to attach it. The app copies the file into its library folder and inserts the reference for you.\n";
            let new_attach = "- Drag and drop image files onto the window to attach them. The app copies the file into its library folder and inserts the reference for you.\n";
            if sheet.content.contains(old_attach) {
                sheet.content = sheet.content.replace(old_attach, new_attach);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    fn default_group(&self) -> usize {
        match self.selection {
            SidebarSelection::Group(g) if g < self.groups.len() => g,
            SidebarSelection::Sheet(s) => self
                .sheets
                .get(s)
                .and_then(|sh| sh.group)
                .filter(|g| *g < self.groups.len())
                .unwrap_or_else(|| self.first_documents_group()),
            _ => self.first_documents_group(),
        }
    }

    /// Sheet indices visible in the middle panel for the current selection.
    /// Trashed sheets only show up in the Trash filter.
    /// Sheets the sheets panel shows this frame: the smart filter/group
    /// list, or a cached-body search over the whole library. Computed once
    /// per frame by the panel.
    fn current_visible_list(&self) -> Vec<usize> {
        if self.search_query.trim().is_empty() {
            self.visible_sheets()
        } else {
            self.sheets
                .iter()
                .enumerate()
                .filter(|(i, s)| !s.trashed && self.sheet_matches_cached(*i, &self.search_query))
                .map(|(i, _)| i)
                .collect()
        }
    }

    fn visible_sheets(&self) -> Vec<usize> {
        const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
        let now = SystemTime::now();
        let fresh = |s: &Sheet| {
            !s.trashed
                && now
                    .duration_since(s.modified)
                    .map(|age| age <= WEEK)
                    .unwrap_or(true)
        };
        match self.selection {
            SidebarSelection::Filter(SmartFilter::All) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.trashed)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::Last7Days) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| fresh(s))
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::Favorites) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.trashed && s.favorite)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::OpenFiles) => {
                let open: Vec<usize> = self
                    .selected_sheets
                    .iter()
                    .copied()
                    .filter(|i| *i < self.sheets.len() && !self.sheets[*i].trashed)
                    .collect();
                if open.is_empty() {
                    if self.selected_sheet < self.sheets.len()
                        && !self.sheets[self.selected_sheet].trashed
                    {
                        vec![self.selected_sheet]
                    } else {
                        vec![]
                    }
                } else {
                    open
                }
            }
            SidebarSelection::Filter(SmartFilter::Trash) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.trashed)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Group(g) => self.sort_sheet_indices(
                self.sheets
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.trashed && s.group == Some(g))
                    .map(|(i, _)| i)
                    .collect(),
                self.group_style(g).sort,
            ),
            SidebarSelection::Sheet(s) => {
                if let Some(sheet) = self.sheets.get(s) {
                    if sheet.trashed {
                        return vec![];
                    }
                    if let Some(g) = sheet.group {
                        if self.groups.get(g).is_some() {
                            return self.sort_sheet_indices(
                                self.sheets
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, x)| !x.trashed && x.group == Some(g))
                                    .map(|(i, _)| i)
                                    .collect(),
                                self.group_style(g).sort,
                            );
                        }
                    }
                    return vec![s];
                }
                vec![]
            }
        }
    }

    /// Human-readable name of the current middle-panel context.
    fn context_name(&self) -> String {
        match self.selection {
            SidebarSelection::Filter(f) => f.title().to_string(),
            SidebarSelection::Group(g) => self
                .groups
                .get(g)
                .map(|gr| gr.name.clone())
                .unwrap_or_else(|| "Sheets".to_string()),
            SidebarSelection::Sheet(s) => self
                .sheets
                .get(s)
                .and_then(|sh| sh.group)
                .and_then(|g| self.groups.get(g))
                .map(|gr| gr.name.clone())
                .unwrap_or_else(|| "Sheets".to_string()),
        }
    }

    /// Library rows in on-screen order: smart filters first, then every
    /// visible group of every section. Collapsed groups hide their children
    /// exactly like the rendered list.
    fn library_nav_entries(&self) -> Vec<SidebarSelection> {
        let mut out: Vec<SidebarSelection> = [
            SmartFilter::All,
            SmartFilter::Last7Days,
            SmartFilter::Favorites,
            SmartFilter::OpenFiles,
            SmartFilter::Trash,
        ]
        .into_iter()
        .map(SidebarSelection::Filter)
        .collect();
        for section in Self::visible_sections() {
            for (gi, _) in self.flatten_section_groups(section) {
                out.push(SidebarSelection::Group(gi));
            }
        }
        out
    }

    /// Widget id of the main editor for `sel` (matches `edit_sheet_body`).
    /// Stable editor widget id for a sheet UUID. Keying by UUID (not the
    /// list index) keeps egui's cursor, scroll and undo state attached to
    /// the same sheet after a permanent delete or drag-reorder shifts the
    /// indices; otherwise Ctrl+Z could restore another sheet's text.
    fn editor_widget_id_for(sheet_id: &str) -> egui::Id {
        egui::Id::new(("central_markdown_editor", sheet_id))
    }

    /// Editor widget id for the sheet at `sel`.
    fn editor_widget_id(&self, sel: usize) -> egui::Id {
        match self.sheets.get(sel) {
            Some(sheet) => Self::editor_widget_id_for(&sheet.id),
            None => egui::Id::new(("central_markdown_editor", format!("missing-{sel}"))),
        }
    }

    /// Keep the editor on the first sheet the current context shows without
    /// changing the library selection (filters and groups stay selected).
    fn focus_first_visible_sheet(&mut self) {
        let visible = self.visible_sheets();
        if let Some(first) = visible.first().copied() {
            self.selected_sheet = first;
            self.selected_sheets = vec![first];
        }
    }

    /// Arrow Up/Down in the library: move the highlighted filter or group.
    fn move_library_selection(&mut self, delta: isize) {
        let entries = self.library_nav_entries();
        if entries.is_empty() {
            return;
        }
        let current = entries
            .iter()
            .position(|e| *e == self.selection)
            .unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, entries.len() as isize - 1) as usize;
        let sel = entries[next];
        self.group_rename = None;
        self.selection = sel;
        if let SidebarSelection::Group(g) = sel {
            if let Some(gr) = self.groups.get_mut(g) {
                gr.expanded = true;
                self.status = format!("Opened {}", gr.name);
            }
        } else if let SidebarSelection::Filter(f) = sel {
            self.status = format!("Showing {}", f.title());
        }
        self.focus_first_visible_sheet();
        self.ensure_visible_selection();
    }

    /// Arrow Up/Down in the sheets pane: move the focused sheet within the
    /// current list, keeping the single-selection in sync.
    fn move_sheet_selection(&mut self, delta: isize) {
        let visible = self.visible_sheets();
        if visible.is_empty() {
            return;
        }
        let current = visible
            .iter()
            .position(|i| *i == self.selected_sheet)
            .unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, visible.len() as isize - 1) as usize;
        let idx = visible[next];
        self.note_navigation(idx);
        self.selected_sheet = idx;
        self.selected_sheets = vec![idx];
        // Keep the surrounding filter/group highlighted: arrow navigation is
        // a cursor inside the current list, unlike a click which opens the
        // sheet's own group.
        if let Some(gr_idx) = self.sheets.get(idx).and_then(|s| s.group) {
            if let Some(gr) = self.groups.get_mut(gr_idx) {
                gr.expanded = true;
            }
        }
        self.status = format!("Opened {}", Self::inferred_title(&self.sheets[idx].content));
        self.ensure_visible_selection();
        // Navigation is high-frequency (arrow-key browsing): let the
        // selection persist on the same debounce as typing.
        self.schedule_save();
    }

    /// Ulysses-style physical keyboard navigation across the three panes.
    /// Arrow keys move within the focused pane; Right/Return drill in;
    /// Cmd/Ctrl+Return goes back up. The editor keeps plain arrow keys for
    /// text navigation — only its Cmd/Ctrl+Return is intercepted.
    fn handle_pane_navigation(&mut self, ctx: &egui::Context) {
        if self.find_open || self.search_open || self.group_rename.is_some() {
            return;
        }
        if self.settings_open
            || self.show_export_popover
            || self.templates_open
            || self.keywords_open
            || self.table_editor.is_some()
            || self.style_editor.is_some()
            || self.theme_editor.is_some()
            || self.outline_open
            || self.show_conflicts
        {
            return;
        }
        let primary_id = self.editor_widget_id(self.selected_sheet);
        let secondary_id = self
            .split_open
            .then_some(self.split_sheet)
            .flatten()
            .filter(|i| *i < self.sheets.len())
            .map(|i| self.editor_widget_id(i));
        let focused_editor = if ctx.memory(|m| m.has_focus(primary_id)) {
            Some(primary_id)
        } else if secondary_id.is_some_and(|id| ctx.memory(|m| m.has_focus(id))) {
            secondary_id
        } else {
            None
        };
        if focused_editor.is_some() {
            self.pane_focus = PaneFocus::Editor;
        }
        let cmd_return =
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        if cmd_return {
            match self.pane_focus {
                PaneFocus::Editor => {
                    if let Some(id) = focused_editor.or(Some(primary_id)) {
                        ctx.memory_mut(|m| m.surrender_focus(id));
                    }
                    self.pane_focus = PaneFocus::Sheets;
                    self.status = "Sheets pane".to_string();
                }
                PaneFocus::Sheets => {
                    self.pane_focus = PaneFocus::Library;
                    self.status = "Library pane".to_string();
                }
                PaneFocus::Library => {}
            }
            return;
        }
        // A focused text field (search, rename, goal draft, settings) owns
        // plain arrows and Return; the pane nav stays out of the way.
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (left, right, up, down, ret) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
            )
        });
        match self.pane_focus {
            PaneFocus::Library => {
                if up {
                    self.move_library_selection(-1);
                } else if down {
                    self.move_library_selection(1);
                } else if right || ret {
                    self.pane_focus = PaneFocus::Sheets;
                    self.status = "Sheets pane".to_string();
                }
            }
            PaneFocus::Sheets => {
                if up {
                    self.move_sheet_selection(-1);
                } else if down {
                    self.move_sheet_selection(1);
                } else if ret {
                    self.pane_focus = PaneFocus::Editor;
                    ctx.memory_mut(|m| m.request_focus(primary_id));
                    self.status = "Editing".to_string();
                } else if left {
                    self.pane_focus = PaneFocus::Library;
                    self.status = "Library pane".to_string();
                }
            }
            PaneFocus::Editor => {}
        }
    }

    /// Style (icon, color, sort) for a group, defaulted when unset.
    fn group_style(&self, gi: usize) -> GroupStyle {
        self.groups
            .get(gi)
            .and_then(|g| self.group_styles.get(&g.id))
            .cloned()
            .unwrap_or_default()
    }

    /// Change a group's icon. `None` restores the default folder.
    fn set_group_icon(&mut self, gi: usize, icon: Option<String>) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.icon = icon;
            style.modified = SystemTime::now();
            self.save_library();
        }
    }

    /// Tint a group's row. `None` restores the theme text color.
    fn set_group_color(&mut self, gi: usize, color: Option<String>) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.color = color;
            style.modified = SystemTime::now();
            self.save_library();
        }
    }

    /// Set how sheets inside this group are ordered.
    fn set_group_sort(&mut self, gi: usize, sort: GroupSort) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.sort = sort;
            style.modified = SystemTime::now();
            self.status = format!(
                "{}: sorted by {}",
                self.groups
                    .get(gi)
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| "Group".to_string()),
                sort.title().to_lowercase()
            );
            self.save_library();
        }
    }

    /// Order a group's sheets for display. `Manual` keeps the stored order.
    fn sort_sheet_indices(&self, mut idxs: Vec<usize>, sort: GroupSort) -> Vec<usize> {
        match sort {
            GroupSort::Manual => {}
            GroupSort::Title => {
                // Cache the sort key so a big group does not recompute every
                // title O(n log n) times per frame.
                idxs.sort_by_cached_key(|i| self.sheet_title(*i).to_lowercase());
            }
            GroupSort::Modified => idxs.sort_by(|a, b| {
                let at = self.sheets.get(*a).map(|s| s.modified);
                let bt = self.sheets.get(*b).map(|s| s.modified);
                bt.cmp(&at)
            }),
            GroupSort::Created => idxs.sort_by(|a, b| {
                let at = self.created_dates.get(&self.sheets[*a].id);
                let bt = self.created_dates.get(&self.sheets[*b].id);
                match (at, bt) {
                    (Some(a), Some(b)) => b.cmp(a),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => self.sheets[*b].modified.cmp(&self.sheets[*a].modified),
                }
            }),
        }
        idxs
    }

    /// Create a group inside a section and select it.
    fn add_group(&mut self, section: Section) -> usize {
        let n = self.groups.len() + 1;
        let name = format!("Group {n}");
        self.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.clone(),
            section,
            expanded: true,
            parent: None,
        });
        let idx = self.groups.len() - 1;
        self.selection = SidebarSelection::Group(idx);
        self.status = format!("Created {name} in {}", section.title());
        self.save_library();
        idx
    }

    /// Start renaming `gi` in place in the library list, prefilled with
    /// the current name. Selection is untouched: the sheets panel simply
    /// reflects the new name once committed.
    fn begin_group_rename(&mut self, gi: usize) {
        let Some(g) = self.groups.get(gi) else {
            return;
        };
        let (id, name) = (g.id.clone(), g.name.clone());
        self.start_group_rename(id, name);
    }

    /// Arm the inline library-row editor for an already-selected group
    /// (used right after creating one, whose default name is prefilled
    /// and selected so typing replaces it).
    fn start_group_rename(&mut self, id: String, draft: String) {
        self.group_rename = Some(id);
        self.group_rename_draft = draft;
        self.group_rename_focus = true;
    }

    /// Commit a rename. Blank names revert to the old one; returns true
    /// when the name actually changed.
    fn commit_group_rename(&mut self, gi: usize, raw: &str) -> bool {
        let name = raw.trim().to_string();
        let Some(g) = self.groups.get_mut(gi) else {
            return false;
        };
        if name.is_empty() || name == g.name {
            return false;
        }
        g.name = name.clone();
        g.modified = SystemTime::now();
        self.status = format!("Renamed group to {name}");
        self.save_library();
        true
    }

    /// Delete a group. Its sheets are kept as ungrouped sheets (still
    /// listed under All) rather than trashed, so nothing is lost.
    /// Higher group indices shift down; sheet and selection references
    /// follow.
    fn delete_group(&mut self, gi: usize) {
        if gi >= self.groups.len() {
            return;
        }
        let name = self.groups[gi].name.clone();
        let removed_id = self.groups[gi].id.clone();
        self.group_styles.remove(&removed_id);
        // A rename in progress dies with its group.
        if self.group_rename.as_deref() == Some(removed_id.as_str()) {
            self.group_rename = None;
        }
        let parent = self.groups[gi].parent;
        let mut kept = 0usize;
        for sheet in self.sheets.iter_mut() {
            match sheet.group {
                Some(g) if g == gi => {
                    sheet.group = None;
                    kept += 1;
                }
                Some(g) if g > gi => {
                    sheet.group = Some(g - 1);
                }
                _ => {}
            }
        }
        // Children move up to the deleted group's parent (or top level),
        // so the subtree survives; other parent links shift down.
        let new_parent = parent.map(|p| if p > gi { p - 1 } else { p });
        for (idx, group) in self.groups.iter_mut().enumerate() {
            if idx == gi {
                continue;
            }
            match group.parent {
                Some(p) if p == gi => group.parent = new_parent,
                Some(p) if p > gi => group.parent = Some(p - 1),
                _ => {}
            }
        }
        let removed = self.groups.remove(gi);
        // Sync must not resurrect it on another device.
        self.tombstones.push(Tombstone {
            id: removed.id,
            section: removed.section,
        });
        self.selection = match self.selection {
            SidebarSelection::Group(g) if g == gi => SidebarSelection::Filter(SmartFilter::All),
            SidebarSelection::Group(g) if g > gi => SidebarSelection::Group(g - 1),
            sel => sel,
        };
        self.status = if kept == 0 {
            format!("Deleted {name}")
        } else {
            format!(
                "Deleted {name} ({} {} kept under All)",
                kept,
                if kept == 1 { "sheet" } else { "sheets" }
            )
        };
        self.ensure_visible_selection();
        self.save_library();
    }

    /// Ordered children of `parent` within `section` (vec order).
    /// `None` = the section's top level.
    fn group_children(&self, section: Section, parent: Option<usize>) -> Vec<usize> {
        self.groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.section == section && g.parent == parent)
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether `x` is `anc` itself or nested under it.
    fn is_group_descendant(&self, anc: usize, mut x: usize) -> bool {
        let mut guard = 0;
        loop {
            if x == anc {
                return true;
            }
            guard += 1;
            if guard > self.groups.len() {
                return false;
            }
            match self.groups.get(x).and_then(|g| g.parent) {
                Some(p) => x = p,
                None => return false,
            }
        }
    }

    /// Visible `(group, depth)` rows of a section, depth-first; collapsed
    /// groups hide their children.
    fn flatten_section_groups(&self, section: Section) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut stack: Vec<(usize, usize)> = self
            .group_children(section, None)
            .into_iter()
            .rev()
            .map(|gi| (gi, 0))
            .collect();
        while let Some((gi, depth)) = stack.pop() {
            out.push((gi, depth));
            if self.groups.get(gi).is_some_and(|g| g.expanded) {
                for child in self.group_children(section, Some(gi)).into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        out
    }

    /// Create a subgroup nested under `parent`.
    fn add_subgroup(&mut self, parent: usize) -> Option<usize> {
        let section = self.groups.get(parent)?.section;
        let n = self.groups.len() + 1;
        let name = format!("Group {n}");
        self.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.clone(),
            section,
            expanded: true,
            parent: Some(parent),
        });
        let idx = self.groups.len() - 1;
        if let Some(gr) = self.groups.get_mut(parent) {
            gr.expanded = true;
        }
        let parent_name = self
            .groups
            .get(parent)
            .map(|g| g.name.clone())
            .unwrap_or_default();
        self.selection = SidebarSelection::Group(idx);
        self.status = format!("Created {name} in {parent_name}");
        self.save_library();
        Some(idx)
    }

    /// Map a pointer height to a [`DropZone`]. With `onto`, the row is
    /// split in thirds (middle = nest); otherwise in halves.
    /// Pure, so tests cover it directly.
    fn drop_zone(rect_top: f32, height: f32, y: f32, onto: bool) -> DropZone {
        let t = ((y - rect_top) / height.max(1.0)).clamp(0.0, 1.0);
        if onto {
            if t < 1.0 / 3.0 {
                DropZone::Before
            } else if t > 2.0 / 3.0 {
                DropZone::After
            } else {
                DropZone::Onto
            }
        } else if t < 0.5 {
            DropZone::Before
        } else {
            DropZone::After
        }
    }

    /// Nudge a scroll area while a drag hovers near its top or bottom
    /// edge. Call once per frame after `ScrollArea::show`.
    fn autoscroll_while_dragging<R>(
        ctx: &egui::Context,
        output: &egui::scroll_area::ScrollAreaOutput<R>,
        dragging: bool,
        next_offset: &mut Option<f32>,
    ) {
        if !dragging {
            return;
        }
        let Some(p) = ctx.pointer_interact_pos() else {
            return;
        };
        let view = output.inner_rect;
        if view.height() <= 0.0 {
            return;
        }
        let margin = 48.0;
        let speed = 14.0;
        let mut dy = 0.0;
        if p.y >= view.top() - margin && p.y < view.top() + margin {
            let t = 1.0 - ((p.y - view.top()) / margin).clamp(0.0, 1.0);
            dy = -speed * t;
        } else if p.y <= view.bottom() + margin && p.y > view.bottom() - margin {
            let t = 1.0 - ((view.bottom() - p.y) / margin).clamp(0.0, 1.0);
            dy = speed * t;
        } else {
            return;
        }
        let max = (output.content_size.y - view.height()).max(0.0);
        let current = output.state.offset().y;
        let next = (current + dy).clamp(0.0, max);
        if (next - current).abs() > f32::EPSILON {
            // `State::offset()` is a copy and there is no setter, so the
            // target is handed to the ScrollArea on the next frame.
            *next_offset = Some(next);
            ctx.request_repaint();
        }
    }

    /// Whether `dragged` may move under `new_parent` at all (same
    /// section, no cycles). Position no-ops are decided by the caller.
    fn can_move_group(&self, dragged: usize, new_parent: Option<usize>) -> bool {
        let n = self.groups.len();
        if dragged >= n {
            return false;
        }
        let section = self.groups[dragged].section;
        if let Some(p) = new_parent {
            if p >= n || self.groups[p].section != section {
                return false;
            }
            if self.is_group_descendant(dragged, p) {
                return false;
            }
        }
        true
    }

    /// Drop position for the sibling gaps around a visible row: the row's
    /// parent and the index there. `after` = gap below the row.
    /// `None` when the drop is invalid or would change nothing.
    fn group_sibling_target(
        &self,
        section: Section,
        over: usize,
        dragged: usize,
        after: bool,
    ) -> Option<(Option<usize>, usize)> {
        if over == dragged {
            return None;
        }
        let dg = self.groups.get(dragged)?;
        if dg.section != section {
            return None;
        }
        let og = self.groups.get(over)?;
        if og.section != section {
            return None;
        }
        let parent = og.parent;
        let remaining: Vec<usize> = self
            .group_children(section, parent)
            .into_iter()
            .filter(|c| *c != dragged)
            .collect();
        let pos = remaining.iter().position(|c| *c == over)?;
        let k = if after { pos + 1 } else { pos };
        if dg.parent == parent {
            let cur = self.group_children(section, parent);
            if cur.iter().position(|i| *i == dragged) == Some(k) {
                return None;
            }
        }
        Some((parent, k))
    }

    /// Drop position for nesting into a visible row: the row as parent,
    /// appended last. `None` when invalid (self, descendant, wrong
    /// section) or a no-op (already the last child).
    fn group_nest_target(
        &self,
        section: Section,
        over: usize,
        dragged: usize,
    ) -> Option<(Option<usize>, usize)> {
        if over == dragged || self.is_group_descendant(dragged, over) {
            return None;
        }
        let dg = self.groups.get(dragged)?;
        let og = self.groups.get(over)?;
        if dg.section != section || og.section != section {
            return None;
        }
        let kids: Vec<usize> = self
            .group_children(section, Some(over))
            .into_iter()
            .filter(|c| *c != dragged)
            .collect();
        if dg.parent == Some(over)
            && self.group_children(section, Some(over)).last() == Some(&dragged)
        {
            return None;
        }
        Some((Some(over), kids.len()))
    }

    /// Move a group to `new_parent` at `new_index` (among the new
    /// parent's children after removal). Stays in the same section;
    /// rejects drops onto itself or its own descendants. Returns whether
    /// anything changed.
    fn move_group(&mut self, dragged: usize, new_parent: Option<usize>, new_index: usize) -> bool {
        let n = self.groups.len();
        if dragged >= n {
            return false;
        }
        let section = self.groups[dragged].section;
        if !self.can_move_group(dragged, new_parent) {
            return false;
        }
        // Current children of the target parent, minus the dragged group.
        let mut siblings: Vec<usize> = self
            .group_children(section, new_parent)
            .into_iter()
            .filter(|i| *i != dragged)
            .collect();
        let k = new_index.min(siblings.len());
        // No-op when the order would not change.
        let current: Vec<usize> = self.group_children(section, new_parent);
        if current.iter().position(|i| *i == dragged) == Some(k)
            && self.groups[dragged].parent == new_parent
        {
            return false;
        }
        // Structural moves (new parent) count for sync; pure reorders don't.
        let reparented = self.groups[dragged].parent != new_parent;
        siblings.insert(k, dragged);
        // New global order: depth-first per section, sections in first-seen
        // order, so parents always precede their children.
        let mut section_order: Vec<Section> = Vec::new();
        for g in &self.groups {
            if !section_order.contains(&g.section) {
                section_order.push(g.section);
            }
        }
        // New child lists: everything keeps vec order except the target
        // parent, which uses `siblings`.
        let mut children_of: std::collections::HashMap<Option<usize>, Vec<usize>> =
            std::collections::HashMap::new();
        for (idx, group) in self.groups.iter().enumerate() {
            if idx == dragged {
                continue;
            }
            children_of.entry(group.parent).or_default().push(idx);
        }
        // Siblings computed above are already in the right order for the
        // target parent within its section; splice per section below.
        let mut new_order: Vec<usize> = Vec::with_capacity(n);
        // Depth-first walk emitting the new order.
        fn walk(
            app: &WritingApp,
            children_of: &std::collections::HashMap<Option<usize>, Vec<usize>>,
            siblings: &[usize],
            new_parent: Option<usize>,
            section: Section,
            dragged: usize,
            out: &mut Vec<usize>,
        ) {
            // Roots of this section in vec order, with the dragged group
            // placed per `siblings` when the target parent is top level.
            let mut roots: Vec<usize> = children_of
                .get(&None)
                .map(|v| {
                    v.iter()
                        .copied()
                        .filter(|i| app.groups[*i].section == section && *i != dragged)
                        .collect()
                })
                .unwrap_or_default();
            if new_parent.is_none() {
                roots = siblings
                    .iter()
                    .copied()
                    .filter(|i| app.groups[*i].section == section)
                    .collect();
                // Keep any same-section roots somehow missing (shouldn't happen).
                for i in children_of.get(&None).cloned().unwrap_or_default() {
                    if app.groups[i].section == section && i != dragged && !roots.contains(&i) {
                        roots.push(i);
                    }
                }
            }
            // Recurse with an explicit stack to keep borrowck simple.
            let mut stack: Vec<usize> = roots.into_iter().rev().collect();
            // Child lists per parent for this section.
            while let Some(gi) = stack.pop() {
                out.push(gi);
                let mut kids: Vec<usize> = if Some(gi) == new_parent {
                    siblings
                        .iter()
                        .copied()
                        .filter(|i| app.groups[*i].section == section)
                        .collect()
                } else {
                    children_of
                        .get(&Some(gi))
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|i| *i != dragged)
                        .collect()
                };
                // A moved group keeps its own children: reattach them here.
                if gi == dragged {
                    kids = children_of.get(&Some(dragged)).cloned().unwrap_or_default();
                }
                for k in kids.into_iter().rev() {
                    stack.push(k);
                }
            }
        }
        for sec in section_order {
            if sec == section {
                walk(
                    self,
                    &children_of,
                    &siblings,
                    new_parent,
                    sec,
                    dragged,
                    &mut new_order,
                );
            } else {
                // Other sections keep exact vec order (depth-first equals
                // vec order for untouched trees).
                let mut stack: Vec<usize> = self
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.section == sec && g.parent.is_none())
                    .map(|(i, _)| i)
                    .rev()
                    .collect();
                while let Some(gi) = stack.pop() {
                    new_order.push(gi);
                    let mut kids: Vec<usize> = self
                        .groups
                        .iter()
                        .enumerate()
                        .filter(|(_, g)| g.section == sec && g.parent == Some(gi))
                        .map(|(i, _)| i)
                        .rev()
                        .collect();
                    stack.append(&mut kids);
                }
            }
        }
        if new_order.len() != n {
            return false;
        }
        // old -> new index map.
        let mut old_to_new = vec![0usize; n];
        for (new_g, old_g) in new_order.iter().enumerate() {
            old_to_new[*old_g] = new_g;
        }
        let mut reordered: Vec<Option<Group>> = (0..n).map(|_| None).collect();
        for (new_g, old_g) in new_order.iter().enumerate() {
            reordered[new_g] = Some(std::mem::replace(
                &mut self.groups[*old_g],
                Group {
                    id: new_group_id(),
                    modified: SystemTime::now(),
                    name: String::new(),
                    section,
                    expanded: true,
                    parent: None,
                },
            ));
        }
        self.groups = reordered.into_iter().map(|o| o.unwrap()).collect();
        let remap = |i: usize| if i < n { old_to_new[i] } else { i };
        for group in self.groups.iter_mut() {
            if let Some(p) = group.parent {
                group.parent = Some(remap(p));
            }
        }
        // The moved group gets its new parent (in new indices).
        let new_gi = old_to_new[dragged];
        self.groups[new_gi].parent = new_parent.map(remap);
        if reparented {
            self.groups[new_gi].modified = SystemTime::now();
        }
        for sheet in self.sheets.iter_mut() {
            if let Some(g) = sheet.group {
                sheet.group = Some(remap(g));
            }
        }
        if let SidebarSelection::Group(g) = self.selection {
            self.selection = SidebarSelection::Group(remap(g));
        }
        // Dropping onto a group reveals the result.
        if let Some(p) = self.groups[new_gi].parent {
            if let Some(gr) = self.groups.get_mut(p) {
                gr.expanded = true;
            }
        }
        let name = self.groups[new_gi].name.clone();
        self.status = format!("Moved {name}");
        self.save_library();
        true
    }
    /// Browser build: sync sections don't exist on web (the library is
    /// local to the browser), so only Documents is ever shown.
    fn visible_sections() -> Vec<Section> {
        if cfg!(target_arch = "wasm32") {
            return vec![Section::Documents];
        }
        let mut sections = vec![Section::Documents];
        if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
            sections.push(Section::ICloud);
        }
        sections.push(Section::GoogleDrive);
        sections
    }

    /// Add a starter project's groups and sheets to the library, then open
    /// its first sheet. Templates are ordinary content, not a special mode.
    fn create_from_template(&mut self, key: &str) {
        let Some(template) = project_templates().into_iter().find(|t| t.key == key) else {
            return;
        };
        let mut first_child: Option<usize> = None;
        let mut first_sheet: Option<usize> = None;
        let now = SystemTime::now();
        // One new top-level group holds the template; its starter groups
        // become children, so the base library stays uncluttered.
        let mut root_name = template.name.to_string();
        let mut n = 1;
        while self.groups.iter().any(|g| {
            g.section == Section::Documents
                && g.parent.is_none()
                && g.name.eq_ignore_ascii_case(&root_name)
        }) {
            n += 1;
            root_name = format!("{} {n}", template.name);
        }
        self.groups.push(Group {
            id: new_group_id(),
            modified: now,
            name: root_name,
            section: Section::Documents,
            expanded: true,
            parent: None,
        });
        let root = self.groups.len() - 1;
        for group in template.groups {
            let name = group.name.to_string();
            self.groups.push(Group {
                id: new_group_id(),
                modified: now,
                name,
                section: Section::Documents,
                expanded: true,
                parent: Some(root),
            });
            let gi = self.groups.len() - 1;
            first_child.get_or_insert(gi);
            for sheet in group.sheets {
                let content = if sheet.content.trim_start().starts_with('#') {
                    sheet.content.to_string()
                } else {
                    format!("# {}\n\n{}", sheet.title, sheet.content)
                };
                self.sheets.push(Sheet {
                    id: new_sheet_id(),
                    conflict_of: None,
                    section: Section::Documents,
                    content,
                    group: Some(gi),
                    trashed: false,
                    modified: now,
                    material: false,
                    favorite: false,
                    keywords: Vec::new(),
                });
                let si = self.sheets.len() - 1;
                if let Some(id) = self.sheets.get(si).map(|s| s.id.clone()) {
                    self.created_dates.insert(id, now);
                }
                first_sheet.get_or_insert(si);
            }
        }
        if let Some(gi) = first_child {
            self.selection = SidebarSelection::Group(gi);
        } else {
            self.selection = SidebarSelection::Group(root);
        }
        if let Some(si) = first_sheet {
            self.selected_sheet = si;
            self.selected_sheets = vec![si];
        }
        self.pane_focus = PaneFocus::Sheets;
        self.ensure_visible_selection();
        // Starter content was not typed today: move the metric baseline so
        // it does not inflate today's words-written count.
        self.last_counted_words = Some(self.total_library_words());
        self.status = format!("Created the {} template", template.name);
        self.save_library();
    }

    /// Starter-project picker. Choosing a template appends its groups and
    /// sheets to the library (nothing existing is replaced).
    fn show_template_popup(&mut self, ctx: &egui::Context) {
        if !self.templates_open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<&'static str> = None;
        egui::Window::new("New from template")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(560.0, 460.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                ui.label(
                    RichText::new("Add a starter set of groups and sheets to this library")
                        .small()
                        .color(self.theme.text_dim()),
                );
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for template in project_templates() {
                            egui::Frame::new()
                                .fill(self.theme.bg_sheets())
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(12, 9))
                                .outer_margin(egui::Margin::symmetric(2, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(template.icon)
                                                .size(20.0)
                                                .color(self.theme.accent()),
                                        );
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(template.name)
                                                    .strong()
                                                    .size(14.0)
                                                    .color(self.theme.text_bright()),
                                            );
                                            ui.label(
                                                RichText::new(template.description)
                                                    .size(10.5)
                                                    .color(self.theme.text_faint()),
                                            );
                                            let sheet_count: usize = template
                                                .groups
                                                .iter()
                                                .map(|g| g.sheets.len())
                                                .sum();
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} groups · {sheet_count} sheets",
                                                    template.groups.len()
                                                ))
                                                .size(9.5)
                                                .color(self.theme.text_dim()),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(egui::Button::new("Use template"))
                                                    .clicked()
                                                {
                                                    chosen = Some(template.key);
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });
            });
        if let Some(key) = chosen {
            self.templates_open = false;
            self.create_from_template(key);
        }
        if !open {
            self.templates_open = false;
        }
    }

    /// Create a sheet in the group implied by the current selection.
    fn create_sheet(&mut self) {
        let g = self.default_group();
        let n = self.sheets.len() + 1;
        self.sheets.push(Sheet {
            section: self
                .groups
                .get(g)
                .map(|gr| gr.section)
                .unwrap_or(Section::Documents),
            id: new_sheet_id(),
            conflict_of: None,
            content: format!("# Sheet {n}\n\nStart writing...\n"),
            group: Some(g),
            trashed: false,
            modified: SystemTime::now(),

            material: false,

            favorite: false,
            keywords: Vec::new(),
        });
        self.selected_sheet = self.sheets.len() - 1;
        self.selected_sheets = vec![self.selected_sheet];
        if let Some(id) = self.sheets.get(self.selected_sheet).map(|s| s.id.clone()) {
            self.created_dates.insert(id, SystemTime::now());
        }
        if let Some(gr) = self.groups.get_mut(g) {
            gr.expanded = true;
        }
        let title = Self::inferred_title(&self.sheets[self.selected_sheet].content);
        self.selection = SidebarSelection::Sheet(self.selected_sheet);
        self.status = format!("Created {title}");
        self.save_library();
    }

    /// Move a sheet to the trash, keeping the selection on something visible.
    fn trash_sheet(&mut self, idx: usize) {
        let group = self.sheets.get(idx).and_then(|s| s.group);
        if let Some(sheet) = self.sheets.get_mut(idx) {
            if sheet.trashed {
                return;
            }
            sheet.trashed = true;
            let title = Self::inferred_title(&sheet.content);
            self.status = format!("Moved {title} to Trash");
        } else {
            return;
        }
        // Move selection off the trashed sheet, otherwise it would stay
        // visible with a dead trash button.
        self.selected_sheets.retain(|i| *i != idx);
        if self.selection == SidebarSelection::Sheet(idx) {
            self.selection = group
                .filter(|g| *g < self.groups.len())
                .map(SidebarSelection::Group)
                .unwrap_or(SidebarSelection::Filter(SmartFilter::All));
        }
        if self.selected_sheet == idx {
            self.selected_sheet = self.selected_sheets.first().copied().unwrap_or(usize::MAX);
        }
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Restore a trashed sheet to its group.
    fn restore_sheet(&mut self, idx: usize) {
        if let Some(sheet) = self.sheets.get_mut(idx) {
            if !sheet.trashed {
                return;
            }
            sheet.trashed = false;
            let title = Self::inferred_title(&sheet.content);
            self.status = format!("Restored {title}");
        } else {
            return;
        }
        // Jump to the restored sheet so it is visible in its group.
        if idx < self.sheets.len() {
            self.selection = SidebarSelection::Sheet(idx);
            self.selected_sheet = idx;
            self.selected_sheets = vec![idx];
        }
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Permanently delete a sheet.
    fn delete_sheet_forever(&mut self, idx: usize) {
        if idx >= self.sheets.len() {
            return;
        }
        let title = Self::inferred_title(&self.sheets[idx].content);
        let group = self.sheets[idx].group;
        let removed = self.sheets.remove(idx);
        // Sync must not resurrect it on another device.
        if !self.tombstones.iter().any(|t| t.id == removed.id) {
            self.tombstones.push(Tombstone {
                id: removed.id,
                section: removed.section,
            });
        }
        self.status = format!("Deleted {title} forever");
        self.remap_after_remove(idx, group);
        self.forget_history_above(idx);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Permanently delete everything in the trash.
    fn empty_trash(&mut self) {
        let n = self.sheets.iter().filter(|s| s.trashed).count();
        // Tombstone first so sync drops (never resurrects) these elsewhere.
        for s in self.sheets.iter().filter(|s| s.trashed) {
            if !self.tombstones.iter().any(|t| t.id == s.id) {
                self.tombstones.push(Tombstone {
                    id: s.id.clone(),
                    section: s.section,
                });
            }
        }
        // Old index -> new index (None = removed).
        let map: Vec<Option<usize>> = {
            let mut kept = 0usize;
            self.sheets
                .iter()
                .map(|s| {
                    if s.trashed {
                        None
                    } else {
                        let m = Some(kept);
                        kept += 1;
                        m
                    }
                })
                .collect()
        };
        self.sheets.retain(|s| !s.trashed);
        let remap = |i: usize| map.get(i).copied().flatten();
        if n > 0 {
            // History follows the same remap; trashed sheets lose theirs.
            let mut history = std::collections::HashMap::new();
            for (k, v) in self.history.drain() {
                if let Some(nk) = remap(k) {
                    history.insert(nk, v);
                }
            }
            self.history = history;
            self.save_history();
        }
        self.selected_sheets = self
            .selected_sheets
            .iter()
            .filter_map(|i| remap(*i))
            .collect();
        self.selected_sheet = remap(self.selected_sheet).unwrap_or(usize::MAX);
        if let SidebarSelection::Sheet(s) = self.selection {
            match remap(s) {
                Some(ns) => self.selection = SidebarSelection::Sheet(ns),
                None => {
                    self.selection = SidebarSelection::Filter(SmartFilter::Trash);
                }
            }
        }
        self.status = if n == 0 {
            "Trash is already empty".to_string()
        } else {
            format!(
                "Emptied the trash ({n} {})",
                if n == 1 { "sheet" } else { "sheets" }
            )
        };
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Confirmation modal for irreversible deletion. Deleting a sheet or
    /// emptying the trash also drops its snapshots, so both actions get an
    /// explicit confirmation instead of firing from a single click.
    fn show_confirm_delete(&mut self, ctx: &egui::Context) {
        let Some(target) = self.confirm_delete.take() else {
            return;
        };
        let (heading, body, action) = match &target {
            ConfirmDelete::SheetForever(id) => {
                let name = self
                    .sheets
                    .iter()
                    .find(|s| &s.id == id)
                    .map(|s| Self::inferred_title(&s.content))
                    .unwrap_or_else(|| "This sheet".to_string());
                (
                    "Delete forever?",
                    format!(
                        "“{name}” and its saved snapshots will be permanently deleted. \
                         This cannot be undone."
                    ),
                    "Delete forever",
                )
            }
            ConfirmDelete::EmptyTrash => {
                let n = self.sheets.iter().filter(|s| s.trashed).count();
                (
                    "Empty the Trash?",
                    format!(
                        "{n} {} and their saved snapshots will be permanently deleted. \
                         This cannot be undone.",
                        if n == 1 { "sheet" } else { "sheets" }
                    ),
                    "Empty Trash",
                )
            }
        };
        let mut state: Option<bool> = None; // Some(true) = confirmed
        let resp = egui::Modal::new(egui::Id::new("confirm-delete")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(RichText::new(heading).strong().size(15.0));
            ui.add_space(6.0);
            ui.label(RichText::new(body).size(11.5));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    state = Some(false);
                }
                if ui
                    .button(RichText::new(action).color(Color32::from_rgb(0xd0, 0x4a, 0x4a)))
                    .clicked()
                {
                    state = Some(true);
                }
            });
        });
        let cancelled = resp.backdrop_response.clicked()
            || (state.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        match state {
            Some(true) => match target {
                ConfirmDelete::SheetForever(id) => {
                    if let Some(idx) = self.sheets.iter().position(|s| s.id == id) {
                        if self.sheets[idx].trashed {
                            self.delete_sheet_forever(idx);
                        } else {
                            self.status = "That sheet is no longer in the Trash".to_string();
                        }
                    }
                }
                ConfirmDelete::EmptyTrash => self.empty_trash(),
            },
            Some(false) => {}
            None if !cancelled => self.confirm_delete = Some(target),
            None => {}
        }
    }

    /// Keep `selected_sheet` pointing at something visible, if possible.
    fn ensure_visible_selection(&mut self) {
        let visible = self.visible_sheets();
        self.selected_sheets.retain(|i| visible.contains(i));
        if !visible.contains(&self.selected_sheet) {
            self.selected_sheet = self
                .selected_sheets
                .first()
                .copied()
                .or_else(|| visible.first().copied())
                .unwrap_or(0);
        }
        if self.selected_sheets.is_empty() && visible.contains(&self.selected_sheet) {
            self.selected_sheets = vec![self.selected_sheet];
        }
    }

    /// Sheets the editor works on: the multi-selection when it names valid
    /// sheets, else the focused sheet. Material sheets are included, so they
    /// can still be opened, edited, searched, and snapshotted.
    fn editor_targets(&self) -> Vec<usize> {
        let valid: Vec<usize> = self
            .selected_sheets
            .iter()
            .copied()
            .filter(|i| *i < self.sheets.len())
            .collect();
        if valid.is_empty() {
            if self.selected_sheet < self.sheets.len() {
                vec![self.selected_sheet]
            } else {
                vec![]
            }
        } else {
            valid
        }
    }

    /// Open or close the two-editor split view. Opening picks another
    /// visible sheet for the secondary pane; a single-sheet library cannot
    /// split (the two editors would share one text buffer and cursor).
    fn toggle_split(&mut self) {
        if self.split_open {
            self.split_open = false;
            self.split_sheet = None;
            self.status = "Closed the split editor".to_string();
            return;
        }
        let candidate = self
            .visible_sheets()
            .into_iter()
            .find(|i| *i != self.selected_sheet && !self.sheets[*i].trashed)
            .or_else(|| {
                self.sheets
                    .iter()
                    .enumerate()
                    .find(|(i, s)| *i != self.selected_sheet && !s.trashed)
                    .map(|(i, _)| i)
            });
        match candidate {
            Some(sheet) => {
                self.split_open = true;
                self.split_sheet = Some(sheet);
                self.status = "Split editor: choose a sheet in the second pane".to_string();
            }
            None => {
                self.status = "Open a second sheet before splitting the editor".to_string();
            }
        }
    }

    /// One pane of the split editor: header, optional sheet picker, and its
    /// own scroll state. `active` paints the accent border around the pane
    /// that currently owns the keyboard.
    fn split_editor_pane(
        &mut self,
        ui: &mut egui::Ui,
        sel: Option<usize>,
        secondary: bool,
        active: bool,
    ) {
        let stroke = if active {
            egui::Stroke::new(1.5, self.theme.accent())
        } else {
            egui::Stroke::new(1.0, self.theme.bg_sheets_header())
        };
        egui::Frame::new()
            .fill(self.theme.bg_app())
            .stroke(stroke)
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(6, 6))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal(|ui| {
                    let title = sel
                        .and_then(|s| self.sheets.get(s))
                        .map(|s| Self::inferred_title(&s.content))
                        .unwrap_or_else(|| "Choose a sheet".to_string());
                    if secondary {
                        let candidates: Vec<(usize, String)> = self
                            .sheets
                            .iter()
                            .enumerate()
                            .filter(|(i, s)| !s.trashed && Some(*i) != Some(self.selected_sheet))
                            .map(|(i, s)| (i, Self::inferred_title(&s.content)))
                            .collect();
                        egui::ComboBox::from_id_salt(("split-sheet-picker",))
                            .selected_text(RichText::new(title).size(13.0))
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for (idx, name) in &candidates {
                                    if ui.selectable_label(sel == Some(*idx), name).clicked() {
                                        self.split_sheet = Some(*idx);
                                    }
                                }
                            });
                    } else {
                        ui.label(
                            RichText::new(title)
                                .size(13.0)
                                .strong()
                                .color(self.theme.text_bright()),
                        );
                        ui.label(
                            RichText::new("Primary")
                                .size(9.0)
                                .color(self.theme.text_faint()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(icon::X)
                                            .size(12.0)
                                            .color(self.theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Close the split editor")
                                .clicked()
                            {
                                self.split_open = false;
                                self.split_sheet = None;
                            }
                            let orient = if self.split_side_by_side {
                                icon::ROWS
                            } else {
                                icon::COLUMNS
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(orient)
                                            .size(12.0)
                                            .color(self.theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(if self.split_side_by_side {
                                    "Stack the editors"
                                } else {
                                    "Place the editors side by side"
                                })
                                .clicked()
                            {
                                self.split_side_by_side = !self.split_side_by_side;
                            }
                        } else {
                            ui.label(
                                RichText::new(if active { "Active" } else { "" })
                                    .size(9.0)
                                    .color(self.theme.accent()),
                            );
                        }
                    });
                });
                ui.separator();
                if let Some(sel) = sel {
                    egui::ScrollArea::vertical()
                        .id_salt(("split-scroll", sel, secondary))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                // Gutter for the heading `#` margin markers,
                                // which draw left of the text origin.
                                ui.add_space(34.0);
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
                        });
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("Pick a sheet for the second pane.")
                                .small()
                                .color(self.theme.text_dim()),
                        );
                    });
                }
            });
    }

    /// Two-editor split: side by side or stacked, each pane with its own
    /// scroll area and text cursor. The accent border marks the pane that
    /// currently has keyboard focus.
    fn show_split_editors(&mut self, ui: &mut egui::Ui) {
        if self.selected_sheet >= self.sheets.len() {
            self.split_open = false;
            return;
        }
        let primary = self.selected_sheet;
        let secondary = self
            .split_sheet
            .filter(|i| *i < self.sheets.len() && *i != primary && !self.sheets[*i].trashed);
        if self.split_sheet != secondary {
            self.split_sheet = secondary;
        }
        let primary_focus = ui
            .ctx()
            .memory(|m| m.has_focus(self.editor_widget_id(primary)));
        let secondary_focus =
            secondary.is_some_and(|s| ui.ctx().memory(|m| m.has_focus(self.editor_widget_id(s))));
        let any_focus = primary_focus || secondary_focus;
        let primary_active = if any_focus { primary_focus } else { true };
        let avail = ui.available_size();
        if self.split_side_by_side {
            let gap = 10.0;
            let side = 10.0;
            let w = ((avail.x - gap - side * 2.0) / 2.0).max(180.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.add_space(side);
                ui.allocate_ui_with_layout(
                    Vec2::new(w, avail.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.split_editor_pane(ui, Some(primary), false, primary_active),
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(w, avail.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.split_editor_pane(ui, secondary, true, secondary_focus),
                );
            });
        } else {
            let side = 10.0;
            let h = ((avail.y - 10.0) / 2.0).max(140.0);
            let w = (avail.x - side * 2.0).max(180.0);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.allocate_ui_with_layout(
                    Vec2::new(w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.split_editor_pane(ui, Some(primary), false, primary_active),
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.allocate_ui_with_layout(
                    Vec2::new(w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.split_editor_pane(ui, secondary, true, secondary_focus),
                );
            });
        }
    }

    /// Sheets exports, statistics, goals, and presentation operate on:
    /// the editor selection without material sheets.
    fn export_targets(&self) -> Vec<usize> {
        self.editor_targets()
            .into_iter()
            .filter(|i| self.sheets.get(*i).map(|s| !s.material).unwrap_or(false))
            .collect()
    }

    fn is_selected(&self, idx: usize) -> bool {
        if self.selected_sheets.is_empty() {
            idx == self.selected_sheet
        } else {
            self.selected_sheets.contains(&idx)
        }
    }

    /// Sheet the style sidebar and grammar popup work on: the focused
    /// export target, falling back to the first one.
    fn grammar_focused_sheet(&self) -> Option<usize> {
        let targets = self.editor_targets();
        if targets.is_empty() {
            return None;
        }
        if targets.contains(&self.selected_sheet) {
            Some(self.selected_sheet)
        } else {
            Some(targets[0])
        }
    }

    /// Queue a background re-lint of `sel` when its content changed.
    /// Never blocks: a sheet with no cached pass lints right away on the
    /// worker, while edited sheets wait one idle second so typing (and
    /// big pastes) stay smooth and squiggles lag words, not letters.
    /// Split out so it can borrow sheets and grammar state separately.
    fn refresh_grammar_for_sheets(sheets: &[Sheet], grammar: &mut GrammarState, sel: usize) {
        // Browser build: threads don't exist on wasm, so lint synchronously
        // in the frame instead of queueing to the background worker. The
        // debounce below still applies; Harper itself is fast enough that
        // one sheet per idle frame stays smooth.
        if cfg!(target_arch = "wasm32") {
            Self::lint_grammar_sync(sheets, grammar, sel);
            return;
        }
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            grammar.pending.remove(&sel);
            grammar.inflight.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            grammar.pending.remove(&sel);
            return;
        }
        // Collect finished background lints. Only results matching the
        // current content hash and generation land in the cache; older
        // ones are stale and drop.
        if let Some(worker) = grammar.worker.as_ref() {
            while let Ok(res) = worker.results.try_recv() {
                grammar.inflight.remove(&res.sheet);
                if res.generation != grammar.generation {
                    continue;
                }
                if let Some(current) = sheets.get(res.sheet) {
                    if Self::hash_bytes(current.content.as_bytes()) == res.hash {
                        grammar.cache.insert(
                            res.sheet,
                            CachedLint {
                                hash: res.hash,
                                issues: res.issues,
                            },
                        );
                        grammar.pending.remove(&res.sheet);
                    }
                }
            }
            if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
                grammar.pending.remove(&sel);
                return;
            }
        }
        // This exact content is already queued or running.
        if grammar.inflight.get(&sel) == Some(&hash) {
            return;
        }
        // Debounce: the pending clock resets on every change, so it
        // measures one full idle second since typing stopped.
        let now = Instant::now();
        let last_change = match grammar.pending.entry(sel) {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if o.get().hash != hash {
                    o.insert(PendingLint {
                        hash,
                        last_change: now,
                    });
                    now
                } else {
                    o.get().last_change
                }
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(PendingLint {
                    hash,
                    last_change: now,
                });
                now
            }
        };
        if grammar.cache.contains_key(&sel) && now.duration_since(last_change) < GRAMMAR_IDLE {
            return;
        }
        let worker = grammar.worker.get_or_insert_with(|| {
            let (job_tx, job_rx) = std::sync::mpsc::channel::<LintJob>();
            let (res_tx, res_rx) = std::sync::mpsc::channel::<LintResult>();
            std::thread::spawn(move || Self::grammar_worker_loop(job_rx, res_tx));
            GrammarWorker {
                jobs: job_tx,
                results: res_rx,
            }
        });
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let job = LintJob {
            sheet: sel,
            hash,
            generation: grammar.generation,
            dialect: grammar.dialect,
            language: grammar.language.clone(),
            text: sheet.content.clone(),
            words: grammar::effective_words(&adds, &removes),
            ignored: grammar.ignored.clone(),
        };
        if worker.jobs.send(job).is_ok() {
            grammar.inflight.insert(sel, hash);
        } else {
            // Worker died; drop it so the next frame rebuilds it.
            grammar.worker = None;
        }
    }

    /// The checker for a language. English keeps Harper (its curated grammar
    /// and the chosen spelling variety); any other tag goes to craft-proof,
    /// which checks with an installed Hunspell dictionary (or reports that
    /// there is none).
    fn grammar_checker(
        words: &std::collections::BTreeSet<String>,
        dialect: SpellDialect,
        language: &str,
    ) -> grammar::Checker {
        let tag = language.trim();
        if tag.is_empty() || tag.to_ascii_lowercase().starts_with("en") {
            grammar::Checker::new(words, dialect.harper())
        } else {
            grammar::Checker::new_proof(words, craft_proof::ProofLang::from_tag(Some(tag)))
        }
    }

    /// Background lint loop for [`GrammarState::worker`]: owns one checker,
    /// rebuilding it only when the dictionary, variety or language changes.
    /// Jobs run strictly in order so every send gets its result and the
    /// main thread's hash/generation checks stay decisive.
    fn grammar_worker_loop(
        jobs: std::sync::mpsc::Receiver<LintJob>,
        results: std::sync::mpsc::Sender<LintResult>,
    ) {
        let mut checker: Option<grammar::Checker> = None;
        let mut built_for: u64 = 0;
        let mut built_dialect = SpellDialect::American;
        let mut built_language = String::new();
        while let Ok(job) = jobs.recv() {
            let fingerprint = grammar::dictionary_fingerprint(&job.words);
            let active = match checker.as_mut() {
                Some(c)
                    if built_for == fingerprint
                        && built_dialect == job.dialect
                        && built_language == job.language =>
                {
                    c
                }
                _ => {
                    checker = Some(Self::grammar_checker(
                        &job.words,
                        job.dialect,
                        &job.language,
                    ));
                    built_for = fingerprint;
                    built_dialect = job.dialect;
                    built_language = job.language.clone();
                    checker.as_mut().expect("just built")
                }
            };
            let issues = active.lint(&job.text, &job.ignored);
            let res = LintResult {
                sheet: job.sheet,
                hash: job.hash,
                generation: job.generation,
                issues,
            };
            if results.send(res).is_err() {
                break;
            }
        }
    }

    /// Synchronous lint for tests: the same result as the worker path,
    /// but immediate and deterministic (no debounce, no threads).
    #[cfg(test)]
    fn lint_grammar_for_tests(sheets: &[Sheet], grammar: &mut GrammarState, sel: usize) {
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            return;
        }
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let words = grammar::effective_words(&adds, &removes);
        let mut checker = Self::grammar_checker(&words, grammar.dialect, &grammar.language);
        let issues = checker.lint(&sheet.content, &grammar.ignored);
        grammar.cache.insert(sel, CachedLint { hash, issues });
    }

    /// Synchronous lint for the browser build: same result as the worker
    /// path, but immediate (no threads on wasm). Debounced by the caller:
    /// sheets with a fresh cache hit return at once, and edited sheets wait
    /// one idle second like native.
    fn lint_grammar_sync(sheets: &[Sheet], grammar: &mut GrammarState, sel: usize) {
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            grammar.pending.remove(&sel);
            grammar.inflight.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            grammar.pending.remove(&sel);
            return;
        }
        // Debounce: the pending clock resets on every change, so it
        // measures one full idle second since typing stopped.
        let now = Instant::now();
        let last_change = match grammar.pending.entry(sel) {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if o.get().hash != hash {
                    o.insert(PendingLint {
                        hash,
                        last_change: now,
                    });
                    now
                } else {
                    o.get().last_change
                }
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(PendingLint {
                    hash,
                    last_change: now,
                });
                now
            }
        };
        if grammar.cache.contains_key(&sel) && now.duration_since(last_change) < GRAMMAR_IDLE {
            return;
        }
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let words = grammar::effective_words(&adds, &removes);
        let mut checker = Self::grammar_checker(&words, grammar.dialect, &grammar.language);
        let issues = checker.lint(&sheet.content, &grammar.ignored);
        grammar.cache.insert(sel, CachedLint { hash, issues });
        grammar.pending.remove(&sel);
    }

    /// Cached lint issues for one sheet, split by surface.
    fn grammar_inline_issues(grammar: &GrammarState, sel: usize) -> Vec<grammar::Issue> {
        grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind != grammar::IssueKind::Style)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn grammar_style_issues(grammar: &GrammarState, sel: usize) -> Vec<grammar::Issue> {
        grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind == grammar::IssueKind::Style)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Wavy underline segments for one char range, in screen space.
    /// Multi-row spans underline each overlapped row; rows are clamped to
    /// the span's start/end carets so whitespace isn't painted.
    fn grammar_underline(
        galley: &egui::Galley,
        galley_pos: egui::Pos2,
        start: usize,
        end: usize,
    ) -> Vec<(egui::Pos2, egui::Pos2)> {
        use egui::text::CCursor;
        let end = end.max(start);
        let start_c = galley.layout_from_cursor(CCursor::new(start));
        let end_c = galley.layout_from_cursor(CCursor::new(end));
        let (r0, r1) = (start_c.row, end_c.row);
        let mut out = Vec::new();
        for (ri, r) in galley.rows.iter().enumerate() {
            if ri < r0 || ri > r1 {
                continue;
            }
            let mut xs: Vec<f32> = r
                .glyphs
                .iter()
                .flat_map(|g| [g.pos.x, g.pos.x + g.advance_width])
                .collect();
            if xs.is_empty() {
                continue;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let row_left = xs[0];
            let row_right = xs[xs.len() - 1];
            let x0 = if ri == r0 {
                galley.pos_from_cursor(CCursor::new(start)).center().x
            } else {
                row_left
            };
            let x1 = if ri == r1 {
                galley.pos_from_cursor(CCursor::new(end)).center().x
            } else {
                row_right
            };
            let (x0, mut x1) = (x0.min(x1), x0.max(x1));
            if x1 - x0 < 3.0 {
                x1 = x0 + 3.0;
            }
            let y = galley_pos.y + r.rect().max.y - 2.0;
            out.push((
                egui::pos2(galley_pos.x + x0, y),
                egui::pos2(galley_pos.x + x1, y),
            ));
        }
        out
    }

    /// Shorten a suggestion label for the fix popup.
    fn truncate_suggestion(text: &str) -> String {
        const MAX: usize = 40;
        if text.chars().count() <= MAX {
            return text.to_string();
        }
        let mut out: String = text.chars().take(MAX - 1).collect();
        out.push('…');
        out
    }

    /// Whether covered text is a single dictionary-able word.
    fn is_single_word(text: &str) -> bool {
        let t = text.trim();
        !t.is_empty() && t.chars().count() <= 60 && !t.contains(char::is_whitespace)
    }

    /// Apply one suggestion to a sheet, move the caret past the fix, and
    /// save. Returns false when the span no longer applies.
    fn apply_grammar_suggestion(
        &mut self,
        ctx: &egui::Context,
        sel: usize,
        start: usize,
        end: usize,
        suggestion: &grammar::AppliedSuggestion,
    ) -> bool {
        let edit_id = self.editor_widget_id(sel);
        let Some(sheet) = self.sheets.get_mut(sel) else {
            return false;
        };
        let Some(next) = grammar::apply_at(&sheet.content, start, end, suggestion) else {
            return false;
        };
        let advance = match suggestion {
            grammar::AppliedSuggestion::Replace(t) => start + t.chars().count(),
            grammar::AppliedSuggestion::InsertAfter(t) => end + t.chars().count(),
            grammar::AppliedSuggestion::Remove => start,
        };
        sheet.content = next;
        sheet.modified = SystemTime::now();
        if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(advance),
                )));
            egui::TextEdit::store_state(ctx, edit_id, state);
            ctx.memory_mut(|m| m.request_focus(edit_id));
        }
        self.save_library();
        self.status = "Applied suggestion".to_string();
        true
    }

    /// Plain click: focus exactly one sheet.
    fn select_single_sheet(&mut self, idx: usize) {
        self.note_navigation(idx);
        self.select_single_sheet_raw(idx);
    }

    /// Record the sheet being left so Back can return to it. UUIDs keep
    /// history valid when sheets are reordered or merged.
    fn note_navigation(&mut self, idx: usize) {
        if idx == self.selected_sheet {
            return;
        }
        if let Some(id) = self.sheets.get(self.selected_sheet).map(|s| s.id.clone()) {
            self.nav_back.push(id);
            if self.nav_back.len() > 64 {
                self.nav_back.remove(0);
            }
            self.nav_forward.clear();
        }
    }

    fn select_single_sheet_raw(&mut self, idx: usize) {
        if idx >= self.sheets.len() {
            return;
        }
        // Keep the Favorites smart view while opening one of its sheets;
        // otherwise the act of selecting would jump to the sheet's group.
        let keep_favorites = matches!(
            self.selection,
            SidebarSelection::Filter(SmartFilter::Favorites)
        );
        self.selected_sheet = idx;
        self.selected_sheets = vec![idx];
        if !keep_favorites {
            self.selection = SidebarSelection::Sheet(idx);
        }
        if let Some(gr_idx) = self.sheets[idx].group {
            if let Some(gr) = self.groups.get_mut(gr_idx) {
                gr.expanded = true;
            }
        }
        let opened = Self::inferred_title(&self.sheets[idx].content);
        self.status = format!("Opened {opened}");
        self.ensure_visible_selection();
        self.schedule_save();
    }

    fn navigate_back(&mut self) {
        let current = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        while let Some(id) = self.nav_back.pop() {
            if let Some(idx) = self.sheets.iter().position(|s| s.id == id && !s.trashed) {
                if let Some(current) = current {
                    self.nav_forward.push(current);
                }
                self.selection = SidebarSelection::Sheet(idx);
                self.select_single_sheet_raw(idx);
                return;
            }
        }
    }

    fn navigate_forward(&mut self) {
        let current = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        while let Some(id) = self.nav_forward.pop() {
            if let Some(idx) = self.sheets.iter().position(|s| s.id == id && !s.trashed) {
                if let Some(current) = current {
                    self.nav_back.push(current);
                }
                self.selection = SidebarSelection::Sheet(idx);
                self.select_single_sheet_raw(idx);
                return;
            }
        }
    }

    /// Cmd/Ctrl-click: toggle one sheet in the multi-selection.
    fn toggle_sheet_selection(&mut self, idx: usize) {
        if idx >= self.sheets.len() {
            return;
        }
        if let Some(pos) = self.selected_sheets.iter().position(|i| *i == idx) {
            self.selected_sheets.remove(pos);
            if self.selected_sheets.is_empty() {
                // Never leave the editor with nothing to show.
                self.selected_sheets = vec![idx];
            }
            if self.selected_sheet == idx {
                self.selected_sheet = self.selected_sheets[0];
            }
        } else {
            self.selected_sheets.push(idx);
            self.selected_sheet = idx;
        }
        self.selection = SidebarSelection::Sheet(self.selected_sheet);
        if let Some(gr_idx) = self.sheets[idx].group {
            if let Some(gr) = self.groups.get_mut(gr_idx) {
                gr.expanded = true;
            }
        }
        self.status = Self::selection_status(&self.sheets, &self.selected_sheets);
        self.save_library();
    }

    /// Shift-click: select the visible range from the anchor to `idx`.
    fn extend_sheet_selection(&mut self, idx: usize) {
        if idx >= self.sheets.len() {
            return;
        }
        let visible = self.visible_sheets();
        let (Some(a), Some(b)) = (
            visible.iter().position(|i| *i == self.selected_sheet),
            visible.iter().position(|i| *i == idx),
        ) else {
            self.select_single_sheet(idx);
            return;
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.selected_sheets = visible[lo..=hi].to_vec();
        self.selected_sheet = idx;
        self.selection = SidebarSelection::Sheet(idx);
        self.status = Self::selection_status(&self.sheets, &self.selected_sheets);
        self.save_library();
    }

    /// Sheets that move with a drag starting on `dragged`: the whole
    /// multi-selection when the dragged sheet is part of it (in visible
    /// order), otherwise just the dragged sheet.
    fn move_block(&self, visible: &[usize], dragged: usize) -> Vec<usize> {
        let sel: Vec<usize> = self
            .selected_sheets
            .iter()
            .copied()
            .filter(|i| *i < self.sheets.len())
            .collect();
        if sel.contains(&dragged) {
            visible
                .iter()
                .copied()
                .filter(|i| sel.contains(i))
                .collect()
        } else {
            vec![dragged]
        }
    }

    /// New visible order after dropping `moving` before/after `over`
    /// (`None` = end of the list). Position only: groups and trash flags
    /// are untouched. Returns `None` when the drop changes nothing.
    fn reordered_visible(
        visible: &[usize],
        moving: &[usize],
        over: Option<usize>,
        after: bool,
    ) -> Option<Vec<usize>> {
        if moving.is_empty() {
            return None;
        }
        if let Some(c) = over {
            if moving.contains(&c) {
                return None;
            }
        }
        let remaining: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|i| !moving.contains(i))
            .collect();
        let k = match over {
            Some(c) => remaining.iter().position(|i| *i == c)? + usize::from(after),
            None => remaining.len(),
        };
        let mut out = Vec::with_capacity(visible.len());
        out.extend_from_slice(&remaining[..k]);
        out.extend_from_slice(moving);
        out.extend_from_slice(&remaining[k..]);
        if out == visible {
            None
        } else {
            Some(out)
        }
    }

    /// Apply a reordered visible list to the global sheet vec. Sheets not
    /// in the list keep their exact slots; visible sheets fill their old
    /// slots in the new order. Selection and history keys follow their
    /// sheets. A drag of an unselected sheet selects just that sheet.
    fn apply_sheet_order(
        &mut self,
        visible: &[usize],
        new_visible: &[usize],
        dragged: usize,
        moving: &[usize],
    ) {
        let n = self.sheets.len();
        if dragged >= n || moving.iter().any(|m| *m >= n) {
            return;
        }
        // Global slots holding the visible sheets, ascending.
        let slots: Vec<usize> = (0..n).filter(|i| visible.contains(i)).collect();
        if slots.len() != new_visible.len() {
            return;
        }
        // new_at[new_global] = old_global.
        let mut new_at: Vec<usize> = (0..n).collect();
        for (j, slot) in slots.iter().enumerate() {
            new_at[*slot] = new_visible[j];
        }
        let mut old_to_new = vec![0usize; n];
        for (new_g, old_g) in new_at.iter().enumerate() {
            old_to_new[*old_g] = new_g;
        }
        let mut owned = std::mem::take(&mut self.sheets);
        let mut rebuilt: Vec<Option<Sheet>> = (0..n).map(|_| None).collect();
        for (new_g, old_g) in new_at.iter().enumerate() {
            rebuilt[new_g] = Some(std::mem::replace(
                &mut owned[*old_g],
                Sheet {
                    section: Section::Documents,
                    id: new_sheet_id(),
                    conflict_of: None,
                    content: String::new(),
                    group: None,
                    trashed: false,
                    modified: SystemTime::now(),

                    material: false,

                    favorite: false,
                    keywords: Vec::new(),
                },
            ));
        }
        self.sheets = rebuilt.into_iter().map(|o| o.unwrap()).collect();
        let remap = |i: usize| if i < n { old_to_new[i] } else { i };
        if self.selected_sheet < n {
            self.selected_sheet = old_to_new[self.selected_sheet];
        }
        self.selected_sheets = self.selected_sheets.iter().map(|i| remap(*i)).collect();
        if let SidebarSelection::Sheet(s) = self.selection {
            self.selection = SidebarSelection::Sheet(remap(s));
        }
        if !moving
            .iter()
            .all(|m| self.selected_sheets.contains(&old_to_new[*m]))
        {
            // The dragged sheet was not part of the selection: select it alone.
            let nd = old_to_new[dragged];
            self.selected_sheets = vec![nd];
            self.selected_sheet = nd;
        }
        let mut history = std::collections::HashMap::new();
        for (k, v) in self.history.drain() {
            history.insert(remap(k), v);
        }
        self.history = history;
        self.status = if moving.len() == 1 {
            let title = Self::inferred_title(&self.sheets[old_to_new[dragged]].content);
            format!("Moved {title}")
        } else {
            format!("Moved {} sheets", moving.len())
        };
        self.save_library();
        self.save_history();
    }

    fn selection_status(sheets: &[Sheet], selected: &[usize]) -> String {
        if selected.len() <= 1 {
            let title = selected
                .first()
                .and_then(|i| sheets.get(*i))
                .map(|s| Self::inferred_title(&s.content))
                .unwrap_or_else(|| "sheet".to_string());
            format!("Opened {title}")
        } else {
            format!("{} sheets selected", selected.len())
        }
    }

    fn group_has_selection(&self, gi: usize) -> bool {
        // A selected group highlights itself; sheet-based highlighting only
        // applies when the selection isn't a group (a sheet picked in the
        // middle panel, or a smart filter with a focused sheet). Otherwise
        // the previously focused group would stay highlighted next to the
        // newly selected one — including empty groups, whose selection
        // leaves `selected_sheet` pointing at another group.
        if matches!(self.selection, SidebarSelection::Group(_)) {
            return false;
        }
        if self
            .sheets
            .get(self.selected_sheet)
            .map(|s| s.group == Some(gi))
            .unwrap_or(false)
        {
            return true;
        }
        self.selected_sheets.iter().any(|i| {
            self.sheets
                .get(*i)
                .map(|s| s.group == Some(gi))
                .unwrap_or(false)
        })
    }

    /// Remap stored sheet indices after `sheets.remove(idx)`.
    fn remap_after_remove(&mut self, idx: usize, fallback_group: Option<usize>) {
        let shift = |i: usize| {
            if i == idx {
                None
            } else if i > idx {
                Some(i - 1)
            } else {
                Some(i)
            }
        };
        self.selected_sheets = self
            .selected_sheets
            .iter()
            .filter_map(|i| shift(*i))
            .collect();
        if self.selected_sheet == idx {
            self.selected_sheet = usize::MAX;
        } else if self.selected_sheet > idx {
            self.selected_sheet -= 1;
        }
        if let SidebarSelection::Sheet(s) = self.selection {
            if s == idx {
                self.selection = fallback_group
                    .filter(|g| *g < self.groups.len())
                    .map(SidebarSelection::Group)
                    .unwrap_or(SidebarSelection::Filter(SmartFilter::All));
            } else if s > idx {
                self.selection = SidebarSelection::Sheet(s - 1);
            }
        }
    }

    /// Path of the persisted library file in the OS app-data folder.
    /// Tests can redirect this with the `ARIADNE_LIBRARY_PATH` env var.
    fn library_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ARIADNE_LIBRARY_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        directories::ProjectDirs::from("com", "craft-anything", "ariadne")
            .map(|dirs| dirs.data_dir().join("library.json"))
    }

    /// Path of the persisted main-window geometry (`window.json` next to
    /// the library). Tests can redirect this with `ARIADNE_WINDOW_PATH`.
    fn window_state_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ARIADNE_WINDOW_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        Self::library_dir().map(|d| d.join("window.json"))
    }

    /// Load the persisted window geometry, if any. Corrupt or unusable
    /// files are ignored so the app falls back to the default size.
    /// Browser build: the canvas fills its page element; no geometry persists.
    fn load_window_state() -> Option<WindowState> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let path = Self::window_state_path()?;
        let bytes = std::fs::read(&path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let state: WindowState = serde_json::from_slice(&bytes).ok()?;
        state.sanitized()
    }

    /// Persist the window geometry (best effort: failures are ignored so
    /// a move/resize never breaks the editor). Browser build: no-op.
    fn save_window_state(state: &WindowState) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(path) = Self::window_state_path() else {
            return;
        };
        if let Ok(text) = serde_json::to_string_pretty(state) {
            Self::atomic_write(&path, text.as_bytes());
        }
    }

    /// Persist the window state for an in-session preference change. Same
    /// file and format, without the fsync so a slider drag does not block
    /// on the disk; the rename keeps it atomic and the write immediately
    /// visible to a restart.
    fn save_window_state_quick(state: &WindowState) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(path) = Self::window_state_path() else {
            return;
        };
        if let Ok(text) = serde_json::to_string_pretty(state) {
            Self::atomic_write_relaxed(&path, text.as_bytes());
        }
    }

    /// Observe the main viewport each frame and persist moves, resizes,
    /// and maximize flips. Drag writes are throttled and first-second
    /// frames are never written (transient startup sizes must not clobber
    /// a good `window.json`); the close frame always flushes so a quick
    /// resize-then-quit is kept. Minimized frames are skipped so
    /// restoring doesn't reopen minimized.
    fn track_window_state(&mut self, ctx: &egui::Context) {
        // Browser build: no window geometry persists.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        // Screenshot runs must not clobber the user's geometry.
        if self.screenshot_path.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let t0 = *self.window_t0.get_or_insert(now);
        let (inner, pos, maximized, minimized, closing) = ctx.input(|i| {
            let v = i.viewport();
            // Persist the OUTER position on every platform. (winit sets the
            // *inner* position at creation on macOS, but eframe immediately
            // overrides it with `set_outer_position` using this same value
            // — see `apply_viewport_builder_to_window` — so the outer rect
            // is what round-trips. Saving inner here drifts +titlebar each
            // launch.)
            let pos = v.outer_rect.map(|r| r.min);
            (
                // Wayland withholds window positions, so egui-winit cannot
                // build `inner_rect` there. The screen rect is the same
                // inner area and is always present.
                v.inner_rect
                    .map(|r| r.size())
                    .or_else(|| Some(i.viewport_rect().size())),
                pos,
                v.maximized.unwrap_or(false),
                v.minimized.unwrap_or(false),
                v.close_requested(),
            )
        });
        if minimized {
            return;
        }
        let Some(size) = inner else {
            return;
        };
        if !size.x.is_finite() || !size.y.is_finite() {
            return;
        }
        if size.x < 100.0 || size.y < 100.0 {
            return;
        }
        let mut candidate = if maximized {
            // Keep the last normal geometry so un-maximizing restores it.
            let mut base = self.last_window_state.unwrap_or(WindowState {
                width: size.x,
                height: size.y,
                x: pos.map(|p| p.x),
                y: pos.map(|p| p.y),
                maximized: true,
                ui_scale: self.ui_scale,
                scroll_speed: self.scroll_speed,
            });
            base.maximized = true;
            base.ui_scale = self.ui_scale;
            base.scroll_speed = self.scroll_speed;
            if let Some(last) = self.last_window_state {
                if !last.maximized {
                    base.width = last.width;
                    base.height = last.height;
                    base.x = last.x;
                    base.y = last.y;
                }
            }
            base
        } else {
            WindowState {
                width: size.x,
                height: size.y,
                x: pos.map(|p| p.x),
                y: pos.map(|p| p.y),
                maximized: false,
                ui_scale: self.ui_scale,
                scroll_speed: self.scroll_speed,
            }
        };
        if let Some(x) = candidate.x {
            if !x.is_finite() {
                candidate.x = None;
            }
        }
        if let Some(y) = candidate.y {
            if !y.is_finite() {
                candidate.y = None;
            }
        }
        candidate.width = candidate.width.clamp(400.0, 5000.0);
        candidate.height = candidate.height.clamp(300.0, 5000.0);
        if Some(candidate) == self.last_window_state {
            return;
        }
        // Throttle drag writes, but never the close frame: deferring the
        // write keeps `last_window_state` stale on purpose so the change
        // is retried next frame instead of being lost.
        let past_grace = now - t0 >= 1.0;
        let past_throttle = now - self.last_window_save >= 0.5;
        if closing || (past_grace && past_throttle) {
            Self::save_window_state(&candidate);
            self.last_window_state = Some(candidate);
            self.last_window_save = now;
        }
    }

    /// Last-resort flush of the observed window geometry. The close frame
    /// already writes through `track_window_state`; this covers shutdown
    /// paths that never run another frame.
    fn flush_window_state(&self) {
        if self.screenshot_path.is_some() {
            return;
        }
        // Still settling (see `window_t0`): don't let a transient first
        // frame clobber a good file.
        if self.window_t0.is_none() {
            return;
        }
        let Some(state) = self.last_window_state else {
            return;
        };
        if Self::load_window_state() == Some(state) {
            return;
        }
        Self::save_window_state(&state);
    }

    /// First-run move from the legacy `com.craft-anything.ulysses` folder:
    /// copies the library plus the styles and assets folders into the new
    /// `com.craft-anything.ariadne` location. Runs only when the new
    /// library does not exist yet, so it never overwrites anything, and
    /// stays out of the way of the test storage override.
    fn migrate_legacy_library() {
        if std::env::var("ARIADNE_LIBRARY_PATH").is_ok_and(|p| !p.is_empty()) {
            return;
        }
        let Some(new_path) = Self::library_path() else {
            return;
        };
        if new_path.exists() {
            return;
        }
        let old_dir = directories::ProjectDirs::from("com", "craft-anything", "ulysses")
            .map(|dirs| dirs.data_dir().to_path_buf());
        let Some(old_dir) = old_dir else {
            return;
        };
        Self::migrate_legacy_library_from(&old_dir, &new_path);
    }

    /// Copy a legacy library folder into a fresh location: `library.json`
    /// plus the styles and assets folders renamed to their new homes.
    /// Skipped when the destination already exists, so it never overwrites.
    fn migrate_legacy_library_from(old_dir: &std::path::Path, new_path: &std::path::Path) {
        if new_path.exists() || !old_dir.join("library.json").exists() {
            return;
        }
        let Some(new_dir) = new_path.parent() else {
            return;
        };
        // Best effort: the app must start even when the old folder is
        // unreadable, so every failure is silently ignored.
        let _ = std::fs::create_dir_all(new_dir);
        let _ = std::fs::create_dir_all(new_dir.join("ariadne-styles"));
        let _ = std::fs::create_dir_all(new_dir.join("ariadne-assets"));
        let _ = std::fs::copy(old_dir.join("library.json"), &new_path);
        Self::copy_dir_contents(
            &old_dir.join("ulysses-styles"),
            &new_dir.join("ariadne-styles"),
        );
        Self::copy_dir_contents(
            &old_dir.join("ulysses-assets"),
            &new_dir.join("ariadne-assets"),
        );
    }

    /// Copy flat file contents from one folder to another, skipping
    /// subdirectories. Used once by the legacy data migration.
    fn copy_dir_contents(from: &std::path::Path, to: &std::path::Path) {
        let Ok(entries) = std::fs::read_dir(from) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name() {
                let _ = std::fs::copy(&path, to.join(name));
            }
        }
    }

    /// Cross-device sync and per-section storage.
    ///
    /// The library is split across two stores sharing one schema. The local
    /// `library.json` holds the Documents/GoogleDrive sections plus all
    /// settings; the iCloud store file holds only the iCloud section. Both
    /// are union-merged on load and reconciled on save, so either side can
    /// advance independently without silent overwrites.

    /// Non-cryptographic content hash for change detection.
    fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Atomic file write: temp file in the same directory, fsync, rename.
    /// Readers never see a torn file, which is what makes the synced store
    /// safe to read at any moment. Returns false on any failure.
    fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> bool {
        Self::atomic_write_impl(path, bytes, true)
    }

    /// [`Self::atomic_write`] without the fsync. The rename still swaps the
    /// file atomically and the data outlives the process, so an app crash
    /// loses nothing; only a power cut within the last few seconds can.
    /// Used for continuously rewritten preferences, where an fsync per
    /// slider frame would stutter.
    fn atomic_write_relaxed(path: &std::path::Path, bytes: &[u8]) -> bool {
        Self::atomic_write_impl(path, bytes, false)
    }

    fn atomic_write_impl(path: &std::path::Path, bytes: &[u8], sync: bool) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        static WRITE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = WRITE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = parent.join(format!(".tmp-{}-{nonce}", std::process::id()));
        let Ok(mut file) = std::fs::File::create(&tmp) else {
            return false;
        };
        use std::io::Write as _;
        let written = file.write_all(bytes).is_ok() && (!sync || file.sync_all().is_ok());
        if !written {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        drop(file);
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        true
    }

    /// Directory holding the local `library.json`.
    fn library_dir() -> Option<PathBuf> {
        Self::library_path()?.parent().map(|p| p.to_path_buf())
    }

    /// The user's iCloud Drive folder, if iCloud Drive is enabled.
    #[cfg(target_os = "macos")]
    fn icloud_drive_dir() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        let p = PathBuf::from(home).join("Library/Mobile Documents/com~apple~CloudDocs");
        p.is_dir().then_some(p)
    }

    /// The user's iCloud Drive folder, if iCloud Drive is enabled.
    #[cfg(not(target_os = "macos"))]
    fn icloud_drive_dir() -> Option<PathBuf> {
        None
    }

    /// Directory of the iCloud store (`library.json` + mirror tree).
    /// Explicit anchor wins (Settings move), then the test override, then
    /// iCloud Drive, else a local fallback next to the library.
    fn icloud_store_dir(anchor: Option<&str>) -> Option<PathBuf> {
        if let Some(a) = anchor {
            if !a.is_empty() {
                return Some(PathBuf::from(a));
            }
        }
        if let Ok(p) = std::env::var("ARIADNE_ICLOUD_DIR") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        if let Some(drive) = Self::icloud_drive_dir() {
            return Some(drive.join("Ariadne"));
        }
        Self::library_dir().map(|d| d.join("icloud"))
    }

    /// Path of the synced iCloud `library.json`, if resolvable.
    fn icloud_library_path(anchor: Option<&str>) -> Option<PathBuf> {
        Self::icloud_store_dir(anchor).map(|d| d.join("library.json"))
    }

    /// Filename-safe stem for mirror files. Letters, digits, spaces and
    /// dashes survive; anything else (including `/`) is stripped.
    /// Falls back to "Untitled" so every sheet gets a file.
    fn mirror_stem(title: &str) -> String {
        let s = Self::sanitize_style_name(title);
        if s.is_empty() {
            "Untitled".to_string()
        } else {
            s
        }
    }

    /// Attachment ids referenced by the given sheets' Markdown
    /// (`![alt](attachment:<id>)`, standalone or inline).
    fn referenced_attachments(sheets: &[Sheet]) -> Vec<String> {
        let mut ids = Vec::new();
        for s in sheets {
            let text = &s.content;
            let mut rest = text.as_str();
            while let Some(pos) = rest.find("attachment:") {
                let after = &rest[pos + "attachment:".len()..];
                let id: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
                rest = after;
            }
        }
        ids
    }

    /// Mirror one section as a tree of folders and Markdown files,
    /// plus the attachments they reference. Managed files carry a header
    /// comment and are rewritten/pruned on every save — the JSON store
    /// stays the source of truth, the folder is for transparency (Finder,
    /// Spotlight, other editors for reading).
    fn sync_section_mirror(&mut self, store_dir: &std::path::Path, section: Section) {
        // Resolve each iCloud group's folder path, guarding against parent
        // cycles by capping the walk at the group count.
        let group_dir = |groups: &[Group],
                         gi: usize,
                         root: &std::path::Path,
                         memo: &mut std::collections::HashMap<usize, PathBuf>|
         -> PathBuf {
            if let Some(p) = memo.get(&gi) {
                return p.clone();
            }
            let mut chain: Vec<usize> = Vec::new();
            let mut cur = Some(gi);
            let mut guard = groups.len() + 1;
            let mut base: Option<PathBuf> = None;
            while let Some(i) = cur {
                if let Some(p) = memo.get(&i) {
                    base = Some(p.clone());
                    break;
                }
                if guard == 0 {
                    break;
                }
                chain.push(i);
                guard -= 1;
                cur = groups.get(i).and_then(|g| g.parent);
            }
            // Start from the memoized ancestor dir, or root for top-level.
            let mut path = base.unwrap_or_else(|| root.to_path_buf());
            // Sibling dedup so same-named groups never share a folder.
            let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
            if let Ok(entries) = std::fs::read_dir(&path) {
                for e in entries.flatten() {
                    if e.path().is_dir() {
                        if let Some(n) = e.file_name().to_str() {
                            used.insert(n.to_string());
                        }
                    }
                }
            }
            for i in chain.into_iter().rev() {
                let base = Self::mirror_stem(&groups[i].name);
                let mut name = base.clone();
                let mut n = 2;
                while used.contains(&name) {
                    name = format!("{base} {n}");
                    n += 1;
                }
                used.insert(name.clone());
                path = path.join(name);
                memo.insert(i, path.clone());
            }
            path
        };
        let mut memo: std::collections::HashMap<usize, PathBuf> = std::collections::HashMap::new();
        // Map merged group index -> dir, for sheets and dedup bookkeeping.
        let mut dir_of: std::collections::HashMap<usize, PathBuf> =
            std::collections::HashMap::new();
        for (gi, g) in self.groups.iter().enumerate() {
            if g.section == section {
                dir_of.insert(gi, group_dir(&self.groups, gi, store_dir, &mut memo));
            }
        }
        let ungrouped = store_dir.join("Ungrouped");
        // Write one file per non-trashed section sheet.
        let mut written: Vec<PathBuf> = Vec::new();
        let mut used_in: std::collections::HashMap<PathBuf, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        for s in self
            .sheets
            .iter()
            .filter(|s| s.section == section && !s.trashed && s.conflict_of.is_none())
        {
            let dir = s
                .group
                .and_then(|g| dir_of.get(&g).cloned())
                .unwrap_or_else(|| ungrouped.clone());
            let _ = std::fs::create_dir_all(&dir);
            let used = used_in.entry(dir.clone()).or_default();
            let base = Self::mirror_stem(&Self::inferred_title(&s.content));
            // Within-pass dedup only: stable names across saves come free
            // because vec order is stable, and stale files are pruned below.
            let mut name = format!("{base}.md");
            let mut n = 2;
            while used.contains(&name) {
                name = format!("{base} {n}.md");
                n += 1;
            }
            used.insert(name.clone());
            let path = dir.join(name);
            let text = format!(
                "<!-- Managed by Ariadne — edits here are overwritten on the next save. -->\n\n{}",
                s.content
            );
            let hash = Self::hash_bytes(text.as_bytes());
            // Unchanged saves only stat the file; reading every mirror file
            // (and every attachment) on each keystroke was the bulk of the
            // save cost. A changed mtime/size still triggers the content
            // comparison, and an outside edit is overwritten as before.
            let meta = std::fs::metadata(&path).ok();
            let cached = self.mirror_files.get(&path);
            let unchanged = match (cached, &meta) {
                (Some(state), Some(meta)) => {
                    state.hash == hash
                        && state.len == meta.len()
                        && state.mtime == meta.modified().ok()
                }
                _ => false,
            };
            if !unchanged {
                let same = std::fs::read_to_string(&path)
                    .map(|old| old == text)
                    .unwrap_or(false);
                if !same {
                    let _ = Self::atomic_write(&path, text.as_bytes());
                }
                let meta = std::fs::metadata(&path).ok();
                self.mirror_files.insert(
                    path.clone(),
                    MirrorFileState {
                        mtime: meta.as_ref().and_then(|m| m.modified().ok()),
                        len: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                        hash,
                    },
                );
            }
            written.push(path);
        }
        self.mirror_files
            .retain(|path, _| written.iter().any(|p| p == path));
        // Prune stale mirror files (*.md we did not write this pass).
        Self::prune_mirror(store_dir, &written);
        // Sync referenced attachments alongside the mirror.
        self.sync_section_attachments(store_dir, section);
    }

    /// Copy images referenced by the section's sheets into the store's
    /// `attachments/` folder, and prune ones no sheet references anymore.
    /// Keeps synced sheets renderable on devices without the local assets.
    fn sync_section_attachments(&mut self, store_dir: &std::path::Path, section: Section) {
        let dir = store_dir.join("attachments");
        let section_sheets: Vec<&Sheet> = self
            .sheets
            .iter()
            .filter(|s| s.section == section)
            .collect();
        let mut wanted: Vec<(String, String)> = Vec::new();
        for id in
            Self::referenced_attachments(&section_sheets.into_iter().cloned().collect::<Vec<_>>())
        {
            if let Some(meta) = self.attached_images.iter().find(|a| a.id == id) {
                wanted.push((meta.id.clone(), meta.ext.clone()));
            }
        }
        let local_dir = Self::assets_dir();
        let mut keep: Vec<String> = Vec::new();
        for (id, ext) in &wanted {
            let dest = dir.join(format!("{id}.{ext}"));
            keep.push(dest.to_string_lossy().to_string());
            let src = local_dir.as_ref().map(|d| d.join(format!("{id}.{ext}")));
            let src_meta = src.as_ref().and_then(|p| std::fs::metadata(p).ok());
            let dst_meta = std::fs::metadata(&dest).ok();
            let cached = self.mirror_assets.get(&dest);
            let unchanged = match (cached, &src_meta, &dst_meta) {
                (Some(state), Some(src), Some(dst)) => {
                    state.src_len == src.len()
                        && state.src_mtime == src.modified().ok()
                        && state.dst_len == dst.len()
                        && state.dst_mtime == dst.modified().ok()
                }
                _ => false,
            };
            if unchanged {
                continue;
            }
            let src_bytes = src.as_ref().and_then(|p| std::fs::read(p).ok());
            let same = src_bytes
                .as_ref()
                .map(|b| std::fs::read(&dest).map(|old| old == *b).unwrap_or(false));
            if same != Some(true) {
                if let Some(b) = src_bytes {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = Self::atomic_write(&dest, &b);
                }
            }
            let src_meta = src.as_ref().and_then(|p| std::fs::metadata(p).ok());
            let dst_meta = std::fs::metadata(&dest).ok();
            self.mirror_assets.insert(
                dest,
                MirrorAssetState {
                    src_mtime: src_meta.as_ref().and_then(|m| m.modified().ok()),
                    src_len: src_meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    dst_mtime: dst_meta.as_ref().and_then(|m| m.modified().ok()),
                    dst_len: dst_meta.as_ref().map(|m| m.len()).unwrap_or(0),
                },
            );
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && !keep.iter().any(|k| PathBuf::from(k) == p) {
                    let _ = std::fs::remove_file(&p);
                    self.mirror_assets.remove(&p);
                }
            }
        }
    }

    /// Delete mirror `*.md` files we did not write this pass, then remove
    /// directories left empty — except the store root and `attachments/`,
    /// which belong to the sync payload rather than the mirror.
    fn prune_mirror(store_dir: &std::path::Path, written: &[PathBuf]) {
        fn visit(dir: &std::path::Path, root: &std::path::Path, written: &[PathBuf]) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    // Never descend into the attachments payload dir.
                    if p.file_name().map(|n| n == "attachments").unwrap_or(false) && dir == root {
                        continue;
                    }
                    visit(&p, root, written);
                } else if p.extension().and_then(|e| e.to_str()) == Some("md")
                    && !written.contains(&p)
                {
                    // Only remove files Ariadne wrote. A user's own notes
                    // dropped into the synced folder must survive pruning.
                    let managed = std::fs::read_to_string(&p)
                        .map(|text| text.starts_with("<!-- Managed by Ariadne"))
                        .unwrap_or(false);
                    if managed {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            if dir != root
                && std::fs::read_dir(dir)
                    .map(|mut e| e.next().is_none())
                    .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(dir);
            }
        }
        visit(store_dir, store_dir, written);
    }

    /// Move the iCloud store (library file, mirror tree, attachments) to a
    /// new home. Flushes first, merges anything already at the destination
    /// (another device may have gotten there first), copies the tree over,
    /// then flips the anchor and saves there. The old files are left in
    /// place; merging makes any later reunion a no-op.
    fn move_icloud_store(&mut self, dest: std::path::PathBuf) {
        // Flush first so the copy captures the latest state.
        self.save_library();
        let Some(src) = Self::icloud_store_dir(self.icloud_dir.as_deref()) else {
            self.status = "Could not locate the iCloud store".to_string();
            return;
        };
        if src == dest {
            self.status = "Already using that folder".to_string();
            return;
        }
        // Adopt anything already waiting at the destination before we
        // overwrite it: two devices moving at once must union, not clobber.
        let dest_lib = dest.join("library.json");
        if dest_lib.is_file() {
            Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                &dest_lib,
                &mut self.sync_hashes,
                "icloud",
            );
        }
        if let Err(e) = Self::copy_dir_recursive(&src, &dest) {
            self.status = format!("Could not copy the iCloud store: {e}");
            return;
        }
        self.icloud_dir = Some(dest.to_string_lossy().to_string());
        self.reset_word_baseline();
        self.save_library();
        if dest.join("library.json").is_file() {
            self.status = format!("iCloud section now syncs via {}", dest.display());
        } else {
            self.status = "Move failed: the new store is not writable".to_string();
        }
    }

    /// Recursive directory copy (files only; symlinks are skipped).
    /// Skips the destination itself so moving *into* a subdirectory of the
    /// source terminates instead of nesting forever.
    fn copy_dir_recursive(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let src = entry.path();
            if src == to {
                continue;
            }
            let dst = to.join(entry.file_name());
            let ft = entry.file_type()?;
            if ft.is_dir() {
                Self::copy_dir_recursive(&src, &dst)?;
            } else if ft.is_file() {
                std::fs::copy(&src, &dst)?;
            }
        }
        Ok(())
    }

    /// Whole-file iCloud conflict copies (`library (…conflict…).json`)
    /// waiting in the store dir. Each is merged exactly once, then archived.
    fn icloud_conflict_siblings(store_path: &std::path::Path) -> Vec<PathBuf> {
        let Some(dir) = store_path.parent() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() || p == store_path {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if p.extension().and_then(|e| e.to_str()) == Some("json") && name.contains("conflict") {
                out.push(p);
            }
        }
        out.sort();
        out
    }

    /// Split merged groups into a file-local subset. Returns the subset plus
    /// a map from merged index to file-local index (`None` = other store).
    fn partition_groups(groups: &[Group], section: Section) -> (Vec<Group>, Vec<Option<usize>>) {
        let mut out = Vec::new();
        let mut map = vec![None; groups.len()];
        for (i, g) in groups.iter().enumerate() {
            if g.section == section {
                map[i] = Some(out.len());
                out.push(g.clone());
            }
        }
        // Remap parent links into file-local indices; parents living in the
        // other store (shouldn't happen) become top-level.
        for g in out.iter_mut() {
            g.parent = g.parent.and_then(|p| map.get(p).copied().flatten());
        }
        (out, map)
    }

    /// Split merged sheets into a file-local subset, remapping group links
    /// through the matching groups partition map. Stale links ungroup.
    fn partition_sheets(
        sheets: &[Sheet],
        group_map: &[Option<usize>],
        section: Section,
    ) -> Vec<Sheet> {
        sheets
            .iter()
            .filter(|s| s.section == section)
            .map(|s| {
                let mut c = s.clone();
                c.group = c.group.and_then(|g| group_map.get(g).copied().flatten());
                c
            })
            .collect()
    }

    /// Collapse groups that are indistinguishable by value: same section,
    /// same parent (by UUID), same name. Keeps the group most sheets point
    /// to (ties: oldest `modified`, then first), remaps sheet and child
    /// links onto the keeper, and tombstones the losers so sync drops them
    /// everywhere. Repairs libraries where a legacy import or a corrupt
    /// fallback minted fresh random UUIDs for the same folder on each side
    /// (e.g. six empty "Inbox" copies): without this, UUID-only merges keep
    /// every copy forever.
    fn dedupe_duplicate_groups(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
    ) -> bool {
        let mut changed = false;
        loop {
            // Parent UUID per group (indices may be stale; missing => None).
            let parent_uuid: Vec<Option<String>> = groups
                .iter()
                .map(|g| g.parent.and_then(|p| groups.get(p)).map(|pg| pg.id.clone()))
                .collect();
            // Find one key with >1 member.
            let mut by_key: std::collections::HashMap<(u8, Option<String>, String), Vec<usize>> =
                std::collections::HashMap::new();
            for (i, g) in groups.iter().enumerate() {
                let disc = match g.section {
                    Section::Documents => 0u8,
                    Section::ICloud => 1u8,
                    Section::GoogleDrive => 2u8,
                };
                by_key
                    .entry((disc, parent_uuid[i].clone(), g.name.clone()))
                    .or_default()
                    .push(i);
            }
            let dup: Option<Vec<usize>> = by_key.into_values().find(|v| v.len() > 1);
            let Some(members) = dup else {
                break;
            };
            // Keeper: most sheet references, then oldest modified, then first.
            let mut refs = vec![0usize; groups.len()];
            for s in sheets.iter() {
                if let Some(g) = s.group {
                    if g < refs.len() {
                        refs[g] += 1;
                    }
                }
            }
            let mut keeper = members[0];
            for &m in &members[1..] {
                let better = refs[m] > refs[keeper]
                    || (refs[m] == refs[keeper] && groups[m].modified < groups[keeper].modified);
                if better {
                    keeper = m;
                }
            }
            // Remap every loser onto the keeper, one removal at a time
            // (descending so earlier indices stay valid).
            let mut losers: Vec<usize> = members.into_iter().filter(|&m| m != keeper).collect();
            losers.sort_unstable_by(|a, b| b.cmp(a));
            for loser in losers {
                // Sheets pointing at the loser move to the keeper. The
                // keeper index shifts when a higher loser is removed first,
                // so resolve it by UUID at each step.
                let keeper_uuid = groups[keeper].id.clone();
                let keeper_now = groups
                    .iter()
                    .position(|g| g.id == keeper_uuid)
                    .unwrap_or(keeper);
                for s in sheets.iter_mut() {
                    if s.group == Some(loser) {
                        s.group = Some(keeper_now);
                    } else if let Some(g) = s.group {
                        if g > loser {
                            s.group = Some(g - 1);
                        }
                    }
                }
                for (idx, g) in groups.iter_mut().enumerate() {
                    if idx == loser {
                        continue;
                    }
                    match g.parent {
                        Some(p) if p == loser => {
                            g.parent = Some(keeper_now).filter(|&k| k != idx);
                        }
                        Some(p) if p > loser => g.parent = Some(p - 1),
                        _ => {}
                    }
                }
                let removed = groups.remove(loser);
                if !tombs
                    .iter()
                    .any(|t| t.id == removed.id && t.section == removed.section)
                {
                    tombs.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                // Keeper may have shifted down by the removal.
                if loser < keeper {
                    keeper -= 1;
                }
                changed = true;
            }
        }
        changed
    }

    /// Whether either side tombstoned this UUID.
    fn is_tombstoned(id: &str, a: &[Tombstone], b: &[Tombstone]) -> bool {
        a.iter().chain(b.iter()).any(|t| t.id == id)
    }

    /// Tag a conflict copy's title line so it stays findable. Body and
    /// exports otherwise identical to the loser.
    fn with_conflict_suffix(content: &str) -> String {
        match content.find('\n') {
            Some(end) => format!("{} (conflict copy){}", &content[..end], &content[end..]),
            None => format!("{content} (conflict copy)"),
        }
    }

    /// Remove the "(conflict copy)" tag, restoring the loser's original
    /// text for "keep the copy" resolutions.
    fn strip_conflict_suffix(content: &str) -> String {
        const TAG: &str = " (conflict copy)";
        match content.find('\n') {
            Some(end) => {
                let (first, rest) = content.split_at(end);
                match first.strip_suffix(TAG) {
                    Some(stripped) => format!("{stripped}{rest}"),
                    None => content.to_string(),
                }
            }
            None => content.strip_suffix(TAG).unwrap_or(content).to_string(),
        }
    }

    /// Unresolved sync conflicts as (winner index, copy index) pairs,
    /// derived from `conflict_of` links. Order follows the sheet list.
    fn conflict_pairs(&self) -> Vec<(usize, usize)> {
        let mut by_id: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (i, s) in self.sheets.iter().enumerate() {
            by_id.entry(s.id.as_str()).or_insert(i);
        }
        let mut out = Vec::new();
        for (ci, s) in self.sheets.iter().enumerate() {
            if let Some(wid) = s.conflict_of.as_deref() {
                // Winner may itself have been deleted since; only pair it
                // when both sides are still present.
                if let Some(&wi) = by_id.get(wid) {
                    if wi != ci {
                        out.push((wi, ci));
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Resolve one conflict pair. `keep_winner`: `Some(true)` keeps the
    /// winner and drops the copy; `Some(false)` restores the copy's text
    /// over the winner, then drops the copy; `None` keeps both as
    /// independent sheets by clearing the conflict link. Drops are
    /// tombstoned so they stay dropped on the next sync.
    fn resolve_conflict(&mut self, winner_idx: usize, copy_idx: usize, keep_winner: Option<bool>) {
        if winner_idx >= self.sheets.len()
            || copy_idx >= self.sheets.len()
            || winner_idx == copy_idx
        {
            return;
        }
        match keep_winner {
            Some(true) => {
                // Keep the winner: drop the copy.
                let removed = self.sheets.remove(copy_idx);
                if !self.tombstones.iter().any(|t| t.id == removed.id) {
                    self.tombstones.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                let fallback = self
                    .sheets
                    .get(copy_idx)
                    .and_then(|s| s.group)
                    .or_else(|| self.sheets.iter().find_map(|s| s.group));
                self.remap_after_remove(copy_idx, fallback);
                self.forget_history_above(copy_idx);
                self.status = "Conflict resolved: kept current version".to_string();
            }
            Some(false) => {
                // Keep the copy: its text (suffix stripped) wins, in place.
                let restored = Self::strip_conflict_suffix(&self.sheets[copy_idx].content);
                let trashed = self.sheets[copy_idx].trashed;
                let modified = self.sheets[copy_idx].modified;
                self.sheets[winner_idx].content = restored;
                self.sheets[winner_idx].trashed = trashed;
                self.sheets[winner_idx].modified = modified;
                let removed = self.sheets.remove(copy_idx);
                if !self.tombstones.iter().any(|t| t.id == removed.id) {
                    self.tombstones.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                let fallback = self
                    .sheets
                    .get(copy_idx)
                    .and_then(|s| s.group)
                    .or_else(|| self.sheets.iter().find_map(|s| s.group));
                self.remap_after_remove(copy_idx, fallback);
                self.forget_history_above(copy_idx);
                self.status = "Conflict resolved: kept synced version".to_string();
            }
            None => {
                // Keep both: unlink so they become independent sheets.
                if let Some(s) = self.sheets.get_mut(copy_idx) {
                    s.conflict_of = None;
                }
                self.status = "Conflict kept as two sheets".to_string();
            }
        }
        self.ensure_visible_selection();
        self.save_library();
    }

    /// Merge one store file's groups/sheets into the merged working set.
    /// Order-preserving, never auto-deletes except via tombstones, and
    /// creates at most one conflict copy per diverging sheet (tracked via
    /// `conflict_of`).
    fn merge_store_content(
        cur_groups: &mut Vec<Group>,
        cur_sheets: &mut Vec<Sheet>,
        cur_tombs: &mut Vec<Tombstone>,
        inc: &SavedLibrary,
    ) -> MergeReport {
        let mut rep = MergeReport::default();
        for t in &inc.tombstones {
            if !cur_tombs
                .iter()
                .any(|e| e.id == t.id && e.section == t.section)
            {
                cur_tombs.push(t.clone());
            }
        }
        let tombstoned = |id: &str| Self::is_tombstoned(id, cur_tombs, &inc.tombstones);

        // Groups first so sheet group-links resolve against the merged set.
        let mut gindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, g) in cur_groups.iter().enumerate() {
            gindex.entry(g.id.clone()).or_insert(i);
        }
        // Adopt unknown groups (parents fixed up below).
        let mut adopted: Vec<(usize, Option<String>)> = Vec::new();
        for g in &inc.groups {
            if tombstoned(&g.id) || gindex.contains_key(&g.id) {
                continue;
            }
            let parent_uuid = g
                .parent
                .and_then(|p| inc.groups.get(p).map(|pg| pg.id.clone()));
            let mut c = g.clone();
            c.parent = None;
            cur_groups.push(c);
            let idx = cur_groups.len() - 1;
            gindex.insert(cur_groups[idx].id.clone(), idx);
            adopted.push((idx, parent_uuid));
        }
        for (idx, puuid) in &adopted {
            cur_groups[*idx].parent = puuid.as_deref().and_then(|u| gindex.get(u).copied());
        }
        rep.adopted_groups = adopted.len();
        // Reconcile shared groups: newer `modified` wins wholesale. Parent
        // links compare by UUID (indices differ across stores). Ties keep
        // the current side for determinism.
        for g in &inc.groups {
            let Some(&ci) = gindex.get(&g.id) else {
                continue;
            };
            if tombstoned(&g.id) {
                continue;
            }
            let cur_parent = cur_groups[ci]
                .parent
                .and_then(|p| cur_groups.get(p).map(|pg| pg.id.clone()));
            let inc_parent = g
                .parent
                .and_then(|p| inc.groups.get(p).map(|pg| pg.id.clone()));
            let differs = cur_groups[ci].name != g.name
                || cur_parent != inc_parent
                || cur_groups[ci].section != g.section
                || cur_groups[ci].expanded != g.expanded;
            if differs && g.modified > cur_groups[ci].modified {
                let parent = inc_parent.as_deref().and_then(|u| gindex.get(u).copied());
                cur_groups[ci].name = g.name.clone();
                cur_groups[ci].section = g.section;
                cur_groups[ci].expanded = g.expanded;
                cur_groups[ci].parent = parent;
                cur_groups[ci].modified = g.modified;
                rep.updated_in_place += 1;
            }
        }
        // Drop groups tombstoned on either side; sheets follow in the pass
        // below (their group links land on survivors or ungroup).
        let drop_gids: Vec<String> = cur_groups
            .iter()
            .filter(|g| tombstoned(&g.id))
            .map(|g| g.id.clone())
            .collect();
        if !drop_gids.is_empty() {
            let dropped: std::collections::HashSet<&str> =
                drop_gids.iter().map(|s| s.as_str()).collect();
            let before = cur_groups.len();
            cur_groups.retain(|g| !dropped.contains(g.id.as_str()));
            rep.dropped_tombstoned += before - cur_groups.len();
        }
        let mut gindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, g) in cur_groups.iter().enumerate() {
            gindex.entry(g.id.clone()).or_insert(i);
        }
        let group_idx = |uuid: &str| gindex.get(uuid).copied();

        let mut sindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, s) in cur_sheets.iter().enumerate() {
            sindex.entry(s.id.clone()).or_insert(i);
        }
        for s in &inc.sheets {
            if tombstoned(&s.id) {
                continue;
            }
            // Incoming sheets carry file-local group indices; resolve the
            // group by UUID so Documents/iCloud splits compare correctly.
            let incoming_group = s
                .group
                .and_then(|p| inc.groups.get(p))
                .and_then(|ig| group_idx(&ig.id));
            if let Some(&ci) = sindex.get(&s.id) {
                let same_content =
                    cur_sheets[ci].content == s.content && cur_sheets[ci].trashed == s.trashed;
                let same_meta = cur_sheets[ci].favorite == s.favorite
                    && cur_sheets[ci].material == s.material
                    && cur_sheets[ci].keywords == s.keywords
                    && cur_sheets[ci].group == incoming_group;
                if !same_content {
                    let incoming_newer = s.modified > cur_sheets[ci].modified;
                    let (winner, loser) = if incoming_newer {
                        (s.clone(), cur_sheets[ci].clone())
                    } else {
                        (cur_sheets[ci].clone(), s.clone())
                    };
                    let winner_group = if incoming_newer {
                        incoming_group
                    } else {
                        cur_sheets[ci].group
                    };
                    // The newer version wins wholesale, including tags,
                    // material/favorite flags and the group link.
                    cur_sheets[ci].content = winner.content.clone();
                    cur_sheets[ci].trashed = winner.trashed;
                    cur_sheets[ci].favorite = winner.favorite;
                    cur_sheets[ci].material = winner.material;
                    cur_sheets[ci].keywords = winner.keywords.clone();
                    cur_sheets[ci].group = winner_group;
                    cur_sheets[ci].modified = winner.modified;
                    rep.updated_in_place += 1;
                    // Preserve one conflict copy of the loser for review,
                    // unless one is already pending for this sheet.
                    let already = cur_sheets
                        .iter()
                        .any(|e| e.conflict_of.as_deref() == Some(s.id.as_str()));
                    if !already {
                        let wgroup = cur_sheets[ci].group;
                        cur_sheets.push(Sheet {
                            id: new_sheet_id(),
                            conflict_of: Some(s.id.clone()),
                            content: Self::with_conflict_suffix(&loser.content),
                            group: wgroup,
                            section: loser.section,
                            trashed: loser.trashed,
                            material: loser.material,
                            favorite: loser.favorite,
                            keywords: loser.keywords.clone(),
                            modified: loser.modified,
                        });
                        let ni = cur_sheets.len() - 1;
                        sindex.insert(cur_sheets[ni].id.clone(), ni);
                        rep.conflict_copies += 1;
                    }
                } else if !same_meta && s.modified > cur_sheets[ci].modified {
                    // Metadata-only changes (favorite, keywords, material,
                    // group move) sync newest-wins without a conflict copy.
                    cur_sheets[ci].favorite = s.favorite;
                    cur_sheets[ci].material = s.material;
                    cur_sheets[ci].keywords = s.keywords.clone();
                    cur_sheets[ci].group = incoming_group;
                    cur_sheets[ci].modified = s.modified;
                    rep.updated_in_place += 1;
                }
            } else {
                // Adopt unknown sheets, remapping the group link by UUID
                // (missing => ungrouped, preserving content either way).
                let group = incoming_group;
                cur_sheets.push(Sheet {
                    id: s.id.clone(),
                    conflict_of: None,
                    content: s.content.clone(),
                    group,
                    section: s.section,
                    trashed: s.trashed,
                    material: s.material,
                    favorite: s.favorite,
                    keywords: s.keywords.clone(),
                    modified: s.modified,
                });
                let ni = cur_sheets.len() - 1;
                sindex.insert(cur_sheets[ni].id.clone(), ni);
                rep.adopted_sheets += 1;
            }
        }
        // Drop sheets tombstoned on either side.
        let before = cur_sheets.len();
        cur_sheets.retain(|s| !tombstoned(&s.id));
        rep.dropped_tombstoned += before - cur_sheets.len();
        // Collapse value-identical folders (legacy imports minted fresh
        // UUIDs per store). Tombstones the losers so the fix converges.
        if Self::dedupe_duplicate_groups(cur_groups, cur_sheets, cur_tombs) {
            rep.dropped_tombstoned += 1;
        }
        rep
    }

    /// Periodic background sync: every ~30s of app time, re-read the iCloud
    /// store and merge external changes (another device) into memory. Merges
    /// are union-based and never delete, so this is safe to run unattended;
    /// real conflicts surface as reviewable copies plus a status note.
    fn maybe_background_sync(&mut self, ctx: &egui::Context) {
        // Browser build: no iCloud store exists on web; sync never runs.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.last_sync_check < 30.0 {
            return;
        }
        self.last_sync_check = now;
        let anchor = self.icloud_dir.clone();
        let Some(ipath) = Self::icloud_library_path(anchor.as_deref()) else {
            return;
        };
        if ipath.exists()
            && Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                &ipath,
                &mut self.sync_hashes,
                "icloud",
            )
        {
            self.status = "Synced changes from another device".to_string();
            self.ensure_visible_selection();
            self.reset_word_baseline();
            self.save_library();
        }
    }

    /// Quiet period after the last local edit before a save is pushed to
    /// Google Drive (coalesces keystrokes into one upload).
    const GDRIVE_PUSH_QUIET_SECS: f64 = 5.0;
    /// Background Drive poll cadence, mirroring the iCloud check.
    const GDRIVE_POLL_SECS: f64 = 30.0;

    fn gdrive_configured() -> bool {
        gdrive::client_id().is_some() && gdrive::client_secret().is_some()
    }

    /// Spawn the sync worker on first use and learn the auth state.
    /// Silent until the user connects: no tokens means SignedOut, and the
    /// UI offers Connect. Browser build: never runs (see the early return).
    fn ensure_gdrive_worker(&mut self) {
        // Browser build: Drive sync is a native-only feature; the section
        // stays hidden via `visible_sections` and the worker never starts.
        if cfg!(target_arch = "wasm32") {
            self.gdrive.mode = GdriveMode::Disabled;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.gdrive.worker.is_some() {
                return;
            }
            if !Self::gdrive_configured() {
                self.gdrive.mode = GdriveMode::Disabled;
                return;
            }
            let (job_tx, job_rx) = std::sync::mpsc::channel();
            let (ev_tx, ev_rx) = std::sync::mpsc::channel();
            let handle = gdrive::spawn_worker(Box::new(gdrive::KeyringTokenStore), job_rx, ev_tx);
            self.gdrive.worker = Some(GdriveWorker {
                tx: job_tx,
                rx: ev_rx,
                handle,
            });
            self.gdrive_send(gdrive::DriveJob::CheckAuth);
        }
    }

    /// Send a job when a worker exists and none is in flight.
    fn gdrive_send(&mut self, job: gdrive::DriveJob) -> bool {
        let Some(w) = self.gdrive.worker.as_ref() else {
            return false;
        };
        if self.gdrive.busy {
            return false;
        }
        if w.tx.send(job).is_err() {
            return false;
        }
        self.gdrive.busy = true;
        true
    }

    /// Drain worker events; called every frame so login URLs and merges
    /// land promptly. Follow-up jobs (merge-then-push) run inline.
    fn gdrive_poll(&mut self, ctx: &egui::Context) {
        let events: Vec<gdrive::DriveEvent> = self
            .gdrive
            .worker
            .as_ref()
            .map(|w| w.rx.try_iter().collect())
            .unwrap_or_default();
        for ev in events {
            self.gdrive_on_event(ctx, ev);
        }
    }

    /// Per-frame Drive tick: worker startup, event drain, quiet push after
    /// edits, and the background poll.
    fn gdrive_tick(&mut self, ctx: &egui::Context) {
        self.ensure_gdrive_worker();
        self.gdrive_poll(ctx);
        if self.gdrive.mode != GdriveMode::SignedIn {
            return;
        }
        let now = ctx.input(|i| i.time);
        // Edits coalesce: push once typing has been quiet a few seconds.
        if !self.gdrive.busy
            && self.gdrive.pending_push
            && self.gdrive.quiet_since_save() > Self::GDRIVE_PUSH_QUIET_SECS
        {
            self.gdrive.pending_push = false;
            self.gdrive_send(gdrive::DriveJob::Pull { then_push: true });
            return;
        }
        if !self.gdrive.busy && now - self.gdrive.last_poll > Self::GDRIVE_POLL_SECS {
            self.gdrive.last_poll = now;
            self.gdrive_send(gdrive::DriveJob::Pull { then_push: false });
        }
    }

    /// Handle one worker event. Runs on the UI thread with full app access.
    fn gdrive_on_event(&mut self, _ctx: &egui::Context, ev: gdrive::DriveEvent) {
        match ev {
            gdrive::DriveEvent::LoginUrl(url) => {
                gdrive::open_url(&url);
                self.status = "Continue signing in with Google in your browser…".to_string();
                // Login still in flight; busy stays true.
            }
            gdrive::DriveEvent::Authed { email } => {
                self.gdrive.mode = GdriveMode::SignedIn;
                self.gdrive.email = email.clone();
                self.gdrive.busy = false;
                self.status = if email.is_empty() {
                    "Signed in to Google Drive".to_string()
                } else {
                    format!("Signed in to Google Drive as {email}")
                };
                // Converge immediately: adopt remote edits, then push local.
                self.gdrive_send(gdrive::DriveJob::Pull { then_push: true });
            }
            gdrive::DriveEvent::SignedOut => {
                if self.gdrive.mode != GdriveMode::Disabled {
                    self.gdrive.mode = GdriveMode::SignedOut;
                }
                self.gdrive.email.clear();
                self.gdrive.busy = false;
            }
            gdrive::DriveEvent::AuthFailed(msg) => {
                self.gdrive.busy = false;
                if self.gdrive.mode == GdriveMode::SigningIn {
                    self.gdrive.mode = GdriveMode::SignedOut;
                }
                self.status = format!("Google Drive: {msg}");
            }
            gdrive::DriveEvent::Pulled {
                store_json,
                then_push,
            } => {
                if let Some(bytes) = store_json {
                    self.gdrive.remote_exists = true;
                    if Self::merge_store_bytes(
                        &mut self.groups,
                        &mut self.sheets,
                        &mut self.tombstones,
                        &mut self.grammar.dict_adds,
                        &mut self.grammar.dict_removes,
                        &mut self.created_dates,
                        &mut self.group_styles,
                        &mut self.keyword_styles,
                        &mut self.daily_words,
                        &bytes,
                        &mut self.sync_hashes,
                        "gdrive",
                    ) {
                        self.status = "Synced changes from Google Drive".to_string();
                        self.ensure_visible_selection();
                        self.reset_word_baseline();
                        self.save_library();
                    }
                }
                if then_push {
                    if let Some((json, files)) = self.gdrive_build_push() {
                        // Push supersedes the save-time dirty flag: it was
                        // built from just-merged memory. The Pull job is done,
                        // so clear busy before queueing the push (gdrive_send
                        // refuses while busy).
                        self.gdrive.pending_push = false;
                        self.gdrive.busy = false;
                        self.gdrive_send(gdrive::DriveJob::PushNow {
                            store_json: json,
                            files,
                        });
                    } else {
                        self.gdrive.busy = false;
                    }
                } else {
                    self.gdrive.busy = false;
                }
            }
            gdrive::DriveEvent::Pushed { store_hash } => {
                self.sync_hashes.insert("gdrive".to_string(), store_hash);
                self.gdrive.remote_exists = true;
                self.gdrive.last_synced = Some(SystemTime::now());
                self.gdrive.busy = false;
                self.status = "Synced to Google Drive".to_string();
            }
            gdrive::DriveEvent::SyncError(msg) => {
                self.gdrive.busy = false;
                self.status = format!("Google Drive sync failed: {msg}");
            }
        }
    }

    /// Build the upload payload from merged memory: the Google-only store
    /// file plus the staged mirror tree. `None` when there is nothing to
    /// sync and no remote folder to clean up (never summons the folder).
    fn gdrive_build_push(&mut self) -> Option<(Vec<u8>, Vec<(String, Vec<u8>)>)> {
        let (ggroups, gmap) = Self::partition_groups(&self.groups, Section::GoogleDrive);
        let gsheets = Self::partition_sheets(&self.sheets, &gmap, Section::GoogleDrive);
        let gtombs: Vec<Tombstone> = self
            .tombstones
            .iter()
            .filter(|t| t.section == Section::GoogleDrive)
            .cloned()
            .collect();
        if gsheets.is_empty() && gtombs.is_empty() && !self.gdrive.remote_exists {
            return None;
        }
        let saved = SavedLibrary {
            groups: ggroups,
            sheets: gsheets,
            tombstones: gtombs,
            sheet_order: Vec::new(),
            selection: SidebarSelection::Filter(SmartFilter::All),
            selected_sheet: 0,
            selected_sheets: Vec::new(),
            group_material: true,
            export_css: String::new(),
            export_css_name: String::new(),
            export_author: String::new(),
            export_language: "en".to_string(),
            export_cover: None,
            smart_quotes: false,
            style_guide_added: true,
            style_guide_version: Self::STYLE_GUIDE_VERSION,
            present_demo_added: true,
            attached_fonts: Vec::new(),
            attached_images: Vec::new(),
            export_format: ExportFormat::default(),
            editor_font_size: default_editor_font_size(),
            sidebars_visible: true,
            library_visible: None,
            sheets_visible: None,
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
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: self.grammar.enabled,
            spell_dialect: self.grammar.dialect,
            proof_language: self.grammar.language.clone(),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            focus_scope: self.focus_scope,
            style_visible: self.grammar.style_visible,
            created_dates: self.created_dates.clone(),
            group_styles: self.group_styles.clone(),
            keyword_styles: self.keyword_styles.clone(),
            dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
            dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
            dirty: false,
            version: 1,
        };
        let text = serde_json::to_string_pretty(&saved).ok()?;
        let stage = gdrive::staging_dir()?;
        if std::fs::create_dir_all(&stage).is_err() {
            return None;
        }
        self.sync_section_mirror(&stage, Section::GoogleDrive);
        let mut files = Vec::new();
        Self::collect_staging_files(&stage, &stage, &mut files);
        Some((text.into_bytes(), files))
    }

    /// Recursively read the staging dir as `(relative/path, bytes)` pairs.
    fn collect_staging_files(
        stage: &std::path::Path,
        dir: &std::path::Path,
        out: &mut Vec<(String, Vec<u8>)>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut names: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        names.sort();
        for path in names {
            if path.is_dir() {
                Self::collect_staging_files(stage, &path, out);
            } else if path.is_file() {
                if let Ok(rel) = path.strip_prefix(stage) {
                    if let Ok(bytes) = std::fs::read(&path) {
                        out.push((rel.to_string_lossy().replace('\\', "/"), bytes));
                    }
                }
            }
        }
    }

    /// Mark local state dirty for Drive after any save. Uploads go out
    /// after a short quiet period (see [`Self::gdrive_tick`]).
    fn gdrive_mark_dirty(&mut self) {
        if self.gdrive.mode != GdriveMode::SignedIn {
            return;
        }
        self.gdrive.pending_push = true;
        self.gdrive.last_edit = Some(SystemTime::now());
    }

    /// Set the interface scale (zoom factor), keeping it in the persisted
    /// window state so it survives restarts on this display.
    fn set_ui_scale(&mut self, scale: f32) {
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
    fn set_scroll_speed(&mut self, speed: f32) {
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
    fn persist_view_prefs(&mut self) {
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
    fn refresh_theme(&mut self) {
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
    fn save_custom_themes(&mut self) {
        custom_theme::save_all(
            Self::library_dir(),
            &self.custom_themes,
            self.active_custom.as_deref(),
        );
    }

    /// Whether in-app update checks may run. Headless screenshot runs,
    /// `ARIADNE_NO_UPDATE_CHECK=1` runs, and unit tests never touch the
    /// network. The browser build never checks: it is served, not installed.
    fn updates_enabled(&self) -> bool {
        if cfg!(target_arch = "wasm32") {
            return false;
        }
        !cfg!(test)
            && self.screenshot_path.is_none()
            && std::env::var("ARIADNE_NO_UPDATE_CHECK").is_err()
    }

    /// Start an update check on a background thread. No-op while a check
    /// is already in flight.
    fn update_check_now(&mut self) {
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
    fn update_tick(&mut self, ctx: &egui::Context) {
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

    /// Browser build: persist the whole library to its `localStorage` slot.
    /// Sync splits, mirrors, and hashes don't exist on web; a full quota
    /// surfaces once in the status bar instead of losing data silently.
    #[cfg(target_arch = "wasm32")]
    fn save_library_web(&mut self) {
        let sheet_order: Vec<String> = self.sheets.iter().map(|s| s.id.clone()).collect();
        let selection_id = match self.selection {
            SidebarSelection::Group(g) => self.groups.get(g).map(|gr| gr.id.clone()),
            SidebarSelection::Sheet(s) => self.sheets.get(s).map(|sh| sh.id.clone()),
            SidebarSelection::Filter(_) => None,
        };
        let selected_sheet_id = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        let selected_sheets_ids: Vec<String> = self
            .selected_sheets
            .iter()
            .filter_map(|i| self.sheets.get(*i).map(|s| s.id.clone()))
            .collect();
        let local_saved = SavedLibrary {
            version: 1,
            groups: self.groups.clone(),
            sheets: self.sheets.clone(),
            selection: self.selection,
            selected_sheet: self.selected_sheet,
            selected_sheets: self.selected_sheets.clone(),
            group_material: self.group_material,
            export_css: self.export_css.clone(),
            export_css_name: self.export_css_name.clone(),
            export_author: self.export_author.clone(),
            export_language: self.export_language.clone(),
            export_cover: self.export_cover.clone(),
            smart_quotes: self.smart_quotes,
            style_guide_added: self.style_guide_added,
            style_guide_version: self.style_guide_version,
            present_demo_added: self.present_demo_added,
            attached_fonts: self.attached_fonts.clone(),
            attached_images: self.attached_images.clone(),
            export_format: self.export_format,
            editor_font_size: self.editor_font_size,
            sidebars_visible: self.library_visible && self.sheets_visible,
            library_visible: Some(self.library_visible),
            sheets_visible: Some(self.sheets_visible),
            word_goal: self.word_goal,
            daily_goal: self.daily_goal,
            deadline: self.deadline,
            deadline_target: self.deadline_target,
            daily_words: self.daily_words.clone(),
            app_theme: self.app_theme,
            editor_font_family: self.editor_font_family.clone(),
            present_colors: self.present_colors.clone(),
            present_font_family: None,
            present_header_font: self.present_header_font.clone(),
            present_body_font: self.present_body_font.clone(),
            present_aspect: self.present_aspect,
            tombstones: self.tombstones.clone(),
            sheet_order,
            selection_id,
            selected_sheet_id,
            selected_sheets_ids,
            icloud_dir: None,
            grammar_enabled: self.grammar.enabled,
            spell_dialect: self.grammar.dialect,
            proof_language: self.grammar.language.clone(),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            focus_scope: self.focus_scope,
            style_visible: self.grammar.style_visible,
            created_dates: self.created_dates.clone(),
            group_styles: self.group_styles.clone(),
            keyword_styles: self.keyword_styles.clone(),
            dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
            dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
            dirty: false,
        };
        match serde_json::to_string(&local_saved) {
            Ok(text) => {
                if crate::web::store_text(crate::web::LIBRARY_KEY, &text) {
                    self.note_save_success();
                } else {
                    self.note_save_failure(
                        "Browser storage is full or unavailable; changes are kept for this session only",
                    );
                    if crate::web::note_quota_once() {
                        self.status =
                            "Browser storage is full: changes are kept for this session only"
                                .to_string();
                    }
                }
            }
            Err(e) => self.note_save_failure(format!("Could not encode the library: {e}")),
        }
    }

    /// Record a failed local write: the status bar turns red and a bounded
    /// retry is scheduled. Data stays in memory, so nothing is lost yet.
    fn note_save_failure(&mut self, reason: impl Into<String>) {
        self.save_error = Some(reason.into());
        self.save_retry_at = Some(Instant::now() + Duration::from_secs(5));
    }

    /// Clear the failure state after a successful local write.
    fn note_save_success(&mut self) {
        self.save_error = None;
        self.save_retry_at = None;
    }

    /// Quiet period after the last edit before the deferred save runs.
    const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
    /// Delay between automatic retries of a failed local save.
    const SAVE_RETRY: Duration = Duration::from_secs(5);

    /// Defer a save until typing/navigation settles. Discrete actions that
    /// must be durable immediately still call [`Self::save_library`].
    fn schedule_save(&mut self) {
        self.save_pending = true;
        self.save_due = Some(Instant::now() + Self::SAVE_DEBOUNCE);
    }

    /// Flush the deferred save when due. Returns the wait until it is due.
    fn poll_pending_save(&mut self) -> Option<Duration> {
        if !self.save_pending {
            return None;
        }
        let now = Instant::now();
        match self.save_due {
            Some(due) if now < due => Some(due - now),
            _ => {
                self.save_library();
                None
            }
        }
    }

    /// Retry a failed local save. Returns the wait until the next attempt.
    fn poll_save_retry(&mut self) -> Option<Duration> {
        if self.save_error.is_none() {
            self.save_retry_at = None;
            return None;
        }
        let now = Instant::now();
        match self.save_retry_at {
            Some(at) if now < at => Some(at - now),
            _ => {
                self.save_retry_at = None;
                self.save_library();
                None
            }
        }
    }

    /// Drive deferred saves and retries from the frame loop. Requests a
    /// repaint at the deadline so a save still happens after typing stops.
    fn poll_saves(&mut self, ctx: &egui::Context) {
        if let Some(wait) = self.poll_pending_save() {
            ctx.request_repaint_after(wait);
        }
        if let Some(wait) = self.poll_save_retry() {
            ctx.request_repaint_after(wait);
        }
    }

    /// Write groups, sheets and selection to disk. Errors are ignored on
    /// purpose: the app must keep working even without a writable folder.
    ///
    /// The library is split across stores: Documents/GoogleDrive sections
    /// live in the local `library.json`; the iCloud section lives in the
    /// iCloud store (`icloud_store_dir`); the GoogleDrive section additionally
    /// syncs to a user-visible Google Drive folder (see [`Self::gdrive_tick`]).
    /// Before writing, each local store file is re-read: if it changed since
    /// we last saw it (another device), it is merged in first so saves never
    /// clobber remote edits.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn save_library(&mut self) {
        // Any explicit save supersedes a pending autosave.
        self.save_pending = false;
        self.save_due = None;
        // Browser build: single localStorage slot, no store split or merge.
        #[cfg(target_arch = "wasm32")]
        {
            self.save_library_web();
            return;
        }
        let Some(local_path) = Self::library_path() else {
            self.note_save_failure("No writable app-data folder is available");
            return;
        };
        let Some(local_dir) = local_path.parent().map(|p| p.to_path_buf()) else {
            self.note_save_failure("The library path has no parent folder");
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&local_dir) {
            self.note_save_failure(format!("Could not create {}: {e}", local_dir.display()));
            return;
        }
        let anchor = self.icloud_dir.clone();
        let icloud_path = Self::icloud_library_path(anchor.as_deref());

        // Merge any external changes into memory first, so what follows is
        // a merged save rather than a blind overwrite. The local store is
        // included so a second app instance (or an external edit) cannot be
        // clobbered by this one.
        let mut synced_note = false;
        if Self::merge_store_file(
            &mut self.groups,
            &mut self.sheets,
            &mut self.tombstones,
            &mut self.grammar.dict_adds,
            &mut self.grammar.dict_removes,
            &mut self.created_dates,
            &mut self.group_styles,
            &mut self.keyword_styles,
            &mut self.daily_words,
            &local_path,
            &mut self.sync_hashes,
            "local",
        ) {
            synced_note = true;
        }
        if let Some(ref ipath) = icloud_path {
            if Self::merge_store_file(
                &mut self.groups,
                &mut self.sheets,
                &mut self.tombstones,
                &mut self.grammar.dict_adds,
                &mut self.grammar.dict_removes,
                &mut self.created_dates,
                &mut self.group_styles,
                &mut self.keyword_styles,
                &mut self.daily_words,
                ipath,
                &mut self.sync_hashes,
                "icloud",
            ) {
                synced_note = true;
            }
        }
        if synced_note {
            self.status = "Synced changes from another device".to_string();
            self.ensure_visible_selection();
            self.reset_word_baseline();
        }

        // Partition memory into per-store parts with file-local indices.
        // The local file keeps the full library (all sections, merged
        // indices); the iCloud file holds only the iCloud section.
        let (icloud_groups, icloud_gmap) = Self::partition_groups(&self.groups, Section::ICloud);
        let icloud_sheets = Self::partition_sheets(&self.sheets, &icloud_gmap, Section::ICloud);
        let icloud_tombs: Vec<Tombstone> = self
            .tombstones
            .iter()
            .filter(|t| t.section == Section::ICloud)
            .cloned()
            .collect();

        let sheet_order: Vec<String> = self.sheets.iter().map(|s| s.id.clone()).collect();
        let selection_id = match self.selection {
            SidebarSelection::Group(g) => self.groups.get(g).map(|gr| gr.id.clone()),
            SidebarSelection::Sheet(s) => self.sheets.get(s).map(|sh| sh.id.clone()),
            SidebarSelection::Filter(_) => None,
        };
        let selected_sheet_id = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        let selected_sheets_ids: Vec<String> = self
            .selected_sheets
            .iter()
            .filter_map(|i| self.sheets.get(*i).map(|s| s.id.clone()))
            .collect();

        let local_saved = SavedLibrary {
            version: 1,
            groups: self.groups.clone(),
            sheets: self.sheets.clone(),
            selection: self.selection,
            selected_sheet: self.selected_sheet,
            selected_sheets: self.selected_sheets.clone(),
            group_material: self.group_material,
            export_css: self.export_css.clone(),
            export_css_name: self.export_css_name.clone(),
            export_author: self.export_author.clone(),
            export_language: self.export_language.clone(),
            export_cover: self.export_cover.clone(),
            smart_quotes: self.smart_quotes,
            style_guide_added: self.style_guide_added,
            style_guide_version: self.style_guide_version,
            present_demo_added: self.present_demo_added,
            attached_fonts: self.attached_fonts.clone(),
            attached_images: self.attached_images.clone(),
            export_format: self.export_format,
            editor_font_size: self.editor_font_size,
            sidebars_visible: self.library_visible && self.sheets_visible,
            library_visible: Some(self.library_visible),
            sheets_visible: Some(self.sheets_visible),
            word_goal: self.word_goal,
            daily_goal: self.daily_goal,
            deadline: self.deadline,
            deadline_target: self.deadline_target,
            daily_words: self.daily_words.clone(),
            app_theme: self.app_theme,
            editor_font_family: self.editor_font_family.clone(),
            present_colors: self.present_colors.clone(),
            present_font_family: None,
            present_header_font: self.present_header_font.clone(),
            present_body_font: self.present_body_font.clone(),
            present_aspect: self.present_aspect,
            tombstones: self.tombstones.clone(),
            sheet_order,
            selection_id,
            selected_sheet_id,
            selected_sheets_ids,
            icloud_dir: anchor,
            grammar_enabled: self.grammar.enabled,
            spell_dialect: self.grammar.dialect,
            proof_language: self.grammar.language.clone(),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            focus_scope: self.focus_scope,
            style_visible: self.grammar.style_visible,
            created_dates: self.created_dates.clone(),
            group_styles: self.group_styles.clone(),
            keyword_styles: self.keyword_styles.clone(),
            dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
            dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
            dirty: false,
        };
        let local_bytes = match serde_json::to_vec_pretty(&local_saved) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.note_save_failure(format!("Could not encode the library: {e}"));
                return;
            }
        };
        if Self::atomic_write(&local_path, &local_bytes) {
            self.sync_hashes
                .insert("local".to_string(), Self::hash_bytes(&local_bytes));
            self.note_save_success();
        } else {
            self.note_save_failure(format!(
                "Could not write {} (disk full, read-only, or permission denied)",
                local_path.display()
            ));
            return;
        }

        // The iCloud store holds only the iCloud section (globals ride in
        // the local file). Skip creating it until there is something to
        // sync — an empty group alone doesn't summon the folder.
        if let Some(ipath) = icloud_path {
            let has_content = !icloud_sheets.is_empty() || !icloud_tombs.is_empty();
            if has_content || ipath.exists() {
                let icloud_saved = SavedLibrary {
                    groups: icloud_groups,
                    sheets: icloud_sheets,
                    tombstones: icloud_tombs,
                    sheet_order: Vec::new(),
                    selection: SidebarSelection::Filter(SmartFilter::All),
                    selected_sheet: 0,
                    selected_sheets: Vec::new(),
                    group_material: true,
                    export_css: String::new(),
                    export_css_name: "Built-in".to_string(),
                    export_author: String::new(),
                    export_language: "en".to_string(),
                    export_cover: None,
                    smart_quotes: false,
                    style_guide_added: true,
                    style_guide_version: Self::STYLE_GUIDE_VERSION,
                    present_demo_added: true,
                    attached_fonts: Vec::new(),
                    attached_images: Vec::new(),
                    export_format: ExportFormat::default(),
                    editor_font_size: default_editor_font_size(),
                    sidebars_visible: true,
                    library_visible: None,
                    sheets_visible: None,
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
                    selection_id: None,
                    selected_sheet_id: None,
                    selected_sheets_ids: Vec::new(),
                    icloud_dir: None,
                    grammar_enabled: true,
                    spell_dialect: crate::SpellDialect::American,
                    proof_language: "en".to_string(),
                    typewriter: false,
                    focus_mode: false,
                    focus_scope: FocusScope::default(),
                    style_visible: false,
                    created_dates: self.created_dates.clone(),
                    group_styles: self.group_styles.clone(),
                    keyword_styles: self.keyword_styles.clone(),
                    dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
                    dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
                    dirty: false,
                    version: 1,
                };
                if let Ok(text) = serde_json::to_string_pretty(&icloud_saved) {
                    if Self::atomic_write(&ipath, text.as_bytes()) {
                        self.sync_hashes
                            .insert("icloud".to_string(), Self::hash_bytes(text.as_bytes()));
                    } else {
                        // The local file already holds everything, so this is
                        // a sync warning rather than a "not saved" state.
                        self.status = format!(
                            "Saved locally; could not write the iCloud copy at {}",
                            ipath.display()
                        );
                    }
                }
                // Mirror the synced section as folders + Markdown, plus the
                // attachments those sheets reference.
                if let Some(store_dir) = ipath.parent() {
                    self.sync_section_mirror(store_dir, Section::ICloud);
                }
            }
        }
        // Google Drive uploads go out after a quiet period (the worker owns
        // the network); mark here so no save path has to think about it.
        self.gdrive_mark_dirty();
    }

    /// Re-read a store file; if its bytes differ from our last write, merge
    /// it into memory first so saves never clobber another device's edits.
    /// Unparseable files are skipped (transient iCloud partial, retried next
    /// save). Returns true when the merge changed memory.
    fn merge_store_file(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
        dict_adds: &mut std::collections::BTreeSet<String>,
        dict_removes: &mut std::collections::BTreeSet<String>,
        created_dates: &mut std::collections::HashMap<String, SystemTime>,
        group_styles: &mut std::collections::HashMap<String, GroupStyle>,
        keyword_styles: &mut std::collections::HashMap<String, KeywordStyle>,
        daily_words: &mut std::collections::HashMap<String, u64>,
        path: &std::path::Path,
        sync_hashes: &mut std::collections::HashMap<String, u64>,
        key: &str,
    ) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        Self::merge_store_bytes(
            groups,
            sheets,
            tombs,
            dict_adds,
            dict_removes,
            created_dates,
            group_styles,
            keyword_styles,
            daily_words,
            &bytes,
            sync_hashes,
            key,
        )
    }

    /// Merge downloaded store bytes (file or Drive payload) into memory.
    /// Hash-gated on `key` so unchanged bytes are a no-op. Returns true when
    /// the merge changed memory.
    fn merge_store_bytes(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
        dict_adds: &mut std::collections::BTreeSet<String>,
        dict_removes: &mut std::collections::BTreeSet<String>,
        created_dates: &mut std::collections::HashMap<String, SystemTime>,
        group_styles: &mut std::collections::HashMap<String, GroupStyle>,
        keyword_styles: &mut std::collections::HashMap<String, KeywordStyle>,
        daily_words: &mut std::collections::HashMap<String, u64>,
        bytes: &[u8],
        sync_hashes: &mut std::collections::HashMap<String, u64>,
        key: &str,
    ) -> bool {
        let hash = Self::hash_bytes(bytes);
        if sync_hashes.get(key) == Some(&hash) {
            return false;
        }
        let before = (groups.len(), sheets.len(), tombs.len());
        let Ok(store) = serde_json::from_slice::<SavedLibrary>(&bytes) else {
            return false;
        };
        if store.version != 1 {
            return false;
        }
        // Baseline what we saw: identical bytes skip the merge next time
        // without needing a save to record the hash first.
        sync_hashes.insert(key.to_string(), hash);
        // Custom dictionary words union across stores, same as tombstones.
        grammar::merge_word_sets(
            dict_adds,
            dict_removes,
            &store.dictionary_adds,
            &store.dictionary_removes,
        );
        // Presentation and metric side maps union by UUID/text key, like
        // the custom dictionary. Local values win on a conflict.
        for (k, v) in &store.created_dates {
            created_dates.entry(k.clone()).or_insert(*v);
        }
        // Presentation maps carry a timestamp now: newest wins, so icon,
        // colour, sort and keyword edits converge across devices.
        for (k, v) in &store.group_styles {
            match group_styles.get(k) {
                Some(local) if local.modified >= v.modified => {}
                _ => {
                    group_styles.insert(k.clone(), v.clone());
                }
            }
        }
        for (k, v) in &store.keyword_styles {
            match keyword_styles.get(k) {
                Some(local) if local.modified >= v.modified => {}
                _ => {
                    keyword_styles.insert(k.clone(), v.clone());
                }
            }
        }
        for (k, v) in &store.daily_words {
            let entry = daily_words.entry(k.clone()).or_insert(0);
            *entry = (*entry).max(*v);
        }
        // Files are section-pure by construction; the merge itself is
        // UUID-based and needs no section filtering.
        let mut pseudo = SavedLibrary {
            version: 1,
            groups: store.groups,
            sheets: store.sheets,
            selection: SidebarSelection::Filter(SmartFilter::All),
            selected_sheet: 0,
            selected_sheets: Vec::new(),
            group_material: true,
            export_css: String::new(),
            export_css_name: String::new(),
            export_author: String::new(),
            export_language: "en".to_string(),
            export_cover: None,
            smart_quotes: false,
            style_guide_added: true,
            style_guide_version: Self::STYLE_GUIDE_VERSION,
            present_demo_added: true,
            attached_fonts: Vec::new(),
            attached_images: Vec::new(),
            export_format: ExportFormat::default(),
            editor_font_size: default_editor_font_size(),
            sidebars_visible: true,
            library_visible: None,
            sheets_visible: None,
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
            tombstones: store.tombstones,
            sheet_order: Vec::new(),
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: true,
            spell_dialect: crate::SpellDialect::American,
            proof_language: "en".to_string(),
            typewriter: false,
            focus_mode: false,
            focus_scope: store.focus_scope,
            style_visible: false,
            created_dates: store.created_dates,
            group_styles: store.group_styles,
            keyword_styles: store.keyword_styles,
            dictionary_adds: store.dictionary_adds,
            dictionary_removes: store.dictionary_removes,
            dirty: false,
        };
        let rep = Self::merge_store_content(groups, sheets, tombs, &pseudo);
        let changed = rep.changed()
            || groups.len() != before.0
            || sheets.len() != before.1
            || tombs.len() != before.2;
        changed
    }

    /// Stable global order: sheets listed in `order` keep that sequence;
    /// unknown UUIDs (new remote sheets) keep file order at the end.
    fn sort_sheets_by_uuid(sheets: &mut Vec<Sheet>, order: &[String]) {
        if order.is_empty() {
            return;
        }
        let pos: std::collections::HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let mut idx: Vec<usize> = (0..sheets.len()).collect();
        // Stable: unknowns (usize::MAX) keep their relative file order.
        idx.sort_by_key(|&i| {
            pos.get(sheets[i].id.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        let mut owned: Vec<Option<Sheet>> = std::mem::take(sheets).into_iter().map(Some).collect();
        sheets.extend(
            idx.into_iter()
                .map(|i| owned[i].take().expect("slot filled once")),
        );
    }

    /// Remap index-based selection to merged positions via stable UUIDs.
    /// Falls back to the stored indices when UUIDs are absent (old saves).
    fn remap_selection_by_uuid(saved: &mut SavedLibrary) {
        let find_group = |id: &str| saved.groups.iter().position(|g| g.id == id);
        let find_sheet = |id: &str| saved.sheets.iter().position(|s| s.id == id);
        if let Some(ref gid) = saved.selection_id.clone() {
            match saved.selection {
                SidebarSelection::Group(_) => {
                    if let Some(i) = find_group(gid) {
                        saved.selection = SidebarSelection::Group(i);
                    }
                }
                SidebarSelection::Sheet(_) => {
                    if let Some(i) = find_sheet(gid) {
                        saved.selection = SidebarSelection::Sheet(i);
                    }
                }
                SidebarSelection::Filter(_) => {}
            }
        }
        if let Some(ref sid) = saved.selected_sheet_id.clone() {
            if let Some(i) = find_sheet(sid) {
                saved.selected_sheet = i;
            }
        }
        if !saved.selected_sheets_ids.is_empty() {
            let remapped: Vec<usize> = saved
                .selected_sheets_ids
                .iter()
                .filter_map(|id| find_sheet(id))
                .collect();
            if !remapped.is_empty() {
                saved.selected_sheets = remapped;
            }
        }
    }

    /// Rebuild from the iCloud store alone when the local file is missing
    /// or unreadable. Returns `None` (caller falls back to samples) when the
    /// store holds nothing either. Marked dirty so the next save converges
    /// both stores without minting sample duplicates.
    /// Browser build: load the library from its `localStorage` slot.
    /// Missing, corrupt, or version-skewed saves fall back to samples,
    /// exactly like a missing or corrupt native file.
    #[cfg(target_arch = "wasm32")]
    fn load_library_web() -> Option<SavedLibrary> {
        let text = crate::web::load_text(crate::web::LIBRARY_KEY)?;
        if text.is_empty() {
            return None;
        }
        // A corrupt slot must never be silently replaced by samples: the
        // first-run save would overwrite the only copy. Keep the raw text
        // under a recovery key so the user can still download it.
        let parsed: Option<SavedLibrary> = match serde_json::from_str(&text) {
            Ok(saved) => Some(saved),
            Err(_) => {
                crate::web::store_text(crate::web::LIBRARY_BACKUP_KEY, &text);
                None
            }
        };
        let saved = parsed?;
        if saved.version != 1 {
            crate::web::store_text(crate::web::LIBRARY_BACKUP_KEY, &text);
            return None;
        }
        if saved.groups.is_empty() && saved.sheets.is_empty() {
            return None;
        }
        Some(saved)
    }

    fn load_icloud_fallback() -> Option<SavedLibrary> {
        // Browser build: no synced stores exist on web.
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let ipath = Self::icloud_library_path(None)?;
        let ibytes = std::fs::read(&ipath).ok()?;
        if ibytes.is_empty() {
            return None;
        }
        let istore: SavedLibrary = serde_json::from_slice(&ibytes).ok()?;
        if istore.version != 1 {
            return None;
        }
        if istore.groups.is_empty() && istore.sheets.is_empty() {
            return None;
        }
        let mut groups = istore.groups.clone();
        let mut sheets = istore.sheets.clone();
        let mut tombs = istore.tombstones.clone();
        if Self::dedupe_duplicate_groups(&mut groups, &mut sheets, &mut tombs) {
            // repaired; saved below via dirty
        }
        let sheet_order: Vec<String> = sheets.iter().map(|s| s.id.clone()).collect();
        Some(SavedLibrary {
            version: 1,
            groups,
            sheets,
            selection: SidebarSelection::Filter(SmartFilter::All),
            selected_sheet: 0,
            selected_sheets: Vec::new(),
            group_material: true,
            export_css: String::new(),
            export_css_name: "Built-in".to_string(),
            export_author: String::new(),
            export_language: "en".to_string(),
            export_cover: None,
            smart_quotes: false,
            style_guide_added: true,
            style_guide_version: Self::STYLE_GUIDE_VERSION,
            present_demo_added: true,
            attached_fonts: Vec::new(),
            attached_images: Vec::new(),
            export_format: ExportFormat::default(),
            editor_font_size: default_editor_font_size(),
            sidebars_visible: true,
            library_visible: None,
            sheets_visible: None,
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
            tombstones: tombs,
            sheet_order,
            selection_id: None,
            selected_sheet_id: None,
            selected_sheets_ids: Vec::new(),
            icloud_dir: None,
            grammar_enabled: true,
            spell_dialect: crate::SpellDialect::American,
            proof_language: "en".to_string(),
            typewriter: false,
            focus_mode: false,
            focus_scope: istore.focus_scope,
            style_visible: false,
            created_dates: istore.created_dates.clone(),
            group_styles: istore.group_styles.clone(),
            keyword_styles: istore.keyword_styles.clone(),
            dictionary_adds: istore.dictionary_adds.clone(),
            dictionary_removes: istore.dictionary_removes.clone(),
            dirty: true,
        })
    }

    /// Load a previously saved library, or `None` to fall back to samples.
    ///
    /// The local file holds the whole library (all sections). The iCloud
    /// store file holds the iCloud section as sync transport; it and any
    /// iCloud conflict siblings are union-merged here (with per-sheet
    /// conflict copies on real divergence). Selection is remapped by stable
    /// UUID and the global sheet order restored.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn load_library() -> Option<SavedLibrary> {
        // Browser build: single localStorage slot, no store split or merge.
        #[cfg(target_arch = "wasm32")]
        {
            return Self::load_library_web();
        }
        Self::migrate_legacy_library();
        let path = Self::library_path()?;
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(_) => return Self::load_icloud_fallback(),
        };
        let mut saved: SavedLibrary =
            match serde_json::from_str(std::str::from_utf8(&bytes).unwrap_or("")) {
                Ok(s) => s,
                Err(_) => {
                    // Never strand the user on a corrupt file: quarantine it
                    // for inspection, then rebuild from the iCloud store when
                    // it holds data instead of falling back to blank samples.
                    // Samples mint fresh random UUIDs (including a new "Inbox"),
                    // which would union-merge with the surviving store copies
                    // as permanent duplicates.
                    if !bytes.is_empty() {
                        let backup = path.with_extension(format!(
                            "corrupt-{}",
                            SystemTime::now()
                                .duration_since(SystemTime::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0)
                        ));
                        let _ = std::fs::rename(&path, backup);
                    }
                    return Self::load_icloud_fallback();
                }
            };
        if saved.version != 1 {
            return Self::load_icloud_fallback().or(None);
        }

        // Union the iCloud store file, if any. Files written by older builds
        // never had per-store splits; their ICloud content simply merges in.
        let anchor = saved.icloud_dir.clone();
        if let Some(ipath) = Self::icloud_library_path(anchor.as_deref()) {
            if let Ok(ibytes) = std::fs::read(&ipath) {
                if let Ok(istore) = serde_json::from_slice::<SavedLibrary>(&ibytes) {
                    if istore.version == 1 {
                        let mut groups = std::mem::take(&mut saved.groups);
                        let mut sheets = std::mem::take(&mut saved.sheets);
                        let mut tombs = std::mem::take(&mut saved.tombstones);
                        let rep = Self::merge_store_content(
                            &mut groups,
                            &mut sheets,
                            &mut tombs,
                            &istore,
                        );
                        if rep.changed() {
                            saved.dirty = true;
                        }
                        saved.groups = groups;
                        saved.sheets = sheets;
                        saved.tombstones = tombs;
                        // Creation dates and group presentation ride along
                        // by UUID (the merge only covers structure).
                        for (k, v) in &istore.created_dates {
                            saved.created_dates.entry(k.clone()).or_insert(*v);
                        }
                        for (k, v) in &istore.group_styles {
                            match saved.group_styles.get(k) {
                                Some(local) if local.modified >= v.modified => {}
                                _ => {
                                    saved.group_styles.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        for (k, v) in &istore.keyword_styles {
                            match saved.keyword_styles.get(k) {
                                Some(local) if local.modified >= v.modified => {}
                                _ => {
                                    saved.keyword_styles.insert(k.clone(), v.clone());
                                }
                            }
                        }
                        for (k, v) in &istore.daily_words {
                            let entry = saved.daily_words.entry(k.clone()).or_insert(0);
                            *entry = (*entry).max(*v);
                        }
                        // Custom dictionary words union across stores.
                        let mut adds: std::collections::BTreeSet<String> =
                            saved.dictionary_adds.iter().cloned().collect();
                        let mut removes: std::collections::BTreeSet<String> =
                            saved.dictionary_removes.iter().cloned().collect();
                        grammar::merge_word_sets(
                            &mut adds,
                            &mut removes,
                            &istore.dictionary_adds,
                            &istore.dictionary_removes,
                        );
                        saved.dictionary_adds = adds.into_iter().collect();
                        saved.dictionary_removes = removes.into_iter().collect();
                    }
                }
            }
            // Absorb iCloud conflict siblings (whole-file copies iCloud
            // created on simultaneous edits), then archive them so each is
            // processed exactly once. Nothing is deleted.
            for sibling in Self::icloud_conflict_siblings(&ipath) {
                if let Ok(cbytes) = std::fs::read(&sibling) {
                    if let Ok(cstore) = serde_json::from_slice::<SavedLibrary>(&cbytes) {
                        if cstore.version == 1 {
                            let mut groups = std::mem::take(&mut saved.groups);
                            let mut sheets = std::mem::take(&mut saved.sheets);
                            let mut tombs = std::mem::take(&mut saved.tombstones);
                            let rep = Self::merge_store_content(
                                &mut groups,
                                &mut sheets,
                                &mut tombs,
                                &cstore,
                            );
                            if rep.changed() {
                                saved.dirty = true;
                            }
                            saved.groups = groups;
                            saved.sheets = sheets;
                            saved.tombstones = tombs;
                            for (k, v) in &cstore.created_dates {
                                saved.created_dates.entry(k.clone()).or_insert(*v);
                            }
                            for (k, v) in &cstore.group_styles {
                                match saved.group_styles.get(k) {
                                    Some(local) if local.modified >= v.modified => {}
                                    _ => {
                                        saved.group_styles.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                            for (k, v) in &cstore.keyword_styles {
                                match saved.keyword_styles.get(k) {
                                    Some(local) if local.modified >= v.modified => {}
                                    _ => {
                                        saved.keyword_styles.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                            for (k, v) in &cstore.daily_words {
                                let entry = saved.daily_words.entry(k.clone()).or_insert(0);
                                *entry = (*entry).max(*v);
                            }
                            let mut adds: std::collections::BTreeSet<String> =
                                saved.dictionary_adds.iter().cloned().collect();
                            let mut removes: std::collections::BTreeSet<String> =
                                saved.dictionary_removes.iter().cloned().collect();
                            grammar::merge_word_sets(
                                &mut adds,
                                &mut removes,
                                &cstore.dictionary_adds,
                                &cstore.dictionary_removes,
                            );
                            saved.dictionary_adds = adds.into_iter().collect();
                            saved.dictionary_removes = removes.into_iter().collect();
                        }
                    }
                }
                if let Some(parent) =
                    Self::library_path().and_then(|p| p.parent().map(|p| p.to_path_buf()))
                {
                    let archive = parent.join("conflict-archive");
                    let _ = std::fs::create_dir_all(&archive);
                    if let Some(name) = sibling.file_name() {
                        let _ = std::fs::rename(
                            &sibling,
                            archive.join(format!(
                                "{}-{}",
                                SystemTime::now()
                                    .duration_since(SystemTime::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0),
                                name.to_string_lossy()
                            )),
                        );
                    }
                }
            }
        }

        // Collapse value-identical folders minted with distinct UUIDs by
        // legacy imports or corrupt fallbacks; tombstones the losers so the
        // next save converges every store.
        if Self::dedupe_duplicate_groups(
            &mut saved.groups,
            &mut saved.sheets,
            &mut saved.tombstones,
        ) {
            saved.dirty = true;
        }
        // Repair section drift (old saves predate per-sheet sections), then
        // restore the global order with unknown sheets appended in file order.
        for sheet in saved.sheets.iter_mut() {
            if let Some(g) = sheet.group {
                if let Some(gr) = saved.groups.get(g) {
                    sheet.section = gr.section;
                }
            }
        }
        // An empty merged library means samples, same as before.
        if saved.groups.is_empty() && saved.sheets.is_empty() {
            return None;
        }
        Self::sort_sheets_by_uuid(&mut saved.sheets, &saved.sheet_order);
        Self::remap_selection_by_uuid(&mut saved);
        Some(saved)
    }

    /// Handle Return inside a list: continue the item, or end the list when
    /// the current item is empty. Returns the new text plus the new cursor
    /// position as a char index. Returns `None` for non-list lines so the
    /// editor keeps its normal behaviour.
    fn handle_list_enter(text: &str, char_idx: usize) -> Option<(String, usize)> {
        let total_chars = text.chars().count();
        let char_idx = char_idx.min(total_chars);
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        let line_start = text[..byte_idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end_rel = text[byte_idx..]
            .find('\n')
            .map(|p| byte_idx + p)
            .unwrap_or(text.len());
        let line = &text[line_start..line_end_rel];
        let indent_len = line.len() - line.trim_start().len();
        let indent = &line[..indent_len];
        let after_indent = &line[indent_len..];

        // Detect the list marker and the marker to use for the next item.
        let mut marker_len = 0;
        let mut next_marker: Option<String> = None;
        for prefix in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
            if let Some(_rest) = after_indent.strip_prefix(prefix) {
                marker_len = prefix.len();
                next_marker = Some(if prefix == "- [x] " || prefix == "- [X] " {
                    "- [ ] ".to_string()
                } else {
                    prefix.to_string()
                });
                break;
            }
        }
        if marker_len == 0 {
            // Numbered item like `12. ` — continue with the next number.
            let mut digits = 0;
            for c in after_indent.chars() {
                if c.is_ascii_digit() {
                    digits += c.len_utf8();
                } else {
                    break;
                }
            }
            if digits > 0 && after_indent[digits..].starts_with(". ") {
                let n: usize = after_indent[..digits].parse().unwrap_or(0);
                marker_len = digits + 2;
                next_marker = Some(format!("{}. ", n.saturating_add(1)));
            }
        }
        let next_marker = next_marker?;
        let marker_end = indent_len + marker_len;
        let rest = &line[marker_end.min(line.len())..];

        let mut out = String::with_capacity(text.len() + next_marker.len() + 2);
        out.push_str(&text[..line_start]);
        let new_cursor: usize;
        if rest.trim().is_empty() {
            // Empty item: drop the marker, new line stays plain.
            out.push_str(indent);
            out.push('\n');
            out.push_str(indent);
            new_cursor = text[..line_start].chars().count() + indent.chars().count() * 2 + 1;
        } else {
            // Split the item at the cursor (clamped past the marker).
            let mut split = byte_idx.saturating_sub(line_start);
            if split < marker_end {
                split = marker_end;
            }
            if split > line.len() {
                split = line.len();
            }
            let left = &line[..split];
            let right = &line[split..];
            out.push_str(left);
            out.push('\n');
            out.push_str(indent);
            out.push_str(&next_marker);
            new_cursor = (text[..line_start].to_string() + left + "\n" + indent + &next_marker)
                .chars()
                .count();
            out.push_str(right);
        }
        out.push_str(&text[line_end_rel..]);
        Some((out, new_cursor))
    }

    /// Tab / Shift-Tab on a list item: nest (two spaces) or unnest it.
    /// Shift-Tab also works on any indented line. Returns the new text plus
    /// the new caret (char) index, or `None` to let egui handle the key.
    fn handle_list_tab(text: &str, char_idx: usize, outdent: bool) -> Option<(String, usize)> {
        let total_chars = text.chars().count();
        let char_idx = char_idx.min(total_chars);
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        let line_start = text[..byte_idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end_rel = text[byte_idx..]
            .find('\n')
            .map(|p| byte_idx + p)
            .unwrap_or(text.len());
        let line = &text[line_start..line_end_rel];
        let indent_len = line.len() - line.trim_start().len();
        let after_indent = &line[indent_len..];
        let line_chars_before = text[..line_start].chars().count();
        if outdent {
            // One level is a tab or up to two spaces (our nest unit).
            let remove: usize = if line.starts_with('\t') {
                1
            } else {
                let spaces = line.chars().take_while(|c| *c == ' ').count().min(2);
                if spaces == 0 {
                    return None;
                }
                spaces
            };
            let remove_bytes: usize = line.chars().take(remove).map(|c| c.len_utf8()).sum();
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..line_start]);
            out.push_str(&line[remove_bytes..]);
            out.push_str(&text[line_end_rel..]);
            let caret_in_line = char_idx - line_chars_before;
            let new_caret = line_chars_before + caret_in_line.saturating_sub(remove);
            Some((out, new_caret))
        } else {
            let is_list = ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "]
                .iter()
                .any(|p| after_indent.starts_with(p))
                || Self::numbered_marker(after_indent).is_some();
            if !is_list {
                return None;
            }
            let mut out = String::with_capacity(text.len() + 2);
            out.push_str(&text[..line_start]);
            out.push_str("  ");
            out.push_str(&text[line_start..]);
            Some((out, char_idx + 2))
        }
    }

    fn inferred_title(content: &str) -> String {
        for line in content.lines() {
            let mut t = line.trim();
            if t.is_empty() {
                continue;
            }
            // Image lines never become the title.
            if Self::is_image_line(t) {
                continue;
            }
            for prefix in [
                "# ", "## ", "### ", "> ", "- [ ] ", "- [x] ", "- [X] ", "- ", "* ",
            ] {
                if let Some(rest) = t.strip_prefix(prefix) {
                    t = rest.trim_start();
                    break;
                }
            }
            let clean = t
                .replace("**", "")
                .replace("__", "")
                .replace('*', "")
                .trim()
                .to_string();
            if clean.is_empty() {
                continue;
            }
            if clean.chars().count() > 60 {
                let trunc: String = clean.chars().take(57).collect();
                if let Some(pos) = trunc.rfind(' ') {
                    return format!("{}…", &trunc[..pos]);
                }
                return format!("{trunc}…");
            }
            return clean;
        }
        "Untitled".to_string()
    }

    fn url_at_char(text: &str, char_idx: usize) -> Option<String> {
        let byte_idx: usize = text.chars().take(char_idx).map(|c| c.len_utf8()).sum();
        // markdown links [text](url)
        let mut search = 0;
        while search < text.len() {
            let Some(open_rel) = text[search..].find('[') else {
                break;
            };
            let open = search + open_rel;
            let Some(close_b_rel) = text[open..].find(']') else {
                break;
            };
            let close_b = open + close_b_rel;
            if text[close_b..].starts_with("](") {
                if let Some(close_p_rel) = text[close_b + 2..].find(')') {
                    let close_p = close_b + 2 + close_p_rel;
                    if byte_idx >= open && byte_idx <= close_p + 1 {
                        let url = &text[close_b + 2..close_p];
                        if url.is_empty() {
                            return None;
                        }
                        if url.starts_with("http://") || url.starts_with("https://") {
                            return Some(url.to_string());
                        }
                        if url.starts_with("www.") {
                            return Some(format!("https://{url}"));
                        }
                        return Some(url.to_string());
                    }
                    search = close_p + 1;
                    continue;
                }
            }
            search = open + 1;
        }
        // bare urls
        for prefix in ["https://", "http://", "www."] {
            let mut from = 0;
            while let Some(rel) = text[from..].find(prefix) {
                let start = from + rel;
                let mut end = start + prefix.len();
                for c in text[start + prefix.len()..].chars() {
                    if c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '<' | '>') {
                        break;
                    }
                    end += c.len_utf8();
                }
                if end > start + prefix.len() + 1 && byte_idx >= start && byte_idx <= end {
                    let url = &text[start..end];
                    if url.starts_with("www.") {
                        return Some(format!("https://{url}"));
                    }
                    return Some(url.to_string());
                }
                from = end.max(start + 1);
                if from >= text.len() {
                    break;
                }
            }
        }
        None
    }

    fn sheet_preview(title: &str, content: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        for line in content.lines() {
            let mut t = line.trim();
            // Image lines never become the preview text.
            if Self::is_image_line(t) {
                continue;
            }
            // strip common markdown prefixes
            for prefix in [
                "# ", "## ", "### ", "> ", "- [ ] ", "- [x] ", "- [X] ", "- ", "* ",
            ] {
                if let Some(rest) = t.strip_prefix(prefix) {
                    t = rest.trim_start();
                    break;
                }
            }
            // strip inline markdown noise
            let t = t
                .replace("**", "")
                .replace("__", "")
                .replace('*', "")
                .trim()
                .to_string();
            if t.is_empty() {
                continue;
            }
            // skip a leading line that just repeats the sheet title
            if parts.is_empty() && t.eq_ignore_ascii_case(title.trim()) {
                continue;
            }
            parts.push(t);
            if parts.join(" ").chars().count() > 140 {
                break;
            }
        }
        let mut joined = parts.join(" ");
        // collapse whitespace
        joined = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        if joined.is_empty() {
            return "Empty sheet".to_string();
        }
        if joined.chars().count() > 120 {
            let truncated: String = joined.chars().take(117).collect();
            // avoid cutting mid-word when possible
            if let Some(pos) = truncated.rfind(' ') {
                format!("{}…", &truncated[..pos])
            } else {
                format!("{truncated}…")
            }
        } else {
            joined
        }
    }

    /// Whether a sheet matches a search query: title or body contains it,
    /// case-insensitively. Pure, so tests cover it directly.
    fn sheet_matches(sheet: &Sheet, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        sheet.content.to_lowercase().contains(&q)
            || Self::inferred_title(&sheet.content)
                .to_lowercase()
                .contains(&q)
            || sheet.keywords.iter().any(|k| k.to_lowercase().contains(&q))
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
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

    /// Half a viewport of breathing room so the typewriter caret can
    /// actually reach the vertical center on the first and last lines.
    /// Must be called inside scroll content, where the clip rect is the
    /// visible viewport.
    fn typewriter_pad(ui: &mut egui::Ui) {
        ui.add_space((ui.clip_rect().height() / 2.0).max(0.0));
    }

    /// Content in a readable-measure column, centred in whatever space the pane
    /// has. Must be used where vertical space is already bounded (e.g. inside a
    /// scroll area); wrapping a bare panel collapses the content height.
    ///
    /// Narrower than the measure, the column fills the pane; wider, the spare
    /// space splits either side so the text keeps its place on the page instead
    /// of hugging the sheet list.
    fn measure_column(ui: &mut egui::Ui, max_w: f32, content: impl FnOnce(&mut egui::Ui)) {
        let available = ui.available_width();
        let w = available.min(max_w);
        let pad = ((available - w) / 2.0).max(0.0);
        let rect = ui.available_rect_before_wrap();
        let inner = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad, rect.top()),
            egui::vec2(w, rect.height()),
        );
        // A bounded child rect, not a nested horizontal: the editor wraps to the
        // column, and a horizontal row would hand it the pane's width instead.
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_width(w);
            content(ui);
        });
    }

    /// Apply one markup action to a character range. Returns the new text
    /// and the selection to restore afterwards. Inline actions keep the
    /// selected words selected; links select the placeholder URL; line
    /// actions (heading, quote) keep the touched lines selected.
    fn apply_markup(
        content: &str,
        start: usize,
        end: usize,
        kind: MarkupKind,
    ) -> (String, usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let n = chars.len();
        let a = start.min(end).min(n);
        let b = start.max(end).min(n);
        if a == b {
            return (content.to_string(), a, b);
        }
        let byte_at = |ci: usize| {
            if ci >= n {
                content.len()
            } else {
                content
                    .char_indices()
                    .nth(ci)
                    .map(|(byte, _)| byte)
                    .unwrap_or(content.len())
            }
        };
        let bs = byte_at(a);
        let be = byte_at(b);
        let before = &content[..bs];
        let after = &content[be..];
        let selected = &content[bs..be];

        match kind {
            MarkupKind::Bold => {
                if before.ends_with("**") && after.starts_with("**") {
                    (
                        format!("{}{}{}", &content[..bs - 2], selected, &content[be + 2..]),
                        a.saturating_sub(2),
                        b.saturating_sub(2),
                    )
                } else {
                    (format!("{before}**{selected}**{after}"), a + 2, b + 2)
                }
            }
            MarkupKind::Italic => {
                if before.ends_with('*')
                    && !before.ends_with("**")
                    && after.starts_with('*')
                    && !after.starts_with("**")
                {
                    (
                        format!("{}{}{}", &content[..bs - 1], selected, &content[be + 1..]),
                        a.saturating_sub(1),
                        b.saturating_sub(1),
                    )
                } else {
                    (format!("{before}*{selected}*{after}"), a + 1, b + 1)
                }
            }
            MarkupKind::Code => {
                if before.ends_with('`') && after.starts_with('`') {
                    (
                        format!("{}{}{}", &content[..bs - 1], selected, &content[be + 1..]),
                        a.saturating_sub(1),
                        b.saturating_sub(1),
                    )
                } else if selected.contains('\n') {
                    (format!("{before}```\n{selected}\n```{after}"), a + 4, b + 4)
                } else {
                    (format!("{before}`{selected}`{after}"), a + 1, b + 1)
                }
            }
            MarkupKind::Link => {
                let prefix = "[";
                let middle = "](";
                let url = "https://";
                let inserted = format!("{prefix}{selected}{middle}{url})");
                let url_start =
                    a + prefix.chars().count() + selected.chars().count() + middle.chars().count();
                (
                    format!("{before}{inserted}{after}"),
                    url_start,
                    url_start + url.chars().count(),
                )
            }
            MarkupKind::Heading | MarkupKind::Quote => {
                let marker = if matches!(kind, MarkupKind::Heading) {
                    "# "
                } else {
                    "> "
                };
                let marker_char = marker.trim();
                let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
                let line_end = after.find('\n').map(|i| be + i).unwrap_or(content.len());
                let block = &content[line_start..line_end];
                let mut lines: Vec<String> = block.split('\n').map(str::to_string).collect();
                let all_marked = lines
                    .iter()
                    .filter(|line| !line.trim().is_empty())
                    .all(|line| line.trim_start().starts_with(marker_char));
                for line in &mut lines {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let indent_len = line.len() - line.trim_start().len();
                    let indent = line[..indent_len].to_string();
                    let rest = line[indent_len..].to_string();
                    if all_marked {
                        if let Some(stripped) = rest.strip_prefix(marker_char) {
                            *line = format!("{indent}{}", stripped.trim_start());
                        }
                    } else if !rest.starts_with(marker_char) {
                        *line = format!("{indent}{marker}{rest}");
                    }
                }
                let new_block = lines.join("\n");
                let start_char = content[..line_start].chars().count();
                (
                    format!(
                        "{}{}{}",
                        &content[..line_start],
                        new_block,
                        &content[line_end..]
                    ),
                    start_char,
                    start_char + new_block.chars().count(),
                )
            }
        }
    }

    /// Editor (with margin `#` markers and the custom caret overlay)
    /// for a single sheet. `fill` stretches it to the available size in
    /// single-sheet mode; in the multi-sheet view each editor keeps its
    /// natural height so all selected sheets share one scroll view.
    fn edit_sheet_body(&mut self, ui: &mut egui::Ui, sel: usize, fill: bool) {
        let mut pending_url: Option<String> = None;
        let mut pending_grammar: Option<GrammarAction> = None;
        let mut markup_action: Option<MarkupKind> = None;
        let mut markup_selection: Option<(usize, usize)> = None;
        let mut open_table_editor = false;
        let mut edited = false;
        // Lint before interacting: hash-gated, so unchanged text costs
        // nothing and squiggles are ready for the overlay below.
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let base_size = self.editor_font_size;
        let theme = self.theme;
        let editor = self.editor_font(ui.ctx(), base_size);
        // Image paste: Cmd+V with the editor focused tries the system
        // clipboard first; plain text falls through to egui untouched.
        // Resolve the UUID-based id before borrowing the sheet mutably.
        let edit_id = self.editor_widget_id(sel);
        let paste_id = edit_id;
        let paste_pressed = ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::V))
            && ui.ctx().memory(|m| m.has_focus(paste_id));
        if let Some(sheet) = self.sheets.get_mut(sel) {
            // List behaviour: Return continues the item, and
            // Return on an empty item ends the list.
            let enter_plain =
                ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Enter));
            if enter_plain && ui.ctx().memory(|m| m.has_focus(edit_id)) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        if range.primary.index == range.secondary.index {
                            if let Some((next, cursor)) =
                                Self::handle_list_enter(&sheet.content, range.primary.index.0)
                            {
                                ui.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                                });
                                sheet.content = next;
                                let mut c = range.primary;
                                c.index = cursor.into();
                                c.prefer_next_row = true;
                                let mut state = state;
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                            }
                        }
                    }
                }
            }
            // List behaviour: Tab nests the item, Shift-Tab unnests it.
            // Anything unhandled falls through to egui (tab char / outdent).
            let tab_plain = ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Tab));
            let shift_tab = ui
                .input(|i| i.modifiers == egui::Modifiers::SHIFT && i.key_pressed(egui::Key::Tab));
            if (tab_plain || shift_tab) && ui.ctx().memory(|m| m.has_focus(edit_id)) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        if range.primary.index == range.secondary.index {
                            if let Some((next, cursor)) = Self::handle_list_tab(
                                &sheet.content,
                                range.primary.index.0,
                                shift_tab,
                            ) {
                                ui.input_mut(|i| {
                                    i.consume_key(
                                        if shift_tab {
                                            egui::Modifiers::SHIFT
                                        } else {
                                            egui::Modifiers::NONE
                                        },
                                        egui::Key::Tab,
                                    );
                                });
                                sheet.content = next;
                                let mut c = range.primary;
                                c.index = cursor.into();
                                c.prefer_next_row = true;
                                let mut state = state;
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                            }
                        }
                    }
                }
            }
            // Focus mode: dim everything outside the caret's paragraph.
            // Computed eagerly: the TextEdit below borrows the sheet
            // mutably, which the layouter closure cannot do.
            // No cursor yet (fresh open, never clicked): fall back to
            // the top so focus mode still has an active paragraph.
            let focus_range = if self.focus_mode {
                let at = egui::TextEdit::load_state(ui.ctx(), edit_id)
                    .and_then(|st| st.cursor.char_range())
                    .map(|r| r.primary.index.0)
                    .unwrap_or(0);
                Some(Self::focus_scope_range(
                    &sheet.content,
                    at,
                    self.focus_scope,
                ))
            } else {
                None
            };
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                Self::markdown_layouter(
                    ui,
                    text.as_str(),
                    wrap_width,
                    base_size,
                    theme,
                    editor.clone(),
                    focus_range,
                )
            };
            let avail = ui.available_size();
            let edit = egui::TextEdit::multiline(&mut sheet.content)
                .font(editor.clone())
                .desired_rows(24)
                .frame(egui::Frame::NONE)
                .clip_text(false)
                .desired_width(f32::INFINITY)
                .layouter(&mut layouter)
                .id(edit_id)
                .hint_text("Write in Markdown... The first line becomes the title. Ctrl+click a link to open it.");
            // `min_size` keeps the single-sheet editor filling the viewport
            // while still letting it grow with long content (unlike
            // `add_sized`, which would pin it to exactly the viewport size).
            let edit = if fill { edit.min_size(avail) } else { edit };
            // Use the real `TextEdit` output galley for every overlay below.
            // Re-laying out here with a re-measured width produced a subtly
            // different galley (different wrap points), so the caret drifted
            // further the longer the paragraph got.
            let output = edit.show(ui);
            let resp = &output.response;
            let galley = output.galley.clone();
            let galley_pos = output.galley_pos;
            // Selection markup bar, pinned to the bottom of the editor
            // viewport (Ulysses-style). The last selection is retained for
            // the click frame, because clicking a button gives the bar
            // keyboard focus before the button itself is handled.
            let sel_state_id = egui::Id::new(("markup-selection", sel));
            let bar_rect_id = egui::Id::new(("markup-bar-rect", sel));
            let stored_rect = ui.data_mut(|d| d.get_temp::<egui::Rect>(bar_rect_id));
            let stored_selection = ui.data_mut(|d| d.get_temp::<(usize, usize)>(sel_state_id));
            let pointer_over_bar = ui
                .ctx()
                .pointer_latest_pos()
                .is_some_and(|p| stored_rect.is_some_and(|r| r.expand(4.0).contains(p)));
            let editor_focused =
                ui.ctx().memory(|m| m.has_focus(edit_id)) && ui.ctx().input(|i| i.focused);
            let current_selection = output.cursor_range.and_then(|range| {
                let selected = range.as_sorted_char_range();
                (selected.start != selected.end).then_some((selected.start.0, selected.end.0))
            });
            let show_selection = if editor_focused {
                if let Some(range) = current_selection {
                    ui.data_mut(|d| d.insert_temp(sel_state_id, range));
                    Some(range)
                } else {
                    ui.data_mut(|d| {
                        d.remove::<egui::Rect>(bar_rect_id);
                        d.remove::<(usize, usize)>(sel_state_id);
                    });
                    None
                }
            } else if pointer_over_bar {
                stored_selection
            } else {
                ui.data_mut(|d| {
                    d.remove::<egui::Rect>(bar_rect_id);
                    d.remove::<(usize, usize)>(sel_state_id);
                });
                None
            };
            if let Some(selection) = show_selection {
                markup_selection = Some(selection);
                let viewport = ui.clip_rect();
                let pos = egui::Pos2::new(viewport.center().x, viewport.bottom() - 14.0);
                let bar = egui::Area::new(egui::Id::new(("markup-bar", sel)))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos)
                    .pivot(egui::Align2::CENTER_BOTTOM)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(theme.card_selected())
                            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                            .corner_radius(18.0)
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .shadow(egui::epaint::Shadow {
                                offset: [0, 3],
                                blur: 10,
                                spread: 0,
                                color: Color32::from_black_alpha(24),
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (glyph, kind) in [
                                        (icon::TEXT_B, MarkupKind::Bold),
                                        (icon::TEXT_ITALIC, MarkupKind::Italic),
                                        (icon::TEXT_H_ONE, MarkupKind::Heading),
                                        (icon::LINK, MarkupKind::Link),
                                        (icon::QUOTES, MarkupKind::Quote),
                                        (icon::CODE, MarkupKind::Code),
                                    ] {
                                        let button = egui::Button::new(
                                            RichText::new(glyph)
                                                .size(15.0)
                                                .color(theme.text_main()),
                                        )
                                        .frame(false);
                                        if ui
                                            .add_sized([26.0, 24.0], button)
                                            .on_hover_text(match kind {
                                                MarkupKind::Bold => "Bold",
                                                MarkupKind::Italic => "Italic",
                                                MarkupKind::Heading => "Heading",
                                                MarkupKind::Link => "Link",
                                                MarkupKind::Quote => "Quote",
                                                MarkupKind::Code => "Code",
                                            })
                                            .clicked()
                                        {
                                            markup_action = Some(kind);
                                        }
                                    }
                                    let table_button = egui::Button::new(
                                        RichText::new(icon::TABLE)
                                            .size(15.0)
                                            .color(theme.text_main()),
                                    )
                                    .frame(false);
                                    if ui
                                        .add_sized([26.0, 24.0], table_button)
                                        .on_hover_text("Table editor")
                                        .clicked()
                                    {
                                        open_table_editor = true;
                                    }
                                });
                            });
                    });
                ui.data_mut(|d| d.insert_temp(bar_rect_id, bar.response.rect));
            }
            if resp.changed() {
                sheet.modified = SystemTime::now();
                edited = true;
            }
            // Overlay pass: margin `#` markers plus a custom
            // fixed-height caret. The native caret is hidden
            // above because egui stretches it to the full row
            // height, which looks absurd on tall gap rows.
            {
                let marker_font = FontId::monospace(14.0 * base_size / 17.0);
                let marker_color = theme.ed_margin_mark();
                // First galley row of each `#`/`##`/`###` heading, plus the
                // margin markers of top-level lists and quotes (their layout
                // markers sit outside the text clip rect, so they are redrawn
                // here like the `#` markers). Found by walking the real
                // galley rows in lockstep with logical lines (wrapped rows
                // are consumed via `ends_with_newline`).
                let mut headings: Vec<(usize, usize)> = Vec::new();
                let mut margin_marks: Vec<(usize, String, Color32)> = Vec::new();
                {
                    let mut row_idx = 0usize;
                    let mut in_code = false;
                    for line in sheet.content.split_inclusive('\n') {
                        let start_row = row_idx;
                        while row_idx < galley.rows.len() {
                            let ends = galley.rows[row_idx].ends_with_newline;
                            row_idx += 1;
                            if ends {
                                break;
                            }
                            if !line.ends_with('\n') {
                                break;
                            }
                        }
                        let body = if line.ends_with('\n') {
                            &line[..line.len() - 1]
                        } else {
                            line
                        };
                        let trimmed = body.trim_start();
                        if trimmed.starts_with("```") {
                            in_code = !in_code;
                        } else if !in_code {
                            let mut level = 0;
                            for prefix in ["### ", "## ", "# "] {
                                if trimmed.starts_with(prefix) {
                                    level = prefix.trim().len();
                                    break;
                                }
                            }
                            let indented = body.len() != trimmed.len();
                            if level > 0 && !indented {
                                headings.push((start_row, level));
                            } else if !indented {
                                // Same order as the layouter: quote first,
                                // then bullets/tasks, then numbered.
                                if trimmed.strip_prefix("> ").is_some() {
                                    margin_marks.push((start_row, "> ".to_string(), marker_color));
                                } else {
                                    let mut found: Option<(&str, Color32)> = None;
                                    for prefix in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
                                        if trimmed.starts_with(prefix) {
                                            found = Some((
                                                prefix,
                                                Self::list_marker_color(prefix, theme),
                                            ));
                                            break;
                                        }
                                    }
                                    if found.is_none() {
                                        if let Some(m) = Self::numbered_marker(trimmed) {
                                            found = Some((m, Self::list_marker_color(m, theme)));
                                        }
                                    }
                                    if let Some((m, color)) = found {
                                        margin_marks.push((start_row, m.to_string(), color));
                                    }
                                }
                            }
                        }
                    }
                }
                for (r, level) in &headings {
                    if *r < galley.rows.len() {
                        let row = &galley.rows[*r].rect();
                        let y = galley_pos.y + (row.min.y + row.max.y) * 0.5;
                        let marks = "#".repeat(*level);
                        let x = galley_pos.x - 6.0;
                        ui.painter().text(
                            egui::Pos2::new(x, y),
                            egui::Align2::RIGHT_CENTER,
                            marks,
                            marker_font.clone(),
                            marker_color,
                        );
                    }
                }
                for (r, mark, color) in &margin_marks {
                    if let Some(row) = galley.rows.get(*r) {
                        let y = galley_pos.y + (row.rect().min.y + row.rect().max.y) * 0.5;
                        ui.painter().text(
                            egui::Pos2::new(galley_pos.x - 6.0, y),
                            egui::Align2::RIGHT_CENTER,
                            mark,
                            editor.clone(),
                            *color,
                        );
                    }
                }
                // Fixed-height caret at the text cursor. Position comes
                // from egui's own `pos_from_cursor` on the real galley, so
                // it always matches the true insertion point; only the
                // height is customised (native caret would stretch to the
                // full row height, absurd on tall gap rows).
                let editor_focused =
                    ui.ctx().memory(|m| m.has_focus(edit_id)) && ui.ctx().input(|i| i.focused);
                if editor_focused {
                    if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                        if let Some(cursor_range) = state.cursor.range(&galley) {
                            let caret_galley_rect = galley.pos_from_cursor(cursor_range.primary);
                            let screen_rect = caret_galley_rect.translate(galley_pos.to_vec2());
                            // Caret height follows the actual row fonts
                            // (taller on headings, normal elsewhere); blank
                            // gap rows have no glyphs, so fall back to base.
                            let row_nr = galley.layout_from_cursor(cursor_range.primary).row;
                            // The row already knows its height, including the
                            // section fonts that make heading rows taller.
                            let h = galley
                                .rows
                                .get(row_nr)
                                .map_or(base_size, |row| row.height());
                            let center = screen_rect.center();
                            let now: f64 = ui.ctx().input(|i| i.time);
                            let key = (sheet.content.len(), cursor_range.primary.index.0);
                            if key != self.caret_key {
                                self.caret_key = key;
                                self.caret_blink_start = now;
                            }
                            let phase = if screenshot_deterministic() {
                                0.0
                            } else {
                                (now - self.caret_blink_start) % 1.0
                            };
                            let visible = phase < 0.55;
                            if visible {
                                let rect = egui::Rect::from_center_size(center, Vec2::new(2.0, h));
                                ui.painter().rect_filled(rect, 0.0, theme.ed_caret());
                            }
                            ui.ctx().request_repaint_after_secs(if visible {
                                (0.55 - phase) as f32
                            } else {
                                (1.0 - phase) as f32
                            });
                        }
                    }
                }
                // Typewriter scrolling keeps the caret line centered.
                // Mouse-wheel scrolling is left alone until the caret
                // moves again.
                if !self.typewriter {
                    self.typewriter_last = None;
                } else if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    let at = state
                        .cursor
                        .char_range()
                        .map(|r| r.primary.index.0)
                        .unwrap_or(0);
                    use egui::text::CCursor;
                    let row = galley.layout_from_cursor(CCursor::new(at)).row;
                    let key = (sel, row);
                    if self.typewriter_last != Some(key) {
                        self.typewriter_last = Some(key);
                        if let Some(r) = galley.rows.get(row) {
                            ui.scroll_to_rect(
                                egui::Rect::from_min_max(
                                    galley_pos + r.rect().min.to_vec2(),
                                    galley_pos + r.rect().max.to_vec2(),
                                ),
                                Some(egui::Align::Center),
                            );
                        }
                    }
                }
                // In-document find highlights: wash every hit, stronger
                // current match. Painted under the grammar squiggles.
                if self.find_open && sel == self.selected_sheet && !self.find_matches.is_empty() {
                    let n = self.find_matches.len();
                    let cur = self.find_index.min(n - 1);
                    for (i, &(s, e)) in self.find_matches.iter().enumerate() {
                        let fill = if i == cur {
                            theme.accent().linear_multiply(0.35)
                        } else {
                            theme.accent_soft()
                        };
                        for r in Self::find_highlight_rects(&galley, galley_pos, s, e) {
                            ui.painter().rect_filled(r, 2.0, fill);
                        }
                    }
                    if self.find_scroll {
                        if let Some(&(s, e)) = self.find_matches.get(cur) {
                            let rects = Self::find_highlight_rects(&galley, galley_pos, s, e);
                            if let Some(r) = rects.first() {
                                ui.scroll_to_rect(*r, Some(egui::Align::Center));
                            }
                        }
                        self.find_scroll = false;
                    }
                }
                // Grammar squiggles plus the fix popup. Issues are cached
                // per sheet (hash-gated in `refresh_grammar_for_sheets`), so
                // this pass is pure painting plus one caret lookup.
                let mut grammar_action: Option<GrammarAction> = None;
                if self.grammar.enabled {
                    let issues = Self::grammar_inline_issues(&self.grammar, sel);
                    for issue in &issues {
                        let color = match issue.kind {
                            grammar::IssueKind::Spelling => theme.grammar_spelling(),
                            _ => theme.grammar_issue(),
                        };
                        for (a, b) in
                            Self::grammar_underline(&galley, galley_pos, issue.start, issue.end)
                        {
                            let mut pts = vec![a];
                            let mut x = a.x + 3.0;
                            let mut up = false;
                            while x < b.x {
                                pts.push(egui::pos2(x, a.y + if up { 0.0 } else { 1.5 }));
                                x += 3.0;
                                up = !up;
                            }
                            pts.push(egui::pos2(b.x, a.y));
                            ui.painter().line(pts, egui::Stroke::new(1.0, color));
                        }
                    }
                    // Fix popup when the caret sits inside a flagged span.
                    if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                        if let Some(range) = state.cursor.char_range() {
                            if range.primary.index == range.secondary.index {
                                let at = range.primary.index;
                                if let Some(hit) = issues
                                    .iter()
                                    .find(|i| i.start <= at.0 && at.0 <= i.end)
                                    .cloned()
                                {
                                    let caret_rect =
                                        galley.pos_from_cursor(egui::text::CCursor::new(at));
                                    let anchor = egui::pos2(
                                        galley_pos.x + caret_rect.center().x + 8.0,
                                        galley_pos.y + caret_rect.max.y + 4.0,
                                    );
                                    egui::Area::new(egui::Id::new(("grammar-popup", sel)))
                                        .order(egui::Order::Tooltip)
                                        .fixed_pos(anchor)
                                        .show(ui.ctx(), |ui| {
                                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                                ui.set_max_width(300.0);
                                                ui.label(
                                                    RichText::new(hit.message.clone()).small(),
                                                );
                                                for s in &hit.suggestions {
                                                    let label = match s {
                                                        grammar::AppliedSuggestion::Replace(t) => {
                                                            format!(
                                                                "→ {}",
                                                                Self::truncate_suggestion(t)
                                                            )
                                                        }
                                                        grammar::AppliedSuggestion::InsertAfter(
                                                            t,
                                                        ) => {
                                                            format!(
                                                                "+ {}",
                                                                Self::truncate_suggestion(t)
                                                            )
                                                        }
                                                        grammar::AppliedSuggestion::Remove => {
                                                            "Remove".to_string()
                                                        }
                                                    };
                                                    if ui.button(label).clicked() {
                                                        grammar_action =
                                                            Some(GrammarAction::Apply {
                                                                sheet: sel,
                                                                start: hit.start,
                                                                end: hit.end,
                                                                suggestion: s.clone(),
                                                            });
                                                    }
                                                }
                                                ui.horizontal(|ui| {
                                                    if ui.small_button("Ignore").clicked() {
                                                        grammar_action =
                                                            Some(GrammarAction::Ignore {
                                                                message: hit.message.clone(),
                                                                covered: hit.covered.clone(),
                                                            });
                                                    }
                                                    if hit.kind == grammar::IssueKind::Spelling
                                                        && Self::is_single_word(&hit.covered)
                                                    {
                                                        if ui
                                                            .small_button("Add to dictionary")
                                                            .clicked()
                                                        {
                                                            grammar_action =
                                                                Some(GrammarAction::LearnWord(
                                                                    hit.covered.clone(),
                                                                ));
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                }
                            }
                        }
                    }
                }
                if let Some(action) = grammar_action {
                    pending_grammar = Some(action);
                }
            }
            if resp.clicked() && ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
                if let Some(state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                    if let Some(range) = state.cursor.char_range() {
                        pending_url = Self::url_at_char(&sheet.content, range.primary.index.0);
                    }
                }
            }
            if let (Some(kind), Some((a, b))) = (markup_action, markup_selection) {
                let (next, new_start, new_end) = Self::apply_markup(&sheet.content, a, b, kind);
                if next != sheet.content {
                    sheet.content = next;
                    sheet.modified = SystemTime::now();
                    edited = true;
                }
                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(new_start),
                        egui::text::CCursor::new(new_end),
                    )));
                egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                ui.ctx().memory_mut(|m| m.request_focus(edit_id));
            }
        }
        if open_table_editor {
            self.open_table_editor(ui.ctx());
        }
        if edited {
            // Typing is the hot path: coalesce keystrokes instead of
            // rewriting the whole library on every frame.
            self.schedule_save();
        }
        if paste_pressed && self.paste_clipboard_image(ui.ctx()) {
            let mods = ui.input(|i| i.modifiers);
            ui.input_mut(|i| {
                i.consume_key(mods, egui::Key::V);
            });
        }
        if let Some(url) = pending_url {
            if !self.follow_internal_link(ui.ctx(), sel, &url) {
                // Only web/mail links are handed to the OS; `file:`,
                // `javascript:` and custom URI schemes are refused.
                let safe = url::Url::parse(&url)
                    .map(|u| matches!(u.scheme(), "http" | "https" | "mailto"))
                    .unwrap_or(false);
                if safe {
                    ui.ctx().open_url(egui::OpenUrl::same_tab(url.clone()));
                    self.status = format!("Opened link {url}");
                } else {
                    self.status = "Only web links can be opened".to_string();
                }
            }
        }
        if let Some(action) = pending_grammar {
            match action {
                GrammarAction::Apply {
                    sheet,
                    start,
                    end,
                    suggestion,
                } => {
                    self.apply_grammar_suggestion(ui.ctx(), sheet, start, end, &suggestion);
                }
                GrammarAction::Ignore { message, covered } => {
                    self.grammar.ignored.insert((message, covered));
                    // Drop the cached pass so the flag vanishes now.
                    self.grammar.cache.remove(&sel);
                    self.grammar.generation += 1;
                }
                GrammarAction::LearnWord(word) => {
                    self.grammar.dict_removes.remove(&word);
                    self.grammar.dict_adds.insert(word);
                    self.grammar.cache.remove(&sel);
                    self.grammar.generation += 1;
                    self.save_library();
                    self.status = "Added to dictionary".to_string();
                }
            }
        }
    }

    // ---------------- history ----------------

    /// Maximum snapshots kept per sheet, and minimum age between automatic
    /// ones. Manual snapshots always go through (unless identical).
    const MAX_SNAPSHOTS: usize = 10;
    const AUTOSNAPSHOT_SECS: u64 = 300;

    /// Current Unix time in seconds; 0 when the clock is unavailable.
    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Creation time for a sheet: the recorded date, or its last-modified
    /// time for saves that predate creation tracking.
    fn sheet_created(&self, idx: usize) -> SystemTime {
        self.sheets
            .get(idx)
            .map(|s| self.created_dates.get(&s.id).copied().unwrap_or(s.modified))
            .unwrap_or(UNIX_EPOCH)
    }

    /// Record a corrected creation date for a sheet and persist it.
    fn set_sheet_created(&mut self, idx: usize, at: SystemTime) {
        let Some(id) = self.sheets.get(idx).map(|s| s.id.clone()) else {
            return;
        };
        self.created_dates.insert(id, at);
        self.status = format!("Created date set to {}", format_created_date(at));
        self.save_library();
    }

    /// Sidecar file next to the library holding snapshots. History is
    /// best-effort data: a missing or corrupt file just means no history.
    fn history_path() -> Option<PathBuf> {
        Self::library_path()?
            .parent()
            .map(|d| d.join("history.json"))
    }

    /// Load previously saved snapshots, silently ignoring anything unreadable.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn load_history(&mut self) {
        // Browser build: snapshots persist in their own localStorage slot.
        #[cfg(target_arch = "wasm32")]
        {
            let Some(text) = crate::web::load_text(crate::web::HISTORY_KEY) else {
                return;
            };
            let Ok(raw): Result<std::collections::HashMap<String, Vec<Snapshot>>, _> =
                serde_json::from_str(&text)
            else {
                return;
            };
            let mut history = std::collections::HashMap::new();
            for (k, mut snaps) in raw {
                let Ok(idx) = k.parse::<usize>() else {
                    continue;
                };
                snaps.truncate(Self::MAX_SNAPSHOTS);
                if !snaps.is_empty() {
                    history.insert(idx, snaps);
                }
            }
            self.history = history;
            return;
        }
        let Some(path) = Self::history_path() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(raw): Result<std::collections::HashMap<String, Vec<Snapshot>>, _> =
            serde_json::from_str(&text)
        else {
            return;
        };
        let mut history = std::collections::HashMap::new();
        for (k, mut snaps) in raw {
            let Ok(idx) = k.parse::<usize>() else {
                continue;
            };
            snaps.truncate(Self::MAX_SNAPSHOTS);
            if !snaps.is_empty() {
                history.insert(idx, snaps);
            }
        }
        self.history = history;
    }

    /// Persist snapshots; failures are swallowed like the library save.
    /// Browser build: a localStorage slot instead of the sidecar file.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn save_history(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let raw: std::collections::HashMap<String, &Vec<Snapshot>> = self
                .history
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            if let Ok(text) = serde_json::to_string(&raw) {
                crate::web::store_text(crate::web::HISTORY_KEY, &text);
            }
            return;
        }
        let Some(path) = Self::history_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        let raw: std::collections::HashMap<String, &Vec<Snapshot>> = self
            .history
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        if let Ok(text) = serde_json::to_string(&raw) {
            let _ = std::fs::write(path, text);
        }
    }

    /// Record the current content of a sheet unless it matches the newest
    /// snapshot. Keeps the list bounded; returns whether anything changed.
    fn snapshot_sheet(&mut self, idx: usize) -> bool {
        let Some(content) = self.sheets.get(idx).map(|s| s.content.clone()) else {
            return false;
        };
        let now = Self::now_secs();
        let list = self.history.entry(idx).or_default();
        if list.last().is_some_and(|s| s.content == content) {
            return false;
        }
        list.push(Snapshot {
            content,
            at: now,
            manual: false,
        });
        while list.len() > Self::MAX_SNAPSHOTS {
            list.remove(0);
        }
        self.save_history();
        true
    }

    /// Manual "Snapshot now": always makes the click take effect. When the
    /// content already matches the newest snapshot, that snapshot's time is
    /// refreshed and marked manual instead of piling up a duplicate; a real
    /// change adds a new version. Returns true when a new entry was added.
    fn snapshot_sheet_now(&mut self, idx: usize) -> bool {
        let Some(content) = self.sheets.get(idx).map(|s| s.content.clone()) else {
            return false;
        };
        let now = Self::now_secs();
        let list = self.history.entry(idx).or_default();
        if let Some(last) = list.last_mut() {
            if last.content == content {
                last.at = now;
                last.manual = true;
                self.save_history();
                return false;
            }
        }
        list.push(Snapshot {
            content,
            at: now,
            manual: true,
        });
        while list.len() > Self::MAX_SNAPSHOTS {
            list.remove(0);
        }
        self.save_history();
        true
    }

    /// Restore a snapshot's content into its sheet. Records the current
    /// content first so a mistaken restore is itself undoable, then saves.
    fn restore_snapshot(&mut self, idx: usize, snap: usize) -> bool {
        let content = match self.history.get(&idx).and_then(|l| l.get(snap)) {
            Some(s) => s.content.clone(),
            None => return false,
        };
        // Snapshot the about-to-be-replaced content first.
        self.snapshot_sheet(idx);
        let Some(sheet) = self.sheets.get_mut(idx) else {
            return false;
        };
        sheet.content = content;
        sheet.modified = SystemTime::now();
        self.status = format!("Restored {}", Self::inferred_title(&sheet.content));
        self.save_library();
        self.save_history();
        true
    }

    /// Drop a sheet's history and shift higher indices down after a
    /// permanent deletion. Trash/restore keep indices stable and need this.
    /// Keys shift in ascending order so no entry overwrites another.
    fn forget_history_above(&mut self, removed: usize) {
        if !self.history.keys().any(|&k| k >= removed) {
            return;
        }
        self.history.remove(&removed);
        let mut keys: Vec<usize> = self
            .history
            .keys()
            .copied()
            .filter(|&k| k > removed)
            .collect();
        keys.sort_unstable();
        for k in keys {
            if let Some(list) = self.history.remove(&k) {
                self.history.insert(k - 1, list);
            }
        }
        self.save_history();
    }

    /// Snapshot any export target whose content changed since its newest
    /// snapshot, at most once per [`Self::AUTOSNAPSHOT_SECS`]. Runs every
    /// frame; the comparisons are cheap string equality checks.
    fn maybe_autosnapshot(&mut self) {
        let now = Self::now_secs();
        let mut changed = false;
        let targets = self.editor_targets();
        for i in targets {
            let Some(sheet) = self.sheets.get(i) else {
                continue;
            };
            if sheet.trashed {
                continue;
            }
            let stale = match self.history.get(&i).and_then(|l| l.last()) {
                Some(snap) => {
                    now.saturating_sub(snap.at) >= Self::AUTOSNAPSHOT_SECS
                        && snap.content != sheet.content
                }
                None => !sheet.content.is_empty(),
            };
            if !stale {
                continue;
            }
            let content = sheet.content.clone();
            let list = self.history.entry(i).or_default();
            // Recheck after cloning: identical content needs no snapshot.
            if list.last().is_some_and(|s| s.content == content) {
                continue;
            }
            list.push(Snapshot {
                content,
                at: now,
                manual: false,
            });
            while list.len() > Self::MAX_SNAPSHOTS {
                list.remove(0);
            }
            changed = true;
        }
        if changed {
            self.save_history();
        }
    }

    /// Human age of a snapshot for the history list.
    fn snapshot_age(now: u64, at: u64) -> String {
        let age = now.saturating_sub(at);
        if age < 60 {
            "just now".to_string()
        } else if age < 3600 {
            let n = age / 60;
            if n == 1 {
                "1 min ago".to_string()
            } else {
                format!("{n} min ago")
            }
        } else if age < 86400 {
            let n = age / 3600;
            if n == 1 {
                "1 hr ago".to_string()
            } else {
                format!("{n} hr ago")
            }
        } else {
            let n = age / 86400;
            if n == 1 {
                "1 day ago".to_string()
            } else {
                format!("{n} days ago")
            }
        }
    }

    // ---------------- export ----------------

    /// Open the table editor at the caret: the table under it, or a blank
    /// starter table when the caret is not inside one.
    fn open_table_editor(&mut self, ctx: &egui::Context) {
        let sel = self.selected_sheet;
        let Some(content) = self.sheets.get(sel).map(|s| s.content.clone()) else {
            return;
        };
        let caret = egui::TextEdit::load_state(ctx, self.editor_widget_id(sel))
            .and_then(|state| state.cursor.char_range())
            .map(|range| range.primary.index.0)
            .unwrap_or(0);
        if let Some((start, end, mut headers, mut rows, mut aligns)) =
            Self::table_at(&content, caret)
        {
            let cols = headers.len().max(1);
            headers.truncate(cols);
            for row in &mut rows {
                row.resize(cols, String::new());
            }
            aligns.resize(cols, ExportAlign::Left);
            self.table_editor = Some(TableEditorState {
                sheet: sel,
                replace: Some((start, end)),
                insert_at: caret,
                headers,
                rows,
                aligns,
            });
        } else {
            let headers = vec![
                "Column 1".to_string(),
                "Column 2".to_string(),
                "Column 3".to_string(),
            ];
            let rows = vec![vec![String::new(); 3]; 2];
            let aligns = vec![ExportAlign::Left; 3];
            self.table_editor = Some(TableEditorState {
                sheet: sel,
                replace: None,
                insert_at: caret,
                headers,
                rows,
                aligns,
            });
        }
        self.status = "Editing table".to_string();
    }

    /// Write the open table editor back into the sheet and close it.
    fn apply_table_editor(&mut self) {
        let Some(state) = self.table_editor.take() else {
            return;
        };
        let md = Self::table_markdown(&state.headers, &state.rows, &state.aligns);
        let Some(sheet) = self.sheets.get_mut(state.sheet) else {
            return;
        };
        if let Some((start, end)) = state.replace {
            let (a, b) = (
                Self::char_to_byte(&sheet.content, start),
                Self::char_to_byte(&sheet.content, end),
            );
            if a <= b {
                sheet.content.replace_range(a..b, &md);
            }
        } else {
            let at = Self::char_to_byte(&sheet.content, state.insert_at);
            let before = &sheet.content[..at];
            let after = &sheet.content[at..];
            let lead = if before.is_empty() || before.ends_with('\n') {
                ""
            } else {
                "\n\n"
            };
            let tail = if after.is_empty() || after.starts_with('\n') {
                ""
            } else {
                "\n"
            };
            sheet.content.insert_str(at, &format!("{lead}{md}{tail}"));
        }
        sheet.modified = SystemTime::now();
        self.status = "Table saved".to_string();
        self.save_library();
    }

    /// Delete the table currently open in the editor.
    fn delete_table_editor(&mut self) {
        let Some(state) = self.table_editor.take() else {
            return;
        };
        let Some((start, end)) = state.replace else {
            return;
        };
        if let Some(sheet) = self.sheets.get_mut(state.sheet) {
            let (a, b) = (
                Self::char_to_byte(&sheet.content, start),
                Self::char_to_byte(&sheet.content, end),
            );
            if a <= b {
                sheet.content.replace_range(a..b, "");
                sheet.modified = SystemTime::now();
                self.status = "Table deleted".to_string();
                self.save_library();
            }
        }
    }

    /// Grid editor for the table under the caret. Add/remove rows and
    /// columns, edit cells, cycle per-column alignment, then apply.
    fn show_table_editor(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.table_editor.take() else {
            return;
        };
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut delete = false;
        egui::Window::new("Table")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(620.0, 420.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(560.0);
                let cols = state.headers.len().max(1);
                for row in &mut state.rows {
                    row.resize(cols, String::new());
                }
                state.aligns.resize(cols, ExportAlign::Left);
                ui.horizontal(|ui| {
                    if ui.button("+ Row").clicked() && state.rows.len() < 30 {
                        state.rows.push(vec![String::new(); cols]);
                    }
                    if ui.button("− Row").clicked() && state.rows.len() > 1 {
                        state.rows.pop();
                    }
                    if ui.button("+ Column").clicked() && cols < 10 {
                        state.headers.push(format!("Column {}", cols + 1));
                        for row in &mut state.rows {
                            row.push(String::new());
                        }
                        state.aligns.push(ExportAlign::Left);
                    }
                    if ui.button("− Column").clicked() && cols > 1 {
                        state.headers.pop();
                        state.aligns.pop();
                        for row in &mut state.rows {
                            row.pop();
                        }
                    }
                    ui.separator();
                    ui.label(
                        RichText::new("Align")
                            .size(10.0)
                            .color(self.theme.text_faint()),
                    );
                    for align in &mut state.aligns {
                        let label = match align {
                            ExportAlign::Center | ExportAlign::Justify => "C",
                            ExportAlign::Right => "R",
                            ExportAlign::Left => "L",
                        };
                        if ui
                            .add_sized(
                                [22.0, 18.0],
                                egui::Button::new(RichText::new(label).size(10.0))
                                    .selected(!matches!(align, ExportAlign::Left)),
                            )
                            .on_hover_text("Cycle column alignment")
                            .clicked()
                        {
                            *align = match align {
                                ExportAlign::Left => ExportAlign::Center,
                                ExportAlign::Center => ExportAlign::Right,
                                _ => ExportAlign::Left,
                            };
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Header row")
                        .size(10.0)
                        .color(self.theme.text_faint()),
                );
                let cols = state.headers.len().max(1);
                egui::Grid::new("table-editor-grid")
                    .spacing([4.0, 4.0])
                    .show(ui, |ui| {
                        for cell in state.headers.iter_mut() {
                            ui.add(
                                egui::TextEdit::singleline(cell)
                                    .hint_text("Header")
                                    .desired_width(120.0),
                            );
                        }
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .max_height(240.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("table-editor-body")
                            .spacing([4.0, 4.0])
                            .show(ui, |ui| {
                                for row in &mut state.rows {
                                    row.resize(cols, String::new());
                                    for cell in row.iter_mut() {
                                        ui.add(
                                            egui::TextEdit::singleline(cell).desired_width(120.0),
                                        );
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if state.replace.is_some()
                        && ui
                            .button("Delete table")
                            .on_hover_text("Remove the table from the sheet")
                            .clicked()
                    {
                        delete = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Cell pipes are escaped automatically")
                                .size(9.0)
                                .color(self.theme.text_faint()),
                        );
                    });
                });
            });
        if apply {
            self.table_editor = Some(state);
            self.apply_table_editor();
        } else if delete {
            self.table_editor = Some(state);
            self.delete_table_editor();
        } else if open && !cancel {
            self.table_editor = Some(state);
        }
    }

    /// Parse a whole-line image reference `![alt](src)`. Returns `None` for
    /// anything else (inline images stay plain text for now).
    fn parse_image_ref(line: &str) -> Option<(String, String)> {
        let line = line.trim();
        let rest = line.strip_prefix("![")?;
        let close = rest.find(']')?;
        if !rest[close..].starts_with("](") || !rest.ends_with(')') {
            return None;
        }
        let alt = rest[..close].to_string();
        let src = rest[close + 2..rest.len() - 1].trim().to_string();
        if src.is_empty() {
            None
        } else {
            Some((alt, src))
        }
    }

    /// True for lines that are just an image reference.
    fn is_image_line(line: &str) -> bool {
        Self::parse_image_ref(line).is_some()
    }

    /// Image kind from magic bytes. Only web-friendly formats are accepted.
    /// What to store for an attached picture. PNG, JPEG and GIF are kept
    /// byte for byte; anything else (WebP, TIFF, BMP, HEIC from a phone…)
    /// is decoded by craft-image-codecs and re-encoded as PNG, so the editor
    /// preview and the exporters, which embed only the three web formats,
    /// all understand it.
    fn prepare_image(bytes: &[u8]) -> Option<(Vec<u8>, &'static str)> {
        if let Some(kind) = Self::sniff_image_kind(bytes) {
            return Some((bytes.to_vec(), kind));
        }
        let img = craft_image_codecs::decode(bytes).ok()?;
        if img.width() == 0 || img.height() == 0 {
            return None;
        }
        let png = craft_image_codecs::encode(
            &img,
            craft_image_codecs::Format::Png,
            &craft_image_codecs::EncodeOptions::default(),
        )
        .ok()?;
        Some((png, "png"))
    }

    fn sniff_image_kind(bytes: &[u8]) -> Option<&'static str> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            Some("png")
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some("jpg")
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some("gif")
        } else {
            None
        }
    }

    /// Folder next to the save file that holds attached image files.
    fn assets_dir() -> Option<PathBuf> {
        Self::library_path()?
            .parent()
            .map(|p| p.join("ariadne-assets"))
    }

    /// Resolve an image `src` to bytes plus a lowercase extension.
    /// Supports `attachment:<id>`, `data:` URIs, and file paths (absolute,
    /// `file://`, or relative to the assets folder). Remote URLs are never
    /// fetched, so exports stay deterministic and offline-safe.
    /// Results are cached per `src` so presenter open/export don't re-read
    /// files for every slide.
    fn resolve_image_bytes(&self, src: &str) -> Option<(Vec<u8>, String)> {
        let key = src.trim().to_string();
        if let Some(cached) = self.image_bytes_cache.borrow().get(&key) {
            return cached.clone();
        }
        let out = Self::resolve_image_bytes_uncached(
            &self.attached_images,
            self.icloud_dir.as_deref(),
            &key,
        );
        self.image_bytes_cache.borrow_mut().insert(key, out.clone());
        // Attachment registry changes invalidate the cache lazily: callers
        // that mutate `attached_images` should clear it (see below).
        out
    }

    /// Uncached image resolution, shared by the UI and the export worker.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn resolve_image_bytes_uncached(
        attached_images: &[AttachedImage],
        icloud_dir: Option<&str>,
        src: &str,
    ) -> Option<(Vec<u8>, String)> {
        let src = src.trim();
        if let Some(id) = src.strip_prefix("attachment:") {
            // Browser build: the in-memory image store replaces the assets
            // folder (and the sync mirrors, which don't exist on web).
            #[cfg(target_arch = "wasm32")]
            {
                if let Some((bytes, ext)) = crate::web::images_get(id) {
                    if Self::sniff_image_kind(&bytes).is_some() {
                        let kind = if ext == "jpg" { "jpg".to_string() } else { ext };
                        return Some((bytes, kind));
                    }
                }
                return None;
            }
            let meta = attached_images.iter().find(|a| a.id == id)?;
            // Local assets first, then the synced mirrors (covers images
            // attached on another device via iCloud or Google Drive).
            let mut candidates = Vec::new();
            if let Some(dir) = Self::assets_dir() {
                candidates.push(dir.join(format!("{}.{}", meta.id, meta.ext)));
            }
            if let Some(store) = Self::icloud_store_dir(icloud_dir) {
                candidates.push(
                    store
                        .join("attachments")
                        .join(format!("{}.{}", meta.id, meta.ext)),
                );
            }
            if let Some(stage) = gdrive::staging_dir() {
                candidates.push(
                    stage
                        .join("attachments")
                        .join(format!("{}.{}", meta.id, meta.ext)),
                );
            }
            for path in candidates {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some(kind) = Self::sniff_image_kind(&bytes) {
                        return Some((bytes, kind.to_string()));
                    }
                }
            }
            return None;
        }
        if let Some(rest) = src.strip_prefix("data:") {
            let (_, data) = rest.split_once(";base64,")?;
            // Whitespace inside data URIs is ignored per spec.
            let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(compact)
                .ok()?;
            let kind = Self::sniff_image_kind(&bytes)?;
            return Some((bytes, kind.to_string()));
        }
        if src.starts_with("http://") || src.starts_with("https://") {
            return None;
        }
        let path = src
            .strip_prefix("file://")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(src));
        let path = if path.is_absolute() {
            path
        } else if let Some(assets) = Self::assets_dir() {
            // Relative paths resolve against the assets folder first, then
            // next to the library file itself.
            let cand = assets.join(&path);
            if cand.is_file() {
                cand
            } else {
                Self::library_path()
                    .and_then(|p| p.parent().map(|d| d.join(&path)))
                    .unwrap_or(cand)
            }
        } else {
            path
        };
        let bytes = std::fs::read(path).ok()?;
        let kind = Self::sniff_image_kind(&bytes)?;
        Some((bytes, kind.to_string()))
    }

    /// Pixel dimensions of an image, or None if it cannot be decoded.
    fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        image::load_from_memory(bytes)
            .ok()
            .map(|img| (img.width(), img.height()))
    }

    /// Cached dimensions keyed by `src` so exports don't decode the same
    /// file twice (once for layout, once for embedding).
    fn image_dimensions_cached(&self, src: &str, bytes: &[u8]) -> Option<(u32, u32)> {
        if let Some(cached) = self.image_dims_cache.borrow().get(src) {
            return *cached;
        }
        let out = Self::image_dimensions(bytes);
        self.image_dims_cache
            .borrow_mut()
            .insert(src.to_string(), out);
        out
    }

    /// Clear image caches when the attachment registry changes.
    fn clear_image_caches(&self) {
        self.image_bytes_cache.borrow_mut().clear();
        self.image_dims_cache.borrow_mut().clear();
    }

    /// Attach an image file to the library: copy it into the assets folder
    /// (deduped by content) and return the new attachment id.
    /// Browser build: bytes live in the in-memory image store (persisted to
    /// `localStorage`) instead of the assets folder.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn attach_image_bytes(&mut self, bytes: &[u8], name: &str, ext: &str) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(id) = crate::web::images_find_by_bytes(bytes) {
                return Some(id);
            }
            let id = format!(
                "img-{}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                self.attached_images.len()
            );
            crate::web::images_insert(
                id.clone(),
                name.to_string(),
                ext.to_string(),
                bytes.to_vec(),
            );
            self.attached_images.push(AttachedImage {
                id: id.clone(),
                name: name.to_string(),
                ext: ext.to_string(),
            });
            self.clear_image_caches();
            self.save_library();
            return Some(id);
        }
        // Reuse an existing attachment with identical content.
        if let Some(dir) = Self::assets_dir() {
            for att in &self.attached_images {
                let path = dir.join(format!("{}.{}", att.id, att.ext));
                if let Ok(existing) = std::fs::read(&path) {
                    if existing == bytes {
                        return Some(att.id.clone());
                    }
                }
            }
            std::fs::create_dir_all(&dir).ok()?;
            let id = format!(
                "img-{}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                self.attached_images.len()
            );
            std::fs::write(dir.join(format!("{id}.{ext}")), bytes).ok()?;
            self.attached_images.push(AttachedImage {
                id: id.clone(),
                name: name.to_string(),
                ext: ext.to_string(),
            });
            self.clear_image_caches();
            self.save_library();
            return Some(id);
        }
        None
    }

    /// Validate, store, and reference one image's bytes. Returns true when
    /// attached: the bytes decode as PNG/JPEG/GIF, are copied into the
    /// assets folder (deduped by content), and a
    /// `![name](attachment:id)` reference is inserted at the editor cursor
    /// (or appended when it has no focus). Failures set `status`.
    fn attach_one_image(&mut self, ctx: &egui::Context, bytes: &[u8], name: &str) -> bool {
        let name = if name.is_empty() { "image" } else { name };
        let Some((bytes, kind)) = Self::prepare_image(bytes) else {
            self.status = format!("Could not read {name} as an image");
            return false;
        };
        // Decode once here so corrupt files are rejected up front and the
        // exporters can rely on the bytes being valid.
        if Self::image_dimensions(&bytes).is_none() {
            self.status = format!("Could not decode {name}");
            return false;
        }
        let ext = if kind == "jpg" { "jpg" } else { kind };
        let Some(id) = self.attach_image_bytes(&bytes, name, ext) else {
            self.status = "Could not store the attachment".to_string();
            return false;
        };
        self.insert_at_cursor(ctx, &format!("![{name}](attachment:{id})\n"));
        true
    }

    /// Pick image files and attach them, inserting `![name](attachment:id)`
    /// references at the editor cursor (or appended when it has no focus).
    /// Attach files dropped anywhere onto the window: image bytes are stored
    /// and referenced in the sheet. Native drags carry a path that is read
    /// here; browser drags carry bytes that are read asynchronously and
    /// queued, so the frame never blocks on a file read.
    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let mut jobs: Vec<(String, Vec<u8>)> = Vec::new();
        let mut skipped = 0usize;

        #[cfg(target_arch = "wasm32")]
        jobs.extend(web_drops_drain());

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in &dropped {
            #[cfg(target_arch = "wasm32")]
            web_drops_spawn(file.clone(), ctx.clone());
            #[cfg(not(target_arch = "wasm32"))]
            match file.bytes() {
                Ok(bytes) => {
                    let name = file
                        .path()
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| "image".to_string());
                    jobs.push((name, bytes));
                }
                Err(_) => skipped += 1,
            }
        }
        if jobs.is_empty() {
            return;
        }

        let mut images = 0usize;
        let mut text_sheets = 0usize;
        let mut archives = 0usize;
        let mut detailed_status: Option<String> = None;
        for (name, bytes) in &jobs {
            match self.import_dropped(ctx, name, bytes) {
                DroppedKind::Image => images += 1,
                DroppedKind::Sheet => {
                    text_sheets += 1;
                    detailed_status = Some(self.status.clone());
                }
                DroppedKind::Archive => {
                    archives += 1;
                    detailed_status = Some(self.status.clone());
                }
                DroppedKind::Skipped => skipped += 1,
            }
        }

        let mut parts: Vec<String> = Vec::new();
        if images > 0 {
            parts.push(format!(
                "attached {images} {}",
                if images == 1 { "image" } else { "images" }
            ));
        }
        if text_sheets > 0 {
            parts.push(format!(
                "imported {text_sheets} {}",
                if text_sheets == 1 { "sheet" } else { "sheets" }
            ));
        }
        if archives > 0 {
            parts.push(format!(
                "imported {archives} archive{}",
                if archives == 1 { "" } else { "s" }
            ));
        }
        if parts.is_empty() {
            if skipped > 0 {
                self.status =
                    "Skipped: drop an image, a manuscript (Word, OpenDocument, RTF, HTML, EPUB, Markdown or plain text), or a project archive".to_string();
            }
            return;
        }
        if let (1, true) = (archives, images == 0 && text_sheets == 0 && skipped == 0) {
            if let Some(message) = detailed_status {
                self.status = message;
                self.save_library();
                return;
            }
        }
        // One manuscript on its own keeps the importer's detailed status
        // (which names anything left out); "imported 1 sheet" would hide it.
        if images == 0 && archives == 0 && text_sheets == 1 && skipped == 0 {
            if let Some(message) = detailed_status {
                self.status = message;
                self.save_library();
                return;
            }
        }
        self.status = format!("Dropped: {}", parts.join(", "));
        self.save_library();
    }

    /// Import one dropped file, whatever it turns out to be; the caller keeps
    /// the counts and the summary. Sets `status` to the detailed message.
    fn import_dropped(&mut self, ctx: &egui::Context, name: &str, bytes: &[u8]) -> DroppedKind {
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "zip" {
            return match self.import_project_archive_bytes(bytes) {
                Ok(message) => {
                    self.status = message;
                    DroppedKind::Archive
                }
                Err(e) => {
                    self.status = format!("Archive import failed: {e}");
                    DroppedKind::Skipped
                }
            };
        }
        if let Some(format) = import::sniff(name, bytes) {
            return if self.import_manuscript(name, bytes, format) {
                DroppedKind::Sheet
            } else {
                DroppedKind::Skipped
            };
        }
        // Everything else is tried as an image attachment, which needs a sheet
        // to insert the reference into.
        if self.sheets.is_empty() {
            self.status = "Add a sheet before attaching images".to_string();
            return DroppedKind::Skipped;
        }
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "image".to_string());
        if self.attach_one_image(ctx, bytes, &stem) {
            DroppedKind::Image
        } else {
            DroppedKind::Skipped
        }
    }

    /// The section an import lands in: the selected group's, else the
    /// selected sheet's, else Documents.
    fn import_section(&self) -> Section {
        let group = match self.selection {
            SidebarSelection::Group(g) => Some(g),
            SidebarSelection::Sheet(s) => self.sheets.get(s).and_then(|s| s.group),
            _ => None,
        }
        .filter(|g| *g < self.groups.len());
        group
            .and_then(|g| self.groups.get(g))
            .map(|g| g.section)
            .unwrap_or_else(|| {
                self.sheets
                    .get(self.selected_sheet)
                    .map(|s| s.section)
                    .unwrap_or(Section::Documents)
            })
    }

    /// Append one imported sheet and return its index. Selection is left to
    /// the caller: a single import selects the sheet, a book selects the
    /// group.
    fn push_imported_sheet(
        &mut self,
        section: Section,
        group: Option<usize>,
        content: String,
        now: SystemTime,
    ) -> usize {
        let id = new_sheet_id();
        self.created_dates.insert(id.clone(), now);
        self.sheets.push(Sheet {
            id,
            conflict_of: None,
            section,
            content,
            group,
            trashed: false,
            modified: now,
            material: false,
            favorite: false,
            keywords: Vec::new(),
        });
        let idx = self.sheets.len() - 1;
        if let Some(g) = group.and_then(|g| self.groups.get_mut(g)) {
            g.expanded = true;
        }
        idx
    }

    /// Turn a dropped Markdown/plain-text file into a new sheet in the
    /// current group/section, selecting it so the text is immediately visible.
    fn import_text_sheet(&mut self, filename: &str, text: String) {
        let stem = std::path::Path::new(filename)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Imported".to_string());
        let group = match self.selection {
            SidebarSelection::Group(g) => Some(g),
            SidebarSelection::Sheet(s) => self.sheets.get(s).and_then(|s| s.group),
            _ => None,
        }
        .filter(|g| *g < self.groups.len());
        let section = self.import_section();
        let content = if text.trim().is_empty() {
            format!("# {stem}\n\n")
        } else {
            text
        };
        let idx = self.push_imported_sheet(section, group, content, SystemTime::now());
        self.selected_sheet = idx;
        self.selected_sheets = vec![idx];
        self.selection = SidebarSelection::Sheet(idx);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.status = format!("Imported {stem}");
    }

    /// Read one dropped or picked manuscript into the library. A single
    /// document becomes one sheet in the current group; an EPUB becomes a
    /// group named after the book with one sheet per chapter. Returns false
    /// when the file could not be read, with the reason on the status line.
    /// Pictures and equations are reported as left out until the importer
    /// carries them (see `docs/craft-libs-integration.md`).
    fn import_manuscript(&mut self, filename: &str, bytes: &[u8], format: import::Format) -> bool {
        let imported = match import::read(format, bytes) {
            Ok(imported) => imported,
            Err(e) => {
                self.status = format!("Could not import {filename}: {e}");
                return false;
            }
        };
        let stem = std::path::Path::new(filename)
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Imported".to_string());
        let mut status = {
            let mut status = format!("Imported {stem} ({})", format.label());
            if imported.pictures_dropped > 0 {
                status.push_str(&format!(
                    "; {} image{} not imported yet",
                    imported.pictures_dropped,
                    if imported.pictures_dropped == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
            status
        };
        if imported.sheets.len() > 1 {
            let chapters = imported.sheets.len();
            let section = self.import_section();
            let now = SystemTime::now();
            self.groups.push(Group {
                id: new_group_id(),
                modified: now,
                name: stem.clone(),
                section,
                expanded: true,
                parent: None,
            });
            let group = self.groups.len() - 1;
            let first = self.sheets.len();
            for sheet in imported.sheets {
                self.push_imported_sheet(section, Some(group), sheet.markdown, now);
            }
            self.selection = SidebarSelection::Group(group);
            self.selected_sheet = first;
            self.selected_sheets = vec![first];
            self.ensure_visible_selection();
            self.reset_word_baseline();
            status = format!("Imported {chapters} chapters from {stem}");
            if imported.pictures_dropped > 0 {
                status.push_str(&format!(
                    "; {} image{} not imported yet",
                    imported.pictures_dropped,
                    if imported.pictures_dropped == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
        } else {
            let markdown = imported
                .sheets
                .into_iter()
                .next()
                .map(|sheet| sheet.markdown)
                .unwrap_or_default();
            self.import_text_sheet(filename, markdown);
        }
        self.status = status;
        true
    }

    /// Remove the hard-break markers an earlier manuscript import wrote (a
    /// trailing `\`, or a line that is only the marker) from the sheets in
    /// view: the selected sheets, or every sheet of the selected group.
    /// The line breaks stay; only the markers go.
    fn strip_hard_breaks_from_selection(&mut self) {
        let targets: Vec<usize> = match self.selection {
            SidebarSelection::Group(group) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, sheet)| sheet.group == Some(group) && !sheet.trashed)
                .map(|(idx, _)| idx)
                .collect(),
            _ => self.editor_targets(),
        };
        let now = SystemTime::now();
        let mut markers = 0usize;
        let mut changed = 0usize;
        for idx in targets {
            let Some(sheet) = self.sheets.get_mut(idx) else {
                continue;
            };
            let found = sheet
                .content
                .lines()
                .filter(|line| line.trim_end().ends_with('\\'))
                .count();
            if found == 0 {
                continue;
            }
            sheet.content = import::strip_hard_break_markers(&sheet.content);
            sheet.modified = now;
            markers += found;
            changed += 1;
        }
        if changed == 0 {
            self.status = "No hard-break markers in the sheets in view".to_string();
            return;
        }
        self.status = format!(
            "Removed {markers} line-break marker{} from {changed} sheet{}",
            if markers == 1 { "" } else { "s" },
            if changed == 1 { "" } else { "s" },
        );
        self.save_library();
    }

    /// Answers from the native pickers, applied on the frame they arrive.
    #[cfg(feature = "dialogs")]
    fn pump_dialogs(&mut self) {
        for (then, answer) in self.dialogs.take_answers() {
            match answer {
                craft_dialogs::Answer::Paths(paths) => {
                    if let Some(path) = paths.into_iter().next() {
                        self.finish_dialog(then, path);
                    }
                }
                craft_dialogs::Answer::Saved { path, .. } => self.finish_dialog(then, path),
                craft_dialogs::Answer::Cancelled => self.status = "Cancelled".to_string(),
                craft_dialogs::Answer::Unavailable(why) => {
                    self.status = format!("Could not show the file picker: {why}");
                }
                _ => {}
            }
        }
    }

    /// The work a picker's answer starts, on the frame it arrives.
    #[cfg(feature = "dialogs")]
    fn finish_dialog(&mut self, then: PendingDialog, path: std::path::PathBuf) {
        match then {
            PendingDialog::ImportManuscript => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported".to_string());
                match std::fs::read(&path) {
                    Ok(bytes) => match import::sniff(&name, &bytes) {
                        Some(format) => {
                            self.import_manuscript(&name, &bytes, format);
                        }
                        None => self.status = format!("Unsupported file: {name}"),
                    },
                    Err(e) => self.status = format!("Could not read {}: {e}", path.display()),
                }
            }
            PendingDialog::AttachFont => {
                let location = path.to_string_lossy().to_string();
                match Self::probe_font_file(&location) {
                    Some((family, _)) => {
                        if !self.attached_fonts.contains(&location) {
                            self.attached_fonts.push(location);
                        }
                        self.status = format!("Attached font {family}");
                        self.save_library();
                    }
                    None => {
                        self.status = format!(
                            "Could not read a font from {}",
                            path.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| location.clone())
                        )
                    }
                }
            }
            PendingDialog::ImportArchive => match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Err(e) = self.import_project_archive_bytes(&bytes) {
                        self.status = format!("Archive import failed: {e}");
                    }
                }
                Err(e) => self.status = format!("Could not read the archive: {e}"),
            },
            PendingDialog::ImportTheme => match std::fs::read_to_string(&path) {
                Err(e) => self.status = format!("Could not read the theme file ({e})"),
                Ok(text) => match custom_theme::import_json(&text) {
                    Err(msg) => self.status = format!("Could not import the theme: {msg}"),
                    Ok(mut t) => {
                        t.name = self.unused_custom_name(&t.name, None);
                        let name = t.name.clone();
                        let id = t.id.clone();
                        self.custom_themes.push(t);
                        self.active_custom = Some(id);
                        self.save_custom_themes();
                        self.status = format!("Imported {name}");
                    }
                },
            },
            PendingDialog::ImportStyle => self.import_style_file(&path),
            PendingDialog::SavePresentation {
                bytes,
                label,
                warnings,
            } => match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    self.status = format!("Exported presentation ({label}) to {}", path.display());
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Export failed: {e}"),
            },
            PendingDialog::SaveArchive { bytes } => match std::fs::write(&path, &bytes) {
                Ok(()) => self.status = format!("Shared project archive to {}", path.display()),
                Err(e) => self.status = format!("Archive failed: {e}"),
            },
            PendingDialog::SaveExport {
                bytes,
                count,
                noun,
                warnings,
                ..
            } => match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    self.status = format!("Exported {count} {noun} to {}", path.display());
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Export failed: {e}"),
            },
            PendingDialog::SaveTheme { json, name } => match std::fs::write(&path, json) {
                Ok(()) => self.status = format!("Exported {name}"),
                Err(e) => self.status = format!("Could not write the theme file ({e})"),
            },
        }
    }

    /// Pick a manuscript file and import it as a sheet. The browser build
    /// has no native dialog: dropping the file on the window does the same.
    fn import_manuscript_dialog(&mut self) {
        #[cfg(feature = "dialogs")]
        {
            let all: Vec<&str> = [
                import::Format::Docx,
                import::Format::Doc,
                import::Format::Odt,
                import::Format::Rtf,
                import::Format::Html,
                import::Format::Epub,
                import::Format::Markdown,
                import::Format::Text,
            ]
            .into_iter()
            .flat_map(|format| format.extensions().iter().copied())
            .collect();
            self.dialogs.ask(
                craft_dialogs::FileDialog::open()
                    .title("Import manuscript")
                    .filter("Manuscripts", all.as_slice()),
                PendingDialog::ImportManuscript,
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            self.status = "Manuscript import isn't available in the browser build yet".to_string();
        }
    }

    /// Encode raw RGBA pixels as PNG bytes for `attach_one_image`. None
    /// when the dimensions and buffer disagree or encoding fails.
    fn encode_png_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Option<Vec<u8>> {
        let pixels =
            image::RgbaImage::from_raw(width.try_into().ok()?, height.try_into().ok()?, rgba)?;
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(pixels)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .ok()?;
        Some(buf)
    }

    /// Read an RGBA image off the system clipboard and PNG-encode it for
    /// `attach_one_image`. None when the clipboard holds no image (or its
    /// pixels cannot be encoded), so text paste proceeds untouched.
    /// Browser build: no OS clipboard image API is wired up yet, so image
    /// paste reads nothing (drag-and-drop still works) and text is untouched.
    fn clipboard_image_png() -> Option<Vec<u8>> {
        #[cfg(target_arch = "wasm32")]
        {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut clipboard = arboard::Clipboard::new().ok()?;
            let img = clipboard.get_image().ok()?;
            Self::encode_png_rgba(img.width, img.height, img.bytes.into_owned())
        }
    }

    /// Paste a clipboard image into the focused sheet when one is there.
    /// Returns true when an image was attached (the keypress should be
    /// consumed); false leaves normal text paste alone.
    fn paste_clipboard_image(&mut self, ctx: &egui::Context) -> bool {
        if self.sheets.is_empty() {
            return false;
        }
        let Some(png) = Self::clipboard_image_png() else {
            return false;
        };
        if self.attach_one_image(ctx, &png, "pasted image") {
            self.status = "Attached 1 image".to_string();
            self.save_library();
            true
        } else {
            false
        }
    }

    /// Insert text at the focused sheet editor's cursor, or append to the
    /// focused sheet when the editor is not focused.
    fn insert_at_cursor(&mut self, ctx: &egui::Context, text: &str) {
        let targets = self.editor_targets();
        let mut sel = self.selected_sheet;
        // Prefer whichever selected sheet's editor actually has focus.
        for idx in &targets {
            let edit_id = self.editor_widget_id(*idx);
            if ctx.memory(|m| m.has_focus(edit_id)) {
                sel = *idx;
                break;
            }
        }
        let edit_id = self.editor_widget_id(sel);
        let Some(sheet) = self.sheets.get_mut(sel) else {
            return;
        };
        if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
            if let Some(range) = state.cursor.char_range() {
                let at: usize = range.primary.index.0.min(sheet.content.chars().count());
                let byte: usize = sheet.content.chars().take(at).map(|c| c.len_utf8()).sum();
                sheet.content.insert_str(byte, text);
                let mut c = range.primary;
                c.index = (at + text.chars().count()).into();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                egui::TextEdit::store_state(ctx, edit_id, state);
                sheet.modified = SystemTime::now();
                self.save_library();
                return;
            }
        }
        // No cursor to place: append instead.
        if !sheet.content.ends_with('\n') {
            sheet.content.push('\n');
        }
        sheet.content.push_str(text);
        sheet.modified = SystemTime::now();
        self.save_library();
    }

    /// egui family name holding the user-picked editor font, if any.
    const EDITOR_FONT_FAMILY: &'static str = "Ariadne Editor";

    /// Filename stem from the first selected sheet's title, made filesystem-safe.
    fn export_stem(sheets: &[Sheet], idxs: &[usize]) -> String {
        let first = idxs
            .first()
            .and_then(|i| sheets.get(*i))
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "untitled".to_string());
        let mut stem: String = first
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else if c.is_whitespace() {
                    '-'
                } else {
                    '\0'
                }
            })
            .filter(|c| *c != '\0')
            .collect();
        while stem.contains("--") {
            stem = stem.replace("--", "-");
        }
        stem = stem.trim_matches('-').to_string();
        if stem.is_empty() {
            stem = "ariadne-export".to_string();
        }
        if stem.chars().count() > 40 {
            stem = stem.chars().take(40).collect();
        }
        if idxs.len() > 1 {
            stem = format!("{stem}-plus-{}", idxs.len() - 1);
        }
        stem
    }

    /// Build the export bytes and write them to disk: through a save dialog
    /// when the `dialogs` feature is on, otherwise into the Downloads folder
    /// (or temp dir) with the path reported in the status bar.
    fn do_export(&mut self, fmt: ExportFormat) {
        self.start_document_export(fmt, false);
    }

    /// Build an export and deliver it. Page-heavy formats (PDF/DOCX/EPUB)
    /// run on a worker thread so a long manuscript cannot freeze the UI;
    /// text formats stay synchronous because they are effectively instant.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn start_document_export(&mut self, fmt: ExportFormat, open_with_app: bool) {
        let targets = self.export_targets();
        if targets.is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        if self.export_rx.is_some() {
            self.status = "An export is already running".to_string();
            return;
        }
        let stem = Self::export_stem(&self.sheets, &targets);
        let filename = format!("{stem}.{}", fmt.extension());
        let heavy = !cfg!(target_arch = "wasm32")
            && matches!(
                fmt,
                ExportFormat::Pdf | ExportFormat::Docx | ExportFormat::Epub | ExportFormat::Odt
            );
        if !heavy {
            let (bytes, warnings) = self.export_bytes_for(fmt, &targets);
            if open_with_app {
                self.finish_share_export(&bytes, &filename, &warnings);
            } else {
                self.write_export_file(&bytes, &filename, fmt, &warnings);
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut warnings = Vec::new();
            if let Some(warning) = self.refresh_active_style() {
                warnings.push(warning);
            }
            let sheets = self.sheets.clone();
            let export_css = self.export_css.clone();
            let attached_fonts = self.attached_fonts.clone();
            let attached_images = self.attached_images.clone();
            let export_author = self.export_author.clone();
            let export_language = self.export_language.clone();
            let export_cover = self.export_cover.clone();
            let smart_quotes = self.smart_quotes;
            let idxs = targets.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut app = Self::export_worker_app(
                    sheets,
                    export_css,
                    attached_fonts,
                    attached_images,
                    export_author,
                    export_language,
                    export_cover,
                    smart_quotes,
                );
                let (bytes, mut worker_warnings) = match fmt {
                    ExportFormat::Pdf => app.export_pdf_bytes(&idxs),
                    ExportFormat::Docx => (app.export_docx_bytes(&idxs), Vec::new()),
                    ExportFormat::Epub => (app.export_epub_bytes(&idxs), Vec::new()),
                    ExportFormat::Odt => (app.export_odt_bytes(&idxs), Vec::new()),
                    _ => (Vec::new(), Vec::new()),
                };
                worker_warnings.extend(warnings);
                let _ = tx.send(ExportWorkerResult {
                    bytes,
                    warnings: worker_warnings,
                });
            });
            self.export_rx = Some(rx);
            self.export_pending = Some(ExportPending {
                filename,
                fmt,
                open_with_app,
            });
            self.status = "Exporting…".to_string();
            self.show_export_popover = false;
        }
    }

    /// Poll the export worker and deliver finished bytes on the UI thread
    /// (dialogs and browser downloads must run here).
    fn poll_export_job(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.export_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.export_rx = None;
                let Some(pending) = self.export_pending.take() else {
                    return;
                };
                if pending.open_with_app {
                    self.finish_share_export(&result.bytes, &pending.filename, &result.warnings);
                } else {
                    self.write_export_file(
                        &result.bytes,
                        &pending.filename,
                        pending.fmt,
                        &result.warnings,
                    );
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.export_rx = None;
                self.export_pending = None;
                self.status = "Export failed: the worker stopped unexpectedly".to_string();
            }
        }
    }

    /// Build export bytes for the given sheets, refreshing the active style
    /// from its file first so outside edits apply.
    fn export_bytes_for(&mut self, fmt: ExportFormat, targets: &[usize]) -> (Vec<u8>, Vec<String>) {
        let mut warnings: Vec<String> = Vec::new();
        if let Some(warning) = self.refresh_active_style() {
            warnings.push(warning);
        }
        let bytes: Vec<u8> = match fmt {
            ExportFormat::Md => self.export_markdown(targets).into_bytes(),
            ExportFormat::Html => self.export_html(targets).into_bytes(),
            ExportFormat::Rtf => self.export_rtf(targets).into_bytes(),
            ExportFormat::Pdf => {
                let (bytes, mut w) = self.export_pdf_bytes(targets);
                warnings.append(&mut w);
                bytes
            }
            ExportFormat::Docx => self.export_docx_bytes(targets),
            ExportFormat::Epub => self.export_epub_bytes(targets),
            ExportFormat::Odt => self.export_odt_bytes(targets),
            ExportFormat::Latex => self.export_latex(targets).into_bytes(),
        };
        (bytes, warnings)
    }

    /// Build a self-contained `.zip` of the whole project: the library
    /// (groups, sheets, settings, tombstones), attachment files, per-sheet
    /// history, and a small metadata record. Natural backup/share path for
    /// a file-based library, and readable with any zip tool.
    fn project_archive_bytes(&self) -> Vec<u8> {
        let sheet_order: Vec<String> = self.sheets.iter().map(|s| s.id.clone()).collect();
        let selection_id = match self.selection {
            SidebarSelection::Group(g) => self.groups.get(g).map(|gr| gr.id.clone()),
            SidebarSelection::Sheet(s) => self.sheets.get(s).map(|sh| sh.id.clone()),
            SidebarSelection::Filter(_) => None,
        };
        let selected_sheet_id = self.sheets.get(self.selected_sheet).map(|s| s.id.clone());
        let selected_sheets_ids: Vec<String> = self
            .selected_sheets
            .iter()
            .filter_map(|i| self.sheets.get(*i).map(|s| s.id.clone()))
            .collect();
        let saved = SavedLibrary {
            version: 1,
            groups: self.groups.clone(),
            sheets: self.sheets.clone(),
            selection: self.selection,
            selected_sheet: self.selected_sheet,
            selected_sheets: self.selected_sheets.clone(),
            group_material: self.group_material,
            export_css: self.export_css.clone(),
            export_css_name: self.export_css_name.clone(),
            export_author: self.export_author.clone(),
            export_language: self.export_language.clone(),
            export_cover: self.export_cover.clone(),
            smart_quotes: self.smart_quotes,
            style_guide_added: self.style_guide_added,
            style_guide_version: self.style_guide_version,
            present_demo_added: self.present_demo_added,
            attached_fonts: self.attached_fonts.clone(),
            attached_images: self.attached_images.clone(),
            export_format: self.export_format,
            editor_font_size: self.editor_font_size,
            sidebars_visible: self.library_visible && self.sheets_visible,
            library_visible: Some(self.library_visible),
            sheets_visible: Some(self.sheets_visible),
            word_goal: self.word_goal,
            daily_goal: self.daily_goal,
            deadline: self.deadline,
            deadline_target: self.deadline_target,
            daily_words: self.daily_words.clone(),
            app_theme: self.app_theme,
            editor_font_family: self.editor_font_family.clone(),
            present_colors: self.present_colors.clone(),
            present_font_family: None,
            present_header_font: self.present_header_font.clone(),
            present_body_font: self.present_body_font.clone(),
            present_aspect: self.present_aspect,
            tombstones: self.tombstones.clone(),
            sheet_order,
            selection_id,
            selected_sheet_id,
            selected_sheets_ids,
            icloud_dir: None,
            grammar_enabled: self.grammar.enabled,
            spell_dialect: self.grammar.dialect,
            proof_language: self.grammar.language.clone(),
            typewriter: self.typewriter,
            focus_mode: self.focus_mode,
            focus_scope: self.focus_scope,
            style_visible: self.grammar.style_visible,
            created_dates: self.created_dates.clone(),
            group_styles: self.group_styles.clone(),
            keyword_styles: self.keyword_styles.clone(),
            dictionary_adds: self.grammar.dict_adds.iter().cloned().collect(),
            dictionary_removes: self.grammar.dict_removes.iter().cloned().collect(),
            dirty: false,
        };
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        if let Ok(text) = serde_json::to_vec_pretty(&saved) {
            files.push(("library.json".to_string(), text));
        }
        // History keyed by sheet UUID: indices are session-local and would
        // point at the wrong sheets after a reorder or merge.
        let mut history: std::collections::BTreeMap<String, &Vec<Snapshot>> =
            std::collections::BTreeMap::new();
        for (idx, snaps) in self.history.iter() {
            if snaps.is_empty() {
                continue;
            }
            if let Some(sheet) = self.sheets.get(*idx) {
                history.insert(sheet.id.clone(), snaps);
            }
        }
        if let Ok(text) = serde_json::to_vec_pretty(&history) {
            files.push(("history.json".to_string(), text));
        }
        let meta = serde_json::json!({
            "format": "ariadne-project-archive",
            "format_version": 1,
            "app_version": env!("CARGO_PKG_VERSION"),
            "created": Self::now_secs(),
            "groups": self.groups.len(),
            "sheets": self.sheets.len(),
            "attachments": self.attached_images.len(),
        });
        if let Ok(text) = serde_json::to_vec_pretty(&meta) {
            files.push(("metadata.json".to_string(), text));
        }
        // Attachment bytes travel with the library so the archive can be
        // restored on another machine without dangling `attachment:` refs.
        for img in &self.attached_images {
            let src = format!("attachment:{}", img.id);
            if let Some((bytes, ext)) = self.resolve_image_bytes(&src) {
                files.push((format!("attachments/{}.{}", img.id, ext), bytes));
            }
        }
        let refs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        crate::archive::build_zip(&refs)
    }

    /// Save the project archive via the native dialog (or a browser download
    /// / Downloads folder without dialogs), reporting into the status bar.
    fn save_project_archive(&mut self) {
        let bytes = self.project_archive_bytes();
        let stamp = format_created_date(SystemTime::now());
        let filename = format!("Ariadne project {stamp}.zip");
        #[cfg(feature = "dialogs")]
        {
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(&filename)
                    .filter("Ariadne project archive", &["zip"]),
                PendingDialog::SaveArchive {
                    bytes: bytes.clone(),
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            #[cfg(target_arch = "wasm32")]
            {
                if crate::web::download(&filename, &bytes, crate::web::mime_for_ext("zip")) {
                    self.status = "Downloaded project archive".to_string();
                } else {
                    self.status = "Archive failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(std::env::temp_dir);
                let path = dir.join(&filename);
                match std::fs::write(&path, &bytes) {
                    Ok(()) => self.status = format!("Shared project archive to {}", path.display()),
                    Err(e) => self.status = format!("Archive failed: {e}"),
                }
            }
        }
    }

    /// Remove attachments no sheet references anymore. Manual cleanup:
    /// deleting image files automatically could lose one the user is about
    /// to re-reference.
    fn remove_unused_attachments(&mut self) -> usize {
        let referenced: std::collections::HashSet<String> =
            Self::referenced_attachments(&self.sheets)
                .into_iter()
                .collect();
        let unused: Vec<AttachedImage> = self
            .attached_images
            .iter()
            .filter(|a| !referenced.contains(&a.id))
            .cloned()
            .collect();
        if unused.is_empty() {
            self.status = "No unused images to remove".to_string();
            return 0;
        }
        #[cfg(target_arch = "wasm32")]
        {
            for att in &unused {
                crate::web::images_remove(&att.id);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(dir) = Self::assets_dir() {
                for att in &unused {
                    let _ = std::fs::remove_file(dir.join(format!("{}.{}", att.id, att.ext)));
                }
            }
        }
        self.attached_images.retain(|a| referenced.contains(&a.id));
        self.clear_image_caches();
        self.status = format!(
            "Removed {} unused {}",
            unused.len(),
            if unused.len() == 1 { "image" } else { "images" }
        );
        self.save_library();
        unused.len()
    }

    /// Validate an archive entry name under `attachments/` and return its
    /// attachment id + extension. Anything with a path separator, `..`, or
    /// non-image characters is ignored, so an archive can never write
    /// outside the assets folder.
    fn archive_attachment_name(name: &str) -> Option<(String, String)> {
        let rest = name.strip_prefix("attachments/")?;
        if rest.contains('/') || rest.contains('\\') || rest.contains("..") {
            return None;
        }
        let (id, ext) = rest.rsplit_once('.')?;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return None;
        }
        let ext = ext.to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif") {
            return None;
        }
        Some((id.to_string(), ext))
    }

    /// Store one attachment restored from a project archive. Native builds
    /// write the assets file; the browser build fills its image slot.
    fn store_imported_attachment(&self, id: &str, ext: &str, bytes: &[u8]) {
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::images_insert(
                id.to_string(),
                id.to_string(),
                ext.to_string(),
                bytes.to_vec(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(dir) = Self::assets_dir() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = Self::atomic_write(&dir.join(format!("{id}.{ext}")), bytes);
            }
        }
    }

    /// Merge a project archive (`.zip`) into the current library. Restores
    /// sheets, groups, settings, history and attachments. Tombstones stored
    /// in the archive are ignored so importing a backup never deletes newer
    /// work.
    fn import_project_archive_bytes(&mut self, bytes: &[u8]) -> Result<String, String> {
        let entries = crate::archive::read_entries(bytes)?;
        let library = entries
            .iter()
            .find(|(name, _)| name == "library.json")
            .map(|(_, data)| data.clone())
            .ok_or_else(|| "Not an Ariadne project archive: library.json is missing".to_string())?;
        // Ignore archive tombstones: they describe deletions from the
        // archive's own history, not a reason to delete current sheets.
        let mut value: serde_json::Value =
            serde_json::from_slice(&library).map_err(|e| format!("Bad archive library: {e}"))?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "tombstones".to_string(),
                serde_json::Value::Array(Vec::new()),
            );
        }
        let library =
            serde_json::to_vec(&value).map_err(|e| format!("Could not read archive: {e}"))?;

        // Register attachment metadata before sheets start resolving images.
        let mut attachment_count = 0usize;
        for (name, _) in &entries {
            if let Some((id, ext)) = Self::archive_attachment_name(name) {
                if !self.attached_images.iter().any(|a| a.id == id) {
                    self.attached_images.push(AttachedImage {
                        id: id.clone(),
                        name: id.clone(),
                        ext,
                    });
                }
                attachment_count += 1;
            }
        }

        let before = self.sheets.len();
        let changed = Self::merge_store_bytes(
            &mut self.groups,
            &mut self.sheets,
            &mut self.tombstones,
            &mut self.grammar.dict_adds,
            &mut self.grammar.dict_removes,
            &mut self.created_dates,
            &mut self.group_styles,
            &mut self.keyword_styles,
            &mut self.daily_words,
            &library,
            &mut self.sync_hashes,
            "archive-import",
        );
        // An import must be repeatable (e.g. restoring after deleting a
        // sheet), so never let the hash gate skip the next identical file.
        self.sync_hashes.remove("archive-import");

        for (name, data) in &entries {
            if let Some((id, ext)) = Self::archive_attachment_name(name) {
                self.store_imported_attachment(&id, &ext, data);
            }
        }

        // Snapshots are keyed by sheet UUID in the archive.
        if let Some(history) = entries
            .iter()
            .find(|(name, _)| name == "history.json")
            .map(|(_, data)| data)
        {
            if let Ok(map) =
                serde_json::from_slice::<std::collections::HashMap<String, Vec<Snapshot>>>(history)
            {
                let mut history_changed = false;
                for (uuid, mut snaps) in map {
                    let Some(idx) = self.sheets.iter().position(|s| s.id == uuid) else {
                        continue;
                    };
                    snaps.truncate(Self::MAX_SNAPSHOTS);
                    let list = self.history.entry(idx).or_default();
                    let before_len = list.len();
                    list.extend(snaps);
                    list.sort_by_key(|s| s.at);
                    list.dedup_by(|a, b| a.content == b.content && a.at == b.at);
                    while list.len() > Self::MAX_SNAPSHOTS {
                        list.remove(0);
                    }
                    if list.len() != before_len {
                        history_changed = true;
                    }
                }
                if history_changed {
                    self.save_history();
                }
            }
        }

        let added = self.sheets.len().saturating_sub(before);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
        let message = if changed || added > 0 {
            format!(
                "Imported project archive: {added} new {}, {attachment_count} {}",
                if added == 1 { "sheet" } else { "sheets" },
                if attachment_count == 1 {
                    "attachment"
                } else {
                    "attachments"
                }
            )
        } else {
            "Archive had no new content".to_string()
        };
        self.status = message.clone();
        Ok(message)
    }

    /// Pick a project archive and merge it into the current library.
    fn import_project_archive(&mut self) {
        #[cfg(feature = "dialogs")]
        {
            self.dialogs.ask(
                craft_dialogs::FileDialog::open()
                    .title("Import project archive")
                    .filter("Ariadne project archive", &["zip"]),
                PendingDialog::ImportArchive,
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            #[cfg(target_arch = "wasm32")]
            {
                self.status =
                    "Drag a project archive (.zip) into the window to import it".to_string();
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.status = "Importing an archive needs the dialogs feature".to_string();
            }
        }
    }

    /// Write finished export bytes to disk via a save dialog (or straight to
    /// Downloads without the dialogs feature), reporting into the status bar.
    fn write_export_file(
        &mut self,
        bytes: &[u8],
        filename: &str,
        fmt: ExportFormat,
        warnings: &[String],
    ) {
        let count = self.export_targets().len();
        let noun = if count == 1 { "sheet" } else { "sheets" };
        #[cfg(feature = "dialogs")]
        {
            let (label, ext) = match fmt {
                ExportFormat::Md => ("Markdown", "md"),
                ExportFormat::Html => ("Web page", "html"),
                ExportFormat::Rtf => ("Rich Text", "rtf"),
                ExportFormat::Pdf => ("PDF", "pdf"),
                ExportFormat::Docx => ("Word", "docx"),
                ExportFormat::Epub => ("ePub", "epub"),
                ExportFormat::Odt => ("OpenDocument", "odt"),
                ExportFormat::Latex => ("LaTeX", "tex"),
            };
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter(label, &[ext]),
                PendingDialog::SaveExport {
                    bytes: bytes.to_vec(),
                    fmt,
                    count,
                    noun: noun.to_string(),
                    warnings: warnings.to_vec(),
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            // Browser build: no save dialog exists, so hand the bytes to
            // the browser as a download.
            #[cfg(target_arch = "wasm32")]
            {
                if crate::web::download(filename, bytes, crate::web::mime_for_ext(&fmt.extension()))
                {
                    self.status = format!("Downloaded {count} {noun}");
                    Self::append_warnings(&mut self.status, warnings);
                } else {
                    self.status = "Export failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(std::env::temp_dir);
                let path = dir.join(&filename);
                match std::fs::write(&path, &bytes) {
                    Ok(()) => {
                        self.status = format!("Exported {count} {noun} to {}", path.display());
                        Self::append_warnings(&mut self.status, &warnings);
                    }
                    Err(e) => self.status = format!("Export failed: {e}"),
                }
            }
        }
    }

    fn append_warnings(status: &mut String, warnings: &[String]) {
        for w in warnings {
            status.push_str(" (");
            status.push_str(w);
            status.push(')');
        }
    }

    /// Human-readable byte size for the preview dialog.
    fn human_size(bytes: usize) -> String {
        if bytes < 1024 {
            format!("{bytes} B")
        } else if bytes < 1024 * 1024 {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        } else {
            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
        }
    }

    /// Count non-overlapping occurrences of a byte needle.
    fn count_occurrences(haystack: &[u8], needle: &[u8]) -> usize {
        if needle.is_empty() || haystack.len() < needle.len() {
            return 0;
        }
        haystack
            .windows(needle.len())
            .filter(|w| *w == needle)
            .count()
    }

    /// One-line summary of binary export output for the preview dialog.
    fn export_summary(fmt: ExportFormat, bytes: &[u8]) -> String {
        let size = Self::human_size(bytes.len());
        match fmt {
            ExportFormat::Pdf => {
                let mut parts = vec![format!("PDF document"), format!("{size}")];
                let pages = Self::count_occurrences(bytes, b"/Type /Page ")
                    + Self::count_occurrences(bytes, b"/Type/Page");
                if pages > 0 {
                    parts.push(format!(
                        "{} {}",
                        pages,
                        if pages == 1 { "page" } else { "pages" }
                    ));
                }
                let fonts = Self::count_occurrences(bytes, b"FontFile2");
                if fonts > 0 {
                    parts.push(format!(
                        "{} embedded {}",
                        fonts,
                        if fonts == 1 { "font" } else { "fonts" }
                    ));
                }
                let images = Self::count_occurrences(bytes, b"/Subtype/Image")
                    + Self::count_occurrences(bytes, b"/Subtype /Image");
                if images > 0 {
                    parts.push(format!(
                        "{} {}",
                        images,
                        if images == 1 { "image" } else { "images" }
                    ));
                }
                parts.join(" · ")
            }
            ExportFormat::Docx => {
                let media = Self::count_occurrences(bytes, b"word/media/");
                let mut s = format!("Word document · {size}");
                if media > 0 {
                    s.push_str(&format!(
                        " · {} {}",
                        media,
                        if media == 1 { "image" } else { "images" }
                    ));
                }
                s
            }
            ExportFormat::Epub => {
                let media = Self::count_occurrences(bytes, b"OEBPS/images/");
                let mut s = format!("ePub book · {size}");
                if media > 0 {
                    s.push_str(&format!(
                        " · {} {}",
                        media,
                        if media == 1 { "image" } else { "images" }
                    ));
                }
                s
            }
            _ => format!("{} · {size}", fmt.label()),
        }
    }

    /// Build the selected export and stash it for the preview dialog.
    /// Closes the export popover; the preview dialog offers Save and Open.
    fn open_preview_window(&mut self, fmt: ExportFormat) {
        if self.export_targets().is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        self.export_format = fmt;
        self.preview_window_open = true;
        self.show_export_popover = false;
    }

    /// Viewport id of the live export preview window.
    fn preview_viewport_id() -> egui::ViewportId {
        egui::ViewportId::from_hash_of("ariadne-export-preview")
    }

    /// Hash one export block for the preview cache key.
    fn hash_preview_block<H: std::hash::Hasher>(block: &Block, state: &mut H) {
        use std::hash::Hash;
        std::mem::discriminant(block).hash(state);
        match block {
            Block::Heading(n, t) => {
                n.hash(state);
                t.hash(state);
            }
            Block::Bullet(t) | Block::Quote(t) | Block::Code(t) | Block::Para(t) => {
                t.hash(state);
            }
            Block::Numbered(n, t) => {
                n.hash(state);
                t.hash(state);
            }
            Block::Task(done, t) => {
                done.hash(state);
                t.hash(state);
            }
            Block::Hr => {}
            Block::Image { alt, src } => {
                alt.hash(state);
                src.hash(state);
            }
            Block::Table {
                headers,
                rows,
                aligns,
            } => {
                headers.hash(state);
                rows.hash(state);
                for align in aligns {
                    (*align as u8).hash(state);
                }
            }
            Block::Math { text, latex } => {
                text.hash(state);
                latex.hash(state);
            }
        }
    }

    /// Cache key for the live preview: format, stylesheet, sheet contents,
    /// and layout width. Anything the preview shows is covered, so a clean
    /// key means the cached galleys are still valid.
    fn preview_cache_key(fmt: ExportFormat, css: &str, docs: &[PreviewDoc], width: f32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut state = std::collections::hash_map::DefaultHasher::new();
        fmt.hash(&mut state);
        css.hash(&mut state);
        for doc in docs {
            doc.title.hash(&mut state);
            for block in &doc.blocks {
                Self::hash_preview_block(block, &mut state);
            }
        }
        width.to_bits().hash(&mut state);
        state.finish()
    }

    /// Live document model for the preview window, built from the current
    /// selection every frame (cheap); layout is cached by content hash.
    fn live_preview_docs(&self, targets: &[usize]) -> Vec<PreviewDoc> {
        targets
            .iter()
            .filter_map(|i| self.sheets.get(*i))
            .map(|s| PreviewDoc {
                title: Self::inferred_title(&s.content),
                blocks: self.export_blocks_quoted(&s.content),
            })
            .collect()
    }

    /// Write finished export bytes to a temp file (kept for the preview and
    /// share flows on native), returning its path. Browser build: no temp
    /// files exist, so sharing goes straight to a download (see below).
    fn write_temp_export(&self, bytes: &[u8], filename: &str) -> Option<PathBuf> {
        // Browser build: no temp files exist, so sharing goes straight to a
        // download (see below).
        if cfg!(target_arch = "wasm32") {
            let _ = (bytes, filename);
            return None;
        }
        let path = std::env::temp_dir().join(filename);
        std::fs::write(&path, bytes).ok()?;
        Some(path)
    }

    /// Open a file with the operating system's default application.
    fn open_with_default_app(path: &std::path::Path) -> std::io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(target_os = "linux")]
        {
            std::process::Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(target_os = "windows")]
        {
            // Explorer opens the path with its default app without going
            // through cmd.exe, so characters like `&` in a title can never
            // be parsed as another command.
            std::process::Command::new("explorer.exe")
                .arg(path)
                .spawn()
                .map(|_| ())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = path;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "opening files is not supported on this platform",
            ))
        }
    }

    /// Share the current export: build it, write it to a temp file, and hand
    /// it to the operating system to open with the default app. Browser
    /// build: no OS handoff exists, so the export downloads instead.
    fn share_export(&mut self, fmt: ExportFormat) {
        self.start_document_export(fmt, true);
    }

    /// Hand finished bytes to the OS (or download them in the browser).
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn finish_share_export(&mut self, bytes: &[u8], filename: &str, warnings: &[String]) {
        #[cfg(target_arch = "wasm32")]
        {
            if crate::web::download(
                filename,
                bytes,
                crate::web::mime_for_ext(
                    std::path::Path::new(filename)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or(""),
                ),
            ) {
                self.status = format!("Downloaded {filename}");
                Self::append_warnings(&mut self.status, warnings);
            } else {
                self.status = "Could not share: the browser blocked the download".to_string();
            }
            self.show_export_popover = false;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.write_temp_export(bytes, filename) {
                Some(path) => match Self::open_with_default_app(&path) {
                    Ok(()) => {
                        self.status = format!("Shared {filename}");
                        Self::append_warnings(&mut self.status, warnings);
                    }
                    Err(e) => self.status = format!("Could not share: {e}"),
                },
                None => self.status = "Could not prepare the export for sharing".to_string(),
            }
        }
        self.show_export_popover = false;
    }

    /// Page size in points plus [top, right, bottom, left] margins for the
    /// rendered export preview. Falls back to each paged format's real
    /// default (PDF: A4/56pt; Word: Letter/1in) so the estimate matches the
    /// export when the stylesheet sets no `@page`.
    fn preview_page_geometry(theme: &ExportTheme, fmt: ExportFormat) -> ((f32, f32), [f32; 4]) {
        let (w, h) = theme
            .page
            .as_ref()
            .and_then(|p| p.size)
            .unwrap_or(match fmt {
                ExportFormat::Docx => (612.0, 792.0),
                _ => (595.0, 842.0),
            });
        let fallback = match fmt {
            ExportFormat::Docx => 72.0,
            _ => Self::PDF_MARGIN,
        };
        let m = [
            theme.page_margin(0).unwrap_or(fallback),
            theme.page_margin(1).unwrap_or(fallback),
            theme.page_margin(2).unwrap_or(fallback),
            theme.page_margin(3).unwrap_or(fallback),
        ];
        ((w, h), m)
    }

    /// Assign each block a page: a block moves to a fresh page when it sets
    /// `break_before`, follows a `break_after`, or no longer fits in the
    /// remaining space. Oversized blocks still take their own page.
    /// Returns the page index per block. Pure, so unit tests cover it.
    fn paginate(heights: &[f32], gaps: &[f32], force_break: &[bool], usable_h: f32) -> Vec<usize> {
        let mut pages = Vec::with_capacity(heights.len());
        let mut page = 0;
        let mut used = 0.0;
        let mut fresh = true;
        for (i, h) in heights.iter().enumerate() {
            let forced = *force_break.get(i).unwrap_or(&false);
            if (forced || used + h > usable_h) && !fresh {
                page += 1;
                used = 0.0;
            }
            pages.push(page);
            used += h + gaps.get(i).copied().unwrap_or(0.0);
            fresh = false;
        }
        pages
    }

    /// Ink for the preview paper. The HTML export defaults to near-black on
    /// a white page, and user styles target light backgrounds, so paper is
    /// always white and unset colors fall back to ink.
    const PREVIEW_INK: (u8, u8, u8) = (34, 34, 34);
    const PREVIEW_PAPER: Color32 = Color32::WHITE;

    fn preview_ink(el: &ElStyle) -> Color32 {
        el.color
            .map(|(r, g, b)| Color32::from_rgb(r, g, b))
            .unwrap_or_else(|| {
                let (r, g, b) = Self::PREVIEW_INK;
                Color32::from_rgb(r, g, b)
            })
    }

    /// Build the laid-out job for one text block. `width` is the exact wrap
    /// width the block will render at, so measuring this job gives the
    /// rendered height by construction.
    /// Build the laid-out job for one text block. `width` is the exact wrap
    /// width the block will render at, so measuring this job gives the
    /// rendered height by construction. Inline styling mirrors the target
    /// format: Html underlines links in the link color, Docx colors them
    /// (appending the URL, as the export does) without underlining, and
    /// Pdf flattens links and inline code to the element style.
    #[allow(clippy::too_many_arguments)]
    fn preview_text_job(
        spans: &[Span],
        el: &ElStyle,
        link_color: Option<(u8, u8, u8)>,
        width: f32,
        scale: f32,
        indent_first: f32,
        fmt: ExportFormat,
        body_font: &egui::FontFamily,
    ) -> egui::text::LayoutJob {
        let size = (el.size_pt * scale).max(4.0);
        let lh = el.line_height.unwrap_or(1.35);
        let link = link_color.unwrap_or((0, 102, 204));
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width.max(10.0);
        job.halign = match el.align {
            ExportAlign::Left => egui::Align::LEFT,
            ExportAlign::Center => egui::Align::Center,
            ExportAlign::Right => egui::Align::RIGHT,
            ExportAlign::Justify => egui::Align::LEFT,
        };
        job.justify = el.align == ExportAlign::Justify;
        let mut first = true;
        for s in spans {
            // The PDF export flattens inline runs to plain element text.
            let mono = s.code && fmt != ExportFormat::Pdf;
            let (text, color, underline) = match (s.href.as_deref(), fmt) {
                (Some(url), ExportFormat::Docx) => (
                    format!("{} ({})", s.text, url),
                    link_color.or(el.color).map_or_else(
                        || Self::preview_ink(el),
                        |(r, g, b)| Color32::from_rgb(r, g, b),
                    ),
                    egui::Stroke::NONE,
                ),
                (Some(_), ExportFormat::Html) => (
                    s.text.clone(),
                    Color32::from_rgb(link.0, link.1, link.2),
                    egui::Stroke::new(1.0, Color32::from_rgb(link.0, link.1, link.2)),
                ),
                _ => (s.text.clone(), Self::preview_ink(el), egui::Stroke::NONE),
            };
            let format = egui::text::TextFormat {
                font_id: egui::FontId::new(
                    size,
                    if mono {
                        egui::FontFamily::Monospace
                    } else {
                        body_font.clone()
                    },
                ),
                line_height: Some(size * lh),
                color,
                italics: s.italic || (el.italic && !mono),
                underline,
                ..Default::default()
            };
            // Bold has no egui font: headings already differ by size and
            // color, matching the app's editor preview. The first section's
            // offset doubles as the CSS first-line indent.
            job.append(&text, if first { indent_first } else { 0.0 }, format);
            first = false;
        }
        if job.text.is_empty() {
            // A blank line still occupies a row (the PDF export counts one
            // line for empty pushes such as sheet separators).
            let format = egui::text::TextFormat {
                font_id: egui::FontId::new(size, body_font.clone()),
                line_height: Some(size * lh),
                color: Self::preview_ink(el),
                ..Default::default()
            };
            job.append(" ", 0.0, format);
        }
        job
    }

    /// Gap after a block, mirroring the PDF export's default rhythm so the
    /// estimate and the export agree on unstyled documents.
    fn preview_gap(el: &ElStyle) -> f32 {
        el.space_after_pt.unwrap_or(el.size_pt * 0.45)
    }

    /// Zoom factor so a page fills the preview width, like a viewer's
    /// fit-width zoom. Unbounded by content (egui text stays crisp at any
    /// size); capped to avoid absurd window sizes, floored by the window's
    /// own minimum size in practice.
    fn preview_page_scale(avail: f32, page_w: f32) -> f32 {
        (avail / page_w.max(1.0)).min(4.0)
    }

    /// Display size for a preview image in preview units. Paged exports
    /// print pixels at 96dpi (0.75pt each), scaled to the preview; Html
    /// shows them 1:1. Either way images never upscale past the content.
    fn preview_image_size(
        w_px: u32,
        h_px: u32,
        content_w: f32,
        scale: f32,
        fmt: ExportFormat,
    ) -> (f32, f32) {
        let (mut w, mut h) = (w_px as f32, h_px as f32);
        if fmt != ExportFormat::Html {
            w *= 0.75 * scale;
            h *= 0.75 * scale;
        }
        if w > content_w {
            h *= content_w / w;
            w = content_w;
        }
        (w.max(1.0), h.max(1.0))
    }

    /// Cached texture for an export-preview image, keyed by source so each
    /// file uploads to the GPU once. Missing/unreadable images are `None`
    /// (the preview shows their alt text, like the exports do).
    /// Shell-first: this never blocks. Cache hits return immediately;
    /// anything else queues a background decode (after the shell has
    /// painted) and returns a placeholder until `poll_present_images`
    /// uploads the finished texture. Exports still read full-res bytes via
    /// `resolve_image_bytes`, so output quality is unaffected.
    fn export_preview_texture(
        &mut self,
        ctx: &egui::Context,
        src: &str,
    ) -> Option<egui::TextureHandle> {
        let key = format!("ariadne-export-src:{src}");
        if let Some(handle) = self.image_textures.get(&key) {
            return Some(handle.clone());
        }
        if self.present_image_failed.contains(src) {
            return None;
        }
        if self.present_image_pending.contains(src) {
            // Decode in flight: keep painting until the upload lands.
            ctx.request_repaint();
            return None;
        }
        if !self.present_shell_ready() {
            // Shell not up yet: placeholder this frame, queue after paint.
            ctx.request_repaint();
            return None;
        }
        self.queue_present_image(ctx, src);
        ctx.request_repaint();
        None
    }

    /// Whether the presenter shell has painted and images may be queued.
    /// True outside presenter mode so the editor/export preview keeps its
    /// old immediate-queue behavior.
    fn present_shell_ready(&self) -> bool {
        if !self.present_window_open {
            return true;
        }
        self.present_open_ticks >= 2
    }

    /// Start the background presenter-image worker once per run.
    /// Browser build: never started (decodes run inline in `queue_present_image`).
    #[cfg(not(target_arch = "wasm32"))]
    fn kick_present_image_worker(&mut self) {
        if self.present_image_tx.is_some() {
            return;
        }
        let (job_tx, job_rx) = std::sync::mpsc::channel::<PresentImageJob>();
        let (res_tx, res_rx) = std::sync::mpsc::channel::<PresentDecodedImage>();
        self.present_image_tx = Some(job_tx);
        self.present_image_rx = Some(res_rx);
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let bytes = Self::resolve_image_bytes_uncached(
                    &job.attached,
                    job.icloud_dir.as_deref(),
                    &job.src,
                )
                .map(|(b, _)| b);
                let image = bytes
                    .and_then(|b| image::load_from_memory(&b).ok())
                    .map(|img| {
                        let img = if img.width().max(img.height()) > 1600 {
                            img.thumbnail(1600, 1600)
                        } else {
                            img
                        };
                        let rgba = img.to_rgba8();
                        let (w, h) = (rgba.width(), rgba.height());
                        (w, h, rgba.into_raw())
                    });
                if res_tx
                    .send(PresentDecodedImage {
                        src: job.src,
                        image,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    /// Queue one `src` for background decode (deduplicated). No-ops when
    /// already cached, pending, or failed.
    /// Browser build: threads don't exist on wasm, so decode inline and
    /// upload the texture immediately (each `src` still decodes only once).
    fn queue_present_image(&mut self, _ctx: &egui::Context, src: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let key = format!("ariadne-export-src:{src}");
            if self.image_textures.contains_key(&key) || self.present_image_failed.contains(src) {
                return;
            }
            let bytes = Self::resolve_image_bytes_uncached(
                &self.attached_images,
                self.icloud_dir.as_deref(),
                src,
            )
            .map(|(b, _)| b);
            let image = bytes
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|img| {
                    let img = if img.width().max(img.height()) > 1600 {
                        img.thumbnail(1600, 1600)
                    } else {
                        img
                    };
                    let rgba = img.to_rgba8();
                    let (w, h) = (rgba.width(), rgba.height());
                    (w, h, rgba.into_raw())
                });
            match image {
                Some((w, h, pixels)) if w > 0 && h > 0 => {
                    let handle = _ctx.load_texture(
                        key.clone(),
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        egui::TextureOptions::LINEAR,
                    );
                    self.image_textures.insert(key, handle);
                }
                _ => {
                    self.present_image_failed.insert(src.to_string());
                }
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self
                .image_textures
                .contains_key(&format!("ariadne-export-src:{src}"))
                || self.present_image_pending.contains(src)
                || self.present_image_failed.contains(src)
            {
                return;
            }
            self.kick_present_image_worker();
            let Some(tx) = &self.present_image_tx else {
                return;
            };
            let job = PresentImageJob {
                src: src.to_string(),
                attached: self.attached_images.clone(),
                icloud_dir: self.icloud_dir.clone(),
            };
            if tx.send(job).is_ok() {
                self.present_image_pending.insert(src.to_string());
            }
        }
    }

    /// Upload finished background decodes (a few per frame so big uploads
    /// never jank one frame). Call once per `update`.
    fn poll_present_images(&mut self, ctx: &egui::Context) {
        // Drain completed decodes without blocking; cap uploads per frame.
        let mut uploads = 0;
        loop {
            if uploads >= 4 {
                ctx.request_repaint();
                break;
            }
            let done = match &self.present_image_rx {
                Some(rx) => rx.try_recv().ok(),
                None => None,
            };
            let Some(res) = done else { break };
            self.present_image_pending.remove(&res.src);
            match res.image {
                Some((w, h, pixels)) if w > 0 && h > 0 => {
                    let key = format!("ariadne-export-src:{}", res.src);
                    let handle = ctx.load_texture(
                        key.clone(),
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        egui::TextureOptions::LINEAR,
                    );
                    self.image_textures.insert(key, handle);
                    uploads += 1;
                }
                _ => {
                    self.present_image_failed.insert(res.src);
                }
            }
        }
        if !self.present_image_pending.is_empty() {
            ctx.request_repaint();
        }
        // Keep the now-unused per-frame counter moving for any external
        // readers; uploads are capped above instead of decodes.
        self.image_decodes_this_frame = uploads;
    }

    /// Image sources for one slide, capped like the renderers (first 4).
    fn present_slide_image_srcs(slide: &Slide) -> Vec<String> {
        slide
            .visual
            .iter()
            .filter_map(|b| match b {
                Block::Image { src, .. } => Some(src.clone()),
                _ => None,
            })
            .take(4)
            .collect()
    }

    /// Whether the current slide's images are already uploaded (or proven
    /// missing, which renders as an instant placeholder). Used to keep the
    /// filmstrip on cheap summary cards until the audience slide is ready,
    /// so minis never queue ahead of the first audience paint. Never blocks:
    /// unqueued `src`s simply read as not-ready.
    fn present_current_images_ready(&self, slides: &[Slide], index: usize) -> bool {
        let Some(slide) = slides.get(index.min(slides.len().saturating_sub(1))) else {
            return true;
        };
        Self::present_slide_image_srcs(slide).iter().all(|src| {
            self.image_textures
                .contains_key(&format!("ariadne-export-src:{src}"))
                || self.present_image_failed.contains(src)
        })
    }

    /// Queue the current audience slide first, before the console filmstrip
    /// gets to queue. Call at the top of the presenter console so
    /// `show_present_windows` (which runs later in the same frame) wins the
    /// worker queue. Never decodes: just orders the background jobs.
    fn warm_present_current_images(&mut self, ctx: &egui::Context) {
        if !self.present_window_open {
            return;
        }
        if !self.present_shell_ready() {
            ctx.request_repaint();
            return;
        }
        let slides = self.present_slides_cached();
        if slides.is_empty() {
            return;
        }
        let idx = self.present_index.min(slides.len() - 1);
        for src in Self::present_slide_image_srcs(&slides[idx]) {
            self.queue_present_image(ctx, &src);
        }
        if !self.present_image_pending.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Render the staged export as styled pages: one continuous paper card
    /// for Html, one card per estimated page for Pdf/Docx with the `@page`
    /// size and margins. Measurement and rendering share the same laid-out
    /// galleys, so the breaks fall where the preview content does.
    /// Lay out every preview item (phase 2 of the rendered preview),
    /// caching galleys and sizes. Only rerun when the cache key changes;
    /// text/summary entries are preserved (they rebuild separately).
    fn measure_preview_items(
        &mut self,
        ctx: &egui::Context,
        items: &[PreviewItem],
        content_w: f32,
        scale: f32,
        fmt: ExportFormat,
    ) {
        let mut cache = PreviewCache::default();
        cache.text = self.preview_cache.text.clone();
        cache.text_key = self.preview_cache.text_key;
        cache.summary = self.preview_cache.summary.clone();
        for item in items {
            match item {
                PreviewItem::Text {
                    job,
                    gap_after,
                    break_before,
                    code_pad,
                    ..
                } => {
                    let g = ctx.fonts_mut(|f| f.layout_job(job.clone()));
                    cache.heights.push(g.size().y + 2.0 * code_pad);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(Some(g));
                    cache.img_sizes.push(None);
                }
                PreviewItem::Rule {
                    gap_after,
                    break_before,
                } => {
                    cache.heights.push(8.0 * scale + 1.0);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(None);
                    cache.img_sizes.push(None);
                }
                PreviewItem::Image {
                    src,
                    gap_after,
                    break_before,
                    pad_top,
                    ..
                } => {
                    let dims = self
                        .resolve_image_bytes(src)
                        .and_then(|(bytes, _)| Self::image_dimensions(&bytes))
                        .map(|(w, h)| Self::preview_image_size(w, h, content_w, scale, fmt));
                    cache
                        .heights
                        .push(dims.map(|(_, h)| h).unwrap_or(18.0) + pad_top);
                    cache.gaps.push(*gap_after);
                    cache.forced.push(*break_before);
                    cache.galleys.push(None);
                    cache.img_sizes.push(dims);
                }
            }
        }

        self.preview_cache = cache;
    }

    fn show_rendered_preview(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        fmt: ExportFormat,
        docs: &[PreviewDoc],
        css: &str,
    ) {
        let theme = ExportTheme::from_css(css);
        let paged = matches!(fmt, ExportFormat::Pdf | ExportFormat::Docx);
        let avail = ui.available_width().max(120.0);
        // Geometry: paged formats zoom the whole page to fill the preview
        // width (viewer-style fit-width); Html reflows its card to fill it.
        let (scale, content_w, page) = if paged {
            let ((pw, ph), m) = Self::preview_page_geometry(&theme, fmt);
            let s = Self::preview_page_scale(avail, pw);
            let cw = ((pw - m[1] - m[3]) * s).max(50.0);
            (s, cw, Some(((pw, ph), m)))
        } else {
            let card = avail;
            (1.0, (card - 64.0).max(50.0), None)
        };
        // Phase 1: build every item (no UI yet).
        let mut items: Vec<PreviewItem> = Vec::new();
        let mut pending_break = false;
        for (k, doc) in docs.iter().enumerate() {
            if k > 0 {
                // Sheet separators mirror each export: a rule for Html,
                // blank/"---"/blank body lines for Pdf, one "---" for Docx.
                if fmt == ExportFormat::Html {
                    items.push(PreviewItem::Rule {
                        gap_after: Self::preview_gap(&theme.body) * scale + 12.0 * scale,
                        break_before: theme.body.break_before || pending_break,
                    });
                    pending_break = false;
                } else {
                    if fmt == ExportFormat::Pdf {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            "",
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    self.push_preview_body(
                        ctx,
                        &mut items,
                        "---",
                        &theme,
                        content_w,
                        scale,
                        &mut pending_break,
                        fmt,
                    );
                    if fmt == ExportFormat::Pdf {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            "",
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                }
            }
            self.push_preview_text(
                ctx,
                &mut items,
                Self::parse_spans(&doc.title),
                &theme.title,
                theme.link_color,
                content_w,
                scale,
                false,
                0.0,
                &mut pending_break,
                fmt,
            );
            for b in &doc.blocks {
                match b {
                    Block::Heading(n, t) => {
                        let el = if *n <= 1 {
                            &theme.h1
                        } else if *n == 2 {
                            &theme.h2
                        } else {
                            &theme.h3
                        };
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            el,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Bullet(t) => {
                        let mut spans = vec![Span {
                            text: "\u{2022}  ".to_string(),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Numbered(n, t) => {
                        let mut spans = vec![Span {
                            text: format!("{n}.  "),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Task(done, t) => {
                        let mark = if *done { "\u{2611}" } else { "\u{2610}" };
                        let mut spans = vec![Span {
                            text: format!("{mark}  "),
                            bold: false,
                            italic: false,
                            code: false,
                            href: None,
                        }];
                        spans.extend(Self::parse_spans(t));
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            spans,
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Quote(t) => {
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            &theme.quote,
                            theme.link_color,
                            content_w,
                            scale,
                            true,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Code(c) => {
                        if fmt == ExportFormat::Html {
                            let spans = vec![Span {
                                text: c.clone(),
                                bold: false,
                                italic: false,
                                code: true,
                                href: None,
                            }];
                            self.push_preview_text(
                                ctx,
                                &mut items,
                                spans,
                                &theme.code,
                                theme.link_color,
                                content_w,
                                scale,
                                false,
                                theme.code.size_pt * scale,
                                &mut pending_break,
                                fmt,
                            );
                        } else {
                            // The paged exports lay out one paragraph per
                            // source line, with no frame.
                            for line in c.lines() {
                                let spans = vec![Span {
                                    text: line.to_string(),
                                    bold: false,
                                    italic: false,
                                    code: true,
                                    href: None,
                                }];
                                self.push_preview_text(
                                    ctx,
                                    &mut items,
                                    spans,
                                    &theme.code,
                                    theme.link_color,
                                    content_w,
                                    scale,
                                    false,
                                    0.0,
                                    &mut pending_break,
                                    fmt,
                                );
                            }
                        }
                    }
                    Block::Table {
                        headers,
                        rows,
                        aligns,
                    } => {
                        for line in Self::table_text_rows(headers, rows, aligns) {
                            let spans = vec![Span {
                                text: line,
                                bold: false,
                                italic: false,
                                code: true,
                                href: None,
                            }];
                            self.push_preview_text(
                                ctx,
                                &mut items,
                                spans,
                                &theme.code,
                                theme.link_color,
                                content_w,
                                scale,
                                false,
                                0.0,
                                &mut pending_break,
                                fmt,
                            );
                        }
                    }
                    Block::Math { text, .. } => {
                        self.push_preview_body(
                            ctx,
                            &mut items,
                            text,
                            &theme,
                            content_w,
                            scale,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Hr => {
                        if fmt == ExportFormat::Html {
                            items.push(PreviewItem::Rule {
                                gap_after: Self::preview_gap(&theme.body) * scale,
                                break_before: theme.body.break_before || pending_break,
                            });
                            pending_break = false;
                        } else {
                            // Paged exports print a literal "---" paragraph.
                            self.push_preview_body(
                                ctx,
                                &mut items,
                                "---",
                                &theme,
                                content_w,
                                scale,
                                &mut pending_break,
                                fmt,
                            );
                        }
                    }
                    Block::Para(t) => {
                        self.push_preview_text(
                            ctx,
                            &mut items,
                            Self::parse_spans(t),
                            &theme.body,
                            theme.link_color,
                            content_w,
                            scale,
                            false,
                            0.0,
                            &mut pending_break,
                            fmt,
                        );
                    }
                    Block::Image { alt, src } => {
                        items.push(PreviewItem::Image {
                            src: src.clone(),
                            alt: alt.clone(),
                            gap_after: Self::preview_gap(&theme.body) * scale,
                            break_before: theme.body.break_before || pending_break,
                            // The PDF export pads images by 6pt from above.
                            pad_top: if fmt == ExportFormat::Pdf {
                                6.0 * scale
                            } else {
                                0.0
                            },
                        });
                        pending_break = false;
                    }
                }
                // A trailing `break-after` forces the next block on, which the
                // paginator reads as a break-before.
                if let Some(last) = items.last() {
                    let after = match last {
                        PreviewItem::Text {
                            job: _,
                            indent_left: _,
                            gap_after: _,
                            break_before: _,
                            quote: _,
                            code_pad: _,
                            break_after,
                        } => *break_after,
                        _ => false,
                    };
                    if after {
                        pending_break = true;
                    }
                }
            }
        }
        // Phase 2: measure, cached by content hash. Font shaping is the
        // expensive part; the jobs above rebuild cheaply, and the cached
        // galleys are reused verbatim by phase 3.
        let key = Self::preview_cache_key(fmt, css, docs, content_w);
        if self.preview_cache.key != Some(key) {
            self.measure_preview_items(ctx, &items, content_w, scale, fmt);
            self.preview_cache.key = Some(key);
        }
        let galleys = self.preview_cache.galleys.clone();
        let heights = self.preview_cache.heights.clone();
        let gaps = self.preview_cache.gaps.clone();
        let forced = self.preview_cache.forced.clone();
        let img_sizes = self.preview_cache.img_sizes.clone();
        // Phase 3: render. Paged formats flow items into page cards; Html
        // renders one continuous paper card.
        ui.spacing_mut().item_spacing.y = 0.0;
        if !paged {
            let card_w = content_w + 64.0;
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(6.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Force the full card width even when lines are short.
                    ui.set_min_width(card_w);
                    ui.add_space(32.0);
                    self.show_preview_items(
                        ctx,
                        ui,
                        &items,
                        &galleys,
                        &img_sizes,
                        content_w,
                        32.0,
                        scale,
                        0,
                        items.len(),
                    );
                    ui.add_space(32.0);
                });
            return;
        }
        let ((pw, _ph), m) = page.unwrap();
        let page_w = pw * scale;
        let usable_h = ((_ph - m[0] - m[2]) * scale).max(40.0);
        if items.is_empty() {
            ui.label(
                RichText::new("Page 1 of 1 — estimated")
                    .small()
                    .color(self.theme.text_dim()),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.set_min_width(page_w);
                    ui.add_space(m[0] * scale);
                    ui.add_space(usable_h.min(120.0));
                    ui.add_space(m[2] * scale);
                });
            return;
        }
        let pages = Self::paginate(&heights, &gaps, &forced, usable_h);
        let page_count = pages.iter().max().map(|p| p + 1).unwrap_or(1);
        let mut start = 0;
        for pg in 0..page_count {
            let end = pages
                .iter()
                .enumerate()
                .skip(start)
                .take_while(|(_, p)| **p == pg)
                .map(|(i, _)| i + 1)
                .last()
                .unwrap_or(start);
            if end <= start {
                break;
            }
            ui.label(
                RichText::new(format!("Page {} of {page_count} — estimated", pg + 1))
                    .small()
                    .color(self.theme.text_dim()),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Self::PREVIEW_PAPER)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_min_width(page_w);
                    ui.add_space(m[0] * scale);
                    self.show_preview_items(
                        ctx,
                        ui,
                        &items,
                        &galleys,
                        &img_sizes,
                        content_w,
                        m[3] * scale,
                        scale,
                        start,
                        end,
                    );
                    ui.add_space(m[2] * scale);
                });
            ui.add_space(16.0);
            start = end;
        }
    }

    /// Append one body-text block (separators, rules-as-text) for the
    /// rendered preview.
    #[allow(clippy::too_many_arguments)]
    fn push_preview_body(
        &mut self,
        ctx: &egui::Context,
        items: &mut Vec<PreviewItem>,
        text: &str,
        theme: &ExportTheme,
        content_w: f32,
        scale: f32,
        pending_break: &mut bool,
        fmt: ExportFormat,
    ) {
        self.push_preview_text(
            ctx,
            items,
            Self::parse_spans(text),
            &theme.body,
            theme.link_color,
            content_w,
            scale,
            false,
            0.0,
            pending_break,
            fmt,
        );
    }

    /// Append one laid-out text block for the rendered preview, folding the
    /// block's side margins (plus quote gutter / code padding for Html)
    /// into the job width so measuring matches rendering. A pending
    /// `break-after` from the previous block becomes this block's
    /// `break_before`. Quote bars and `pre` padding are Html chrome: the
    /// paged exports render plain paragraphs instead.
    #[allow(clippy::too_many_arguments)]
    fn push_preview_text(
        &mut self,
        ctx: &egui::Context,
        items: &mut Vec<PreviewItem>,
        spans: Vec<Span>,
        el: &ElStyle,
        link_color: Option<(u8, u8, u8)>,
        content_w: f32,
        scale: f32,
        quote: bool,
        code_pad: f32,
        pending_break: &mut bool,
        fmt: ExportFormat,
    ) {
        let chrome = fmt == ExportFormat::Html;
        let gutter = if quote && chrome { 9.0 * scale } else { 0.0 } + 2.0 * code_pad;
        let ml = el.margin_left.unwrap_or(0.0) * scale;
        let mr = el.margin_right.unwrap_or(0.0) * scale;
        let w = (content_w - ml - mr - gutter).max(10.0);
        let body_font = self.preview_font(ctx, el);
        let job = Self::preview_text_job(
            &spans,
            el,
            link_color,
            w,
            scale,
            el.text_indent.unwrap_or(0.0).max(0.0) * scale,
            fmt,
            &body_font,
        );
        items.push(PreviewItem::Text {
            job,
            indent_left: ml + if quote && chrome { 9.0 * scale } else { 0.0 } + code_pad,
            gap_after: Self::preview_gap(el) * scale,
            break_before: el.break_before || *pending_break,
            quote: quote && chrome,
            code_pad,
            break_after: el.break_after,
        });
        *pending_break = false;
    }

    /// Paint origin x for a preview galley inside its full-width rect.
    /// egui centers laid-out rows on x = 0 (see
    /// `preview_centered_rows_center_on_origin`), so Center starts half
    /// a width in and Right a full width in; Left starts at the rect.
    fn preview_text_origin(rect_x: f32, width: f32, align: egui::Align) -> f32 {
        match align {
            egui::Align::LEFT => rect_x,
            egui::Align::Center => rect_x + width / 2.0,
            egui::Align::RIGHT => rect_x + width,
        }
    }

    /// Paint one laid-out preview galley across its full job width so the
    /// job's halign takes effect. A shrink-wrapped `Label` would defeat
    /// centering (the galley is only as wide as its rows); allocating the
    /// wrap width and offsetting the origin by alignment renders
    /// left/center/right where the stylesheet puts them.
    fn paint_preview_galley(ui: &mut egui::Ui, galley: &std::sync::Arc<egui::Galley>) {
        let width = galley.job.wrap.max_width.max(1.0);
        let h = galley.size().y.max(1.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), egui::Sense::hover());
        let x = Self::preview_text_origin(rect.min.x, width, galley.job.halign);
        ui.painter().galley(
            egui::Pos2::new(x, rect.min.y),
            galley.clone(),
            Color32::GRAY,
        );
    }

    /// Render a slice of laid-out preview items (one page, or the whole
    /// continuous card), with code backgrounds, quote bars, and images.
    #[allow(clippy::too_many_arguments)]
    fn show_preview_items(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        items: &[PreviewItem],
        galleys: &[Option<std::sync::Arc<egui::Galley>>],
        img_sizes: &[Option<(f32, f32)>],
        content_w: f32,
        base_indent: f32,
        scale: f32,
        start: usize,
        end: usize,
    ) {
        for (i, item) in items.iter().enumerate().take(end).skip(start) {
            match item {
                PreviewItem::Text {
                    job,
                    indent_left,
                    gap_after,
                    quote,
                    code_pad,
                    ..
                } => {
                    let Some(g) = galleys.get(i).and_then(|g| g.clone()) else {
                        continue;
                    };
                    let indent = base_indent + indent_left;
                    if *quote {
                        let bar_w = (3.0 * scale).max(1.0);
                        let gap_w = 6.0 * scale;
                        ui.horizontal(|ui| {
                            ui.add_space((indent - bar_w - gap_w).max(0.0));
                            let h = g.size().y;
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(bar_w, h), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(rect, 0.0, Color32::from_rgb(200, 200, 200));
                            ui.add_space(gap_w);
                            Self::paint_preview_galley(ui, &g);
                        });
                    } else if *code_pad > 0.0 {
                        ui.horizontal(|ui| {
                            ui.add_space(indent);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(244, 244, 244))
                                .inner_margin(egui::Margin::same(code_pad.clamp(0.0, 100.0) as i8))
                                .show(ui, |ui| {
                                    Self::paint_preview_galley(ui, &g);
                                });
                        });
                    } else {
                        // Centered/right-aligned blocks: the text layout
                        // centers rows on x=0 (right ends at 0), so shift the
                        // label so the block sits centered (or right) within
                        // the wrap width it was laid out for.
                        let shift = match job.halign {
                            egui::Align::Center => {
                                ((job.wrap.max_width - g.size().x) / 2.0).max(0.0)
                            }
                            egui::Align::RIGHT => (job.wrap.max_width - g.size().x).max(0.0),
                            _ => 0.0,
                        };
                        ui.horizontal(|ui| {
                            ui.add_space(indent + shift);
                            ui.add(egui::Label::new(g));
                        });
                    }
                    ui.add_space(*gap_after);
                }
                PreviewItem::Rule { gap_after, .. } => {
                    ui.horizontal(|ui| {
                        ui.add_space(base_indent);
                        ui.add_space(4.0 * scale);
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(content_w.max(10.0), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().line_segment(
                            [rect.left_top(), rect.right_top()],
                            egui::Stroke::new(1.0, Color32::from_rgb(180, 180, 180)),
                        );
                        ui.add_space(4.0 * scale);
                    });
                    ui.add_space(*gap_after);
                }
                PreviewItem::Image {
                    src,
                    alt,
                    gap_after,
                    pad_top,
                    ..
                } => {
                    ui.add_space(*pad_top);
                    let dims = img_sizes.get(i).copied().flatten();
                    let texture = self.export_preview_texture(ctx, src);
                    match (texture, dims) {
                        (Some(handle), Some((dw, dh))) => {
                            ui.horizontal(|ui| {
                                ui.add_space(base_indent);
                                ui.add(
                                    egui::Image::new(&handle).fit_to_exact_size(Vec2::new(dw, dh)),
                                );
                            });
                        }
                        _ => {
                            ui.horizontal(|ui| {
                                ui.add_space(base_indent);
                                ui.label(
                                    RichText::new(format!(
                                        "[image: {}]",
                                        if alt.is_empty() { "untitled" } else { alt }
                                    ))
                                    .italics()
                                    .color(Color32::from_rgb(120, 120, 120)),
                                );
                            });
                        }
                    }
                    ui.add_space(*gap_after);
                }
            }
        }
    }
    /// Opened from the export popover; `None` means closed.
    fn show_style_editor(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.style_editor.take() else {
            return;
        };
        let mut save = false;
        let mut cancelled = false;
        let mut open = true;
        egui::Window::new(if ed.is_new { "New style" } else { "Edit style" })
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(480.0, 420.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    if ed.is_new {
                        ui.text_edit_singleline(&mut ed.name)
                            .on_hover_text("Saved as <name>.css");
                    } else {
                        ui.label(RichText::new(&ed.name).strong());
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut ed.content)
                        .code_editor()
                        .desired_rows(18)
                        .desired_width(f32::INFINITY)
                        .hint_text("CSS rules…"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancelled = true;
                    }
                });
            });
        if save {
            if self.save_style_from_editor(&ed.name, &ed.content, ed.is_new) {
                // Saved (and applied): close the dialog.
            } else {
                // Keep the dialog open so nothing is lost.
                self.style_editor = Some(ed);
            }
        } else if !cancelled && open {
            self.style_editor = Some(ed);
        }
        // Otherwise the dialog was cancelled or closed: drop the draft.
    }

    /// Two-finger trackpad swipe to step the sidebars. Swipe right opens
    /// them sheets-first; swipe left closes library-first so sheets stay
    /// longest. Horizontal scroll deltas are otherwise unused (every
    /// ScrollArea is vertical-only), so a deliberate sideways flick is
    /// unambiguous — but it must be a real flick, not scroll jitter.
    fn handle_sidebar_swipe(&mut self, ctx: &egui::Context) {
        // Shift+wheel is a deliberate horizontal scroll (wheel notches are
        // scaled by the scroll-speed setting), not a two-finger swipe.
        if ctx.input(|i| i.modifiers.shift) {
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return;
        }
        let (dx, dy) = ctx.input(|i| (i.smooth_scroll_delta.x, i.smooth_scroll_delta.y));
        let now = ctx.input(|i| i.time);
        match self.swipe_step(dx, dy, now) {
            d if d > 0 => {
                if !self.sheets_visible {
                    self.sheets_visible = true;
                } else if !self.library_visible {
                    self.library_visible = true;
                } else {
                    return;
                }
                self.save_library();
            }
            d if d < 0 => {
                if self.library_visible {
                    self.library_visible = false;
                } else if self.sheets_visible {
                    self.sheets_visible = false;
                } else {
                    return;
                }
                self.save_library();
            }
            _ => {}
        }
    }

    /// Feed one frame of scroll deltas into the swipe detector. Returns +1
    /// for a completed right swipe, -1 for left, 0 otherwise. Keeps the
    /// accumulation here so tests can drive it without a context.
    fn swipe_step(&mut self, dx: f32, dy: f32, now: f64) -> i32 {
        // A fast flick clears this in a frame or two; sustained deliberate
        // motion accumulates across frames.
        const THRESHOLD: f32 = 60.0;
        // Swipe must be clearly sideways, not scroll jitter or a diagonal.
        const RATIO: f32 = 2.0;
        // Post-fire momentum is swallowed so one swipe toggles once.
        const COOLDOWN: f64 = 0.6;
        if dx == 0.0 && dy == 0.0 {
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return 0;
        }
        if now < self.swipe_cooldown_until {
            // Momentum after the fingers lift keeps arriving: push the cooldown
            // out for as long as the stream continues, so one swipe toggles once.
            self.swipe_cooldown_until = now + COOLDOWN;
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            return 0;
        }
        if self.swipe_accum_x != 0.0 && dx.signum() != self.swipe_accum_x.signum() {
            // New gesture in the opposite direction; start fresh.
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
        }
        if dy.abs() > dx.abs() * 3.0 && dy.abs() > 6.0 {
            // Plain vertical scrolling, not a swipe; leave any sideways
            // accumulation alone rather than destroying it.
            return 0;
        }
        self.swipe_accum_x += dx;
        self.swipe_accum_y += dy;
        if self.swipe_accum_x.abs() >= THRESHOLD
            && self.swipe_accum_x.abs() >= self.swipe_accum_y.abs() * RATIO
        {
            let dir = if self.swipe_accum_x > 0.0 { 1 } else { -1 };
            self.swipe_accum_x = 0.0;
            self.swipe_accum_y = 0.0;
            self.swipe_cooldown_until = now + COOLDOWN;
            return dir;
        }
        0
    }

    /// Close the search popup and clear the filter.
    fn close_search(&mut self) {
        self.search_open = false;
        self.search_query.clear();
        self.search_cursor = 0;
    }

    /// Shortcut label with friendlier key names than egui's defaults
    /// ("⌘," instead of "⌘Comma").
    fn shortcut_label(ctx: &egui::Context, mods: egui::Modifiers, key: egui::Key) -> String {
        ctx.format_shortcut(&egui::KeyboardShortcut::new(mods, key))
            .replace("Comma", ",")
            .replace("Slash", "/")
    }

    /// (Title, optional shortcut, action) for every palette command.
    /// Shortcuts mirror the headerbar buttons.
    fn palette_commands() -> Vec<(
        &'static str,
        Option<(egui::Modifiers, egui::Key)>,
        PaletteCommand,
    )> {
        use egui::Modifiers as M;
        #[allow(unused_mut)]
        let mut cmds = vec![
            (
                "New sheet",
                Some((M::COMMAND, egui::Key::N)),
                PaletteCommand::NewSheet,
            ),
            ("New from template…", None, PaletteCommand::NewFromTemplate),
            ("Table editor…", None, PaletteCommand::InsertTable),
            ("Insert equation", None, PaletteCommand::InsertEquation),
            (
                "Toggle sidebars",
                Some((M::COMMAND, egui::Key::B)),
                PaletteCommand::ToggleSidebars,
            ),
            (
                "Open settings",
                Some((M::COMMAND, egui::Key::Comma)),
                PaletteCommand::Settings,
            ),
            (
                "Settings: Appearance",
                None,
                PaletteCommand::SettingsTab(SettingsTab::Appearance),
            ),
            (
                "Settings: Editor",
                None,
                PaletteCommand::SettingsTab(SettingsTab::Editor),
            ),
            (
                "Settings: Checking",
                None,
                PaletteCommand::SettingsTab(SettingsTab::Checking),
            ),
            (
                "Settings: Sync",
                None,
                PaletteCommand::SettingsTab(SettingsTab::Sync),
            ),
            (
                "Settings: Updates",
                None,
                PaletteCommand::SettingsTab(SettingsTab::Updates),
            ),
            ("Check for updates", None, PaletteCommand::CheckUpdates),
            ("Toggle theme", None, PaletteCommand::ToggleTheme),
            (
                "Toggle typewriter scrolling",
                Some((M::COMMAND | M::ALT, egui::Key::T)),
                PaletteCommand::ToggleTypewriter,
            ),
            (
                "Toggle focus mode",
                Some((M::COMMAND | M::ALT, egui::Key::F)),
                PaletteCommand::ToggleFocus,
            ),
            (
                "Zen mode",
                Some((M::COMMAND | M::ALT, egui::Key::Z)),
                PaletteCommand::ToggleZen,
            ),
            (
                "Revision mode",
                Some((M::COMMAND | M::ALT, egui::Key::R)),
                PaletteCommand::RevisionMode,
            ),
            (
                "Split editor",
                Some((M::COMMAND | M::ALT, egui::Key::S)),
                PaletteCommand::SplitEditor,
            ),
            ("Keyword manager", None, PaletteCommand::Keywords),
            (
                "Share / export",
                Some((M::COMMAND, egui::Key::E)),
                PaletteCommand::Export,
            ),
            (
                "Present",
                Some((M::COMMAND, egui::Key::P)),
                PaletteCommand::Present,
            ),
            (
                "Show history",
                Some((M::COMMAND, egui::Key::Y)),
                PaletteCommand::History,
            ),
            (
                "Writing goals",
                Some((M::COMMAND, egui::Key::G)),
                PaletteCommand::Goals,
            ),
            (
                "Style suggestions",
                Some((M::COMMAND, egui::Key::Slash)),
                PaletteCommand::Style,
            ),
            (
                "Import project archive…",
                None,
                PaletteCommand::ImportArchive,
            ),
            ("Import manuscript…", None, PaletteCommand::ImportManuscript),
            (
                "Clean imported line breaks",
                None,
                PaletteCommand::StripHardBreaks,
            ),
            (
                "Clean up unused images",
                None,
                PaletteCommand::CleanAttachments,
            ),
        ];
        #[cfg(target_arch = "wasm32")]
        if crate::web::load_text(crate::web::LIBRARY_BACKUP_KEY).is_some() {
            cmds.push((
                "Download recovered library…",
                None,
                PaletteCommand::RecoverLibrary,
            ));
        }
        cmds
    }

    /// Run a palette command (same effects as the headerbar buttons).
    fn run_palette_command(&mut self, ctx: &egui::Context, cmd: PaletteCommand) {
        match cmd {
            PaletteCommand::NewSheet => self.create_sheet(),
            PaletteCommand::NewFromTemplate => {
                self.templates_open = true;
                self.search_open = false;
                self.search_query.clear();
            }
            PaletteCommand::InsertTable => {
                self.open_table_editor(ctx);
            }
            PaletteCommand::InsertEquation => {
                self.insert_at_cursor(ctx, "\n$$\nE = mc^2\n$$\n");
                self.status = "Inserted a display equation".to_string();
            }
            PaletteCommand::ToggleSidebars => {
                let show = !(self.library_visible && self.sheets_visible);
                self.library_visible = show;
                self.sheets_visible = show;
                self.save_library();
            }
            PaletteCommand::History => {
                if self.history_open {
                    self.close_dashboard();
                } else {
                    self.goals_visible = false;
                    self.grammar.style_visible = false;
                    self.history_open = true;
                    self.save_library();
                }
            }
            PaletteCommand::Export => {
                self.show_export_popover = !self.show_export_popover;
            }
            PaletteCommand::Present => {
                self.toggle_present();
            }
            PaletteCommand::Goals => {
                if self.goals_visible {
                    self.close_dashboard();
                } else {
                    self.open_dashboard_overview();
                }
            }
            PaletteCommand::Style => {
                if self.grammar.style_visible {
                    self.close_dashboard();
                } else {
                    self.goals_visible = false;
                    self.history_open = false;
                    self.grammar.style_visible = true;
                    self.save_library();
                }
            }
            PaletteCommand::Settings => {
                self.settings_open = true;
            }
            PaletteCommand::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.settings_open = true;
            }
            PaletteCommand::CheckUpdates => {
                self.settings_tab = SettingsTab::Updates;
                self.settings_open = true;
                self.update_check_now();
            }
            PaletteCommand::ImportArchive => {
                self.search_open = false;
                self.search_query.clear();
                self.import_project_archive();
            }
            PaletteCommand::ImportManuscript => {
                self.search_open = false;
                self.search_query.clear();
                self.import_manuscript_dialog();
            }
            PaletteCommand::StripHardBreaks => {
                self.search_open = false;
                self.search_query.clear();
                self.strip_hard_breaks_from_selection();
            }
            PaletteCommand::CleanAttachments => {
                self.search_open = false;
                self.search_query.clear();
                self.remove_unused_attachments();
            }
            PaletteCommand::RecoverLibrary => {
                // The raw slot failed to parse at startup; offer it as a
                // download instead of silently keeping samples.
                #[cfg(target_arch = "wasm32")]
                {
                    if let Some(text) = crate::web::load_text(crate::web::LIBRARY_BACKUP_KEY) {
                        let ok = crate::web::download(
                            "ariadne-recovered-library.json",
                            text.as_bytes(),
                            "application/json",
                        );
                        self.status = if ok {
                            "Downloaded the recovered library".to_string()
                        } else {
                            "Could not download the recovery file".to_string()
                        };
                    } else {
                        self.status = "No recovered library found".to_string();
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.status = "Recovery copies are a browser-build feature".to_string();
                }
            }
            PaletteCommand::ToggleTheme => {
                // Cycle through built-in themes in menu order; a built-in
                // pick always wins over any custom.
                let all = AppTheme::all();
                let i = all.iter().position(|t| *t == self.app_theme).unwrap_or(0);
                self.app_theme = all[(i + 1) % all.len()];
                self.active_custom = None;
                self.save_library();
            }
            PaletteCommand::ToggleTypewriter => {
                self.typewriter = !self.typewriter;
                // Recenter immediately when switched on.
                self.typewriter_last = None;
                self.save_library();
            }
            PaletteCommand::ToggleFocus => {
                self.focus_mode = !self.focus_mode;
                self.save_library();
            }
            PaletteCommand::ToggleZen => {
                self.set_zen_mode(!self.zen_mode);
            }
            PaletteCommand::RevisionMode => {
                self.set_revision_mode(!self.revision_mode);
            }
            PaletteCommand::SplitEditor => {
                self.toggle_split();
            }
            PaletteCommand::Keywords => {
                self.keywords_open = true;
            }
        }
    }

    /// Enter or leave zen mode (editor-only: every chrome panel stays
    /// hidden while it is on). Session-only by design: never persisted,
    /// so it always starts off.
    fn set_zen_mode(&mut self, zen: bool) {
        self.zen_mode = zen;
    }

    /// Enter or leave revision mode: a focused review state that dims the
    /// text outside the caret's paragraph, hides the library pane, and shows
    /// the Review tab's grammar/style suggestions beside the editor. The
    /// previous pane and mode settings are restored on exit.
    fn set_revision_mode(&mut self, on: bool) {
        if on {
            if self.revision_mode {
                return;
            }
            self.revision_prev = Some((
                self.library_visible,
                self.sheets_visible,
                self.focus_mode,
                self.goals_visible,
                self.grammar.style_visible,
                self.history_open,
            ));
            self.revision_mode = true;
            self.focus_mode = true;
            self.library_visible = false;
            self.sheets_visible = true;
            self.goals_visible = false;
            self.grammar.style_visible = true;
            self.history_open = false;
            self.pane_focus = PaneFocus::Sheets;
            self.status = "Revision mode — review suggestions, then exit".to_string();
        } else if self.revision_mode {
            self.revision_mode = false;
            if let Some((library, sheets, focus, goals, style, history)) = self.revision_prev.take()
            {
                self.library_visible = library;
                self.sheets_visible = sheets;
                self.focus_mode = focus;
                self.goals_visible = goals;
                self.grammar.style_visible = style;
                self.history_open = history;
            }
            self.status = "Left revision mode".to_string();
        }
    }

    /// Fuzzy match score for the command palette (higher = better),
    /// or `None` when `needle` is not a subsequence of `haystack`.
    /// Case-insensitive, with bonuses for exact-case hits, word starts
    /// and consecutive runs, and a penalty for late first matches, so
    /// "st" prefers "Style suggestions" over "Export Style Guide".
    fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
        fn fold(c: char) -> char {
            c.to_lowercase().next().unwrap_or(c)
        }
        if needle.is_empty() {
            return None;
        }
        let hay: Vec<char> = haystack.chars().collect();
        let low: Vec<char> = hay.iter().map(|&c| fold(c)).collect();
        let mut score = 0i32;
        let mut hi = 0usize;
        let mut prev_idx: Option<usize> = None;
        let mut first_idx: Option<usize> = None;
        for nc in needle.chars() {
            let nl = fold(nc);
            let mut found = None;
            for (i, hc) in low.iter().enumerate().skip(hi) {
                if *hc == nl {
                    found = Some(i);
                    break;
                }
            }
            let i = found?;
            if first_idx.is_none() {
                first_idx = Some(i);
            }
            score += 10;
            if nc == hay[i] {
                score += 2;
            }
            if i == 0
                || matches!(
                    hay.get(i.wrapping_sub(1)),
                    Some(' ' | '/' | '-' | '_' | '.' | ':')
                )
            {
                score += 15;
            }
            if i > 0 && prev_idx == Some(i - 1) {
                score += 12;
            }
            prev_idx = Some(i);
            hi = i + 1;
        }
        // Earlier first matches rank higher.
        Some(score - first_idx.unwrap_or(0) as i32)
    }

    /// Char-offset ranges of `query` in `content`, non-overlapping.
    /// Case-insensitive unless `case` is set (per-char folding keeps
    /// indices aligned with the source text).
    fn find_options(case: bool, whole_word: bool, regex: bool) -> craft_text::find::FindOptions {
        craft_text::find::FindOptions {
            match_case: case,
            whole_word,
            prefix: false,
            suffix: false,
            ignore_punctuation: false,
            ignore_space: false,
            wildcards: false,
            regex,
            // Plain searches take every character literally (no `^` codes).
            literal: !regex,
        }
    }

    /// The plain search: substring, case as asked, no pattern syntax.
    fn find_matches(content: &str, query: &str, case: bool) -> Vec<(usize, usize)> {
        Self::find_matches_with(content, query, &Self::find_options(case, false, false))
            .unwrap_or_default()
    }

    /// Char ranges of every match, at most [`FIND_MATCH_LIMIT`]. The pattern is
    /// craft-text's: whole words and linear-time regular expressions.
    fn find_matches_with(
        content: &str,
        query: &str,
        options: &craft_text::find::FindOptions,
    ) -> Result<Vec<(usize, usize)>, craft_text::find::FindError> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = craft_text::find::FindPattern::compile(query, options)?;
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        Ok(pattern
            .find_all(content, FIND_MATCH_LIMIT)
            .into_iter()
            .map(|r| (r.start, r.end))
            .collect())
    }

    /// The find bar's options, from the toggles.
    fn find_options_now(&self) -> craft_text::find::FindOptions {
        Self::find_options(self.find_case, self.find_whole_word, self.find_regex)
    }

    /// Matches for the current query and toggles; a bad pattern finds nothing.
    fn find_matches_now(&self, content: &str) -> Vec<(usize, usize)> {
        Self::find_matches_with(content, &self.find_query, &self.find_options_now())
            .unwrap_or_default()
    }

    /// Filled highlight rects for one char range, in screen space.
    /// Multi-row spans cover each overlapped row, clamped to the span's
    /// start/end carets like the grammar underlines.
    fn find_highlight_rects(
        galley: &egui::Galley,
        galley_pos: egui::Pos2,
        start: usize,
        end: usize,
    ) -> Vec<egui::Rect> {
        use egui::text::CCursor;
        let end = end.max(start);
        let start_c = galley.layout_from_cursor(CCursor::new(start));
        let end_c = galley.layout_from_cursor(CCursor::new(end));
        let (r0, r1) = (start_c.row, end_c.row);
        let mut out = Vec::new();
        for (ri, r) in galley.rows.iter().enumerate() {
            if ri < r0 || ri > r1 {
                continue;
            }
            let mut xs: Vec<f32> = r
                .glyphs
                .iter()
                .flat_map(|g| [g.pos.x, g.pos.x + g.advance_width])
                .collect();
            if xs.is_empty() {
                continue;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let x0 = if ri == r0 {
                galley.pos_from_cursor(CCursor::new(start)).center().x
            } else {
                xs[0]
            };
            let x1 = if ri == r1 {
                galley.pos_from_cursor(CCursor::new(end)).center().x
            } else {
                xs[xs.len() - 1]
            };
            let (x0, mut x1) = (x0.min(x1), x0.max(x1));
            if x1 - x0 < 3.0 {
                x1 = x0 + 3.0;
            }
            out.push(egui::Rect::from_min_max(
                egui::pos2(galley_pos.x + x0, galley_pos.y + r.rect().min.y),
                egui::pos2(galley_pos.x + x1, galley_pos.y + r.rect().max.y),
            ));
        }
        out
    }

    /// Char-offset range of the line containing `at`.
    fn line_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let start = (0..at)
            .rev()
            .find(|i| chars[*i] == '\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let end = (at..chars.len())
            .find(|i| chars[*i] == '\n')
            .unwrap_or(chars.len());
        (start, end)
    }

    /// Char-offset range of the sentence containing `at`. Sentence ends are
    /// `.`, `!`, `?`, or a line break. Abbreviations are not special-cased
    /// (the highlight is guidance, not a parser).
    fn sentence_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let is_end = |c: char| matches!(c, '.' | '!' | '?' | '\n');
        let mut start = (0..at)
            .rev()
            .find(|i| is_end(chars[*i]))
            .map(|i| i + 1)
            .unwrap_or(0);
        while start < at && chars[start].is_whitespace() {
            start += 1;
        }
        let end = (at..chars.len())
            .find(|i| is_end(chars[*i]))
            .map(|i| i + 1)
            .unwrap_or(chars.len());
        (start, end)
    }

    /// The bright region for focus mode, per the selected scope.
    fn focus_scope_range(content: &str, at: usize, scope: FocusScope) -> (usize, usize) {
        match scope {
            FocusScope::Paragraph => Self::paragraph_at(content, at),
            FocusScope::Line => Self::line_at(content, at),
            FocusScope::Sentence => Self::sentence_at(content, at),
        }
    }

    /// Char-offset range of the block (blank-line-delimited) containing
    /// `at`. Headings, list items and code fences each count as their own
    /// block; a caret on a blank line selects just that line.
    fn paragraph_at(content: &str, at: usize) -> (usize, usize) {
        let chars: Vec<char> = content.chars().collect();
        let at = at.min(chars.len());
        let mut starts = vec![0usize];
        for (i, &c) in chars.iter().enumerate() {
            if c == '\n' {
                starts.push(i + 1);
            }
        }
        let line_end = |l: usize| {
            if l + 1 < starts.len() {
                starts[l + 1] - 1
            } else {
                chars.len()
            }
        };
        let mut line = 0;
        for (i, &s) in starts.iter().enumerate() {
            if s <= at {
                line = i;
            } else {
                break;
            }
        }
        let blank = |l: usize| {
            let (s, e) = (starts[l], line_end(l));
            chars[s..e].iter().all(|c| c.is_whitespace())
        };
        if blank(line) {
            return (starts[line], line_end(line));
        }
        let mut first = line;
        while first > 0 && !blank(first - 1) {
            first -= 1;
        }
        let mut last = line;
        while last + 1 < starts.len() && !blank(last + 1) {
            last += 1;
        }
        (starts[first], line_end(last))
    }

    /// Replace every non-overlapping `query` hit with `replacement`.
    /// Returns the merged text plus the number of replacements made.
    /// Matching follows [`Self::find_matches`] (same case handling).
    fn replace_all_in(
        content: &str,
        query: &str,
        replacement: &str,
        case: bool,
    ) -> (String, usize) {
        let options = Self::find_options(case, false, false);
        Self::replace_matching(content, query, replacement, &options, None)
    }

    /// Replace the matches of `pattern` (all, or only the one at `only`),
    /// expanding `$1`/`${name}` when the search is an expression. Char
    /// ranges throughout, like the editor.
    fn replace_matching(
        content: &str,
        query: &str,
        replacement: &str,
        options: &craft_text::find::FindOptions,
        only: Option<usize>,
    ) -> (String, usize) {
        let Ok(pattern) = craft_text::find::FindPattern::compile(query, options) else {
            return (content.to_string(), 0);
        };
        let matches = pattern.find_all(content, FIND_MATCH_LIMIT);
        if matches.is_empty() {
            return (content.to_string(), 0);
        }
        let pieces = craft_text::find::resolve_group_names(
            craft_text::find::parse_replacement(replacement, options),
            &|name| pattern.group_index(name),
        );
        let chars: Vec<char> = content.chars().collect();
        let mut out = String::with_capacity(content.len());
        let mut at = 0usize;
        let mut done = 0usize;
        for (i, found) in matches.iter().enumerate() {
            out.extend(chars[at..found.start].iter());
            if only.is_none_or(|wanted| wanted == i) {
                let text: String = chars[found.start..found.end].iter().collect();
                let groups = pattern.groups(content, found.clone());
                out.push_str(&craft_text::find::expand_replacement(
                    &pieces,
                    &text,
                    &|n| {
                        groups
                            .get(n)
                            .cloned()
                            .flatten()
                            .map(|r| chars[r.start..r.end].iter().collect())
                    },
                    "",
                ));
                done += 1;
            } else {
                out.extend(chars[found.start..found.end].iter());
            }
            at = found.end;
        }
        out.extend(chars[at..].iter());
        (out, done)
    }

    /// Select a find hit in the editor; the editor scrolls to it on paint.
    fn select_find_match(&mut self, ctx: &egui::Context, sel: usize) {
        if let Some(&(s, e)) = self.find_matches.get(self.find_index) {
            self.select_editor_range(ctx, sel, s, e);
        }
    }

    /// Select a character range in one sheet's editor.
    fn select_editor_range(&mut self, ctx: &egui::Context, sel: usize, s: usize, e: usize) {
        let edit_id = self.editor_widget_id(sel);
        let mut state = egui::TextEdit::load_state(ctx, edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(s),
                egui::text::CCursor::new(e),
            )));
        egui::TextEdit::store_state(ctx, edit_id, state);
    }

    /// Open the global match at `find_global_index`: switch sheets when the
    /// match lives elsewhere, then select it.
    fn select_global_find_match(&mut self, ctx: &egui::Context) {
        let Some(&(sheet, start, end)) = self.find_global.get(self.find_global_index) else {
            return;
        };
        if sheet != self.selected_sheet {
            self.selection = SidebarSelection::Sheet(sheet);
            self.selected_sheet = sheet;
            self.selected_sheets = vec![sheet];
            self.save_library();
        }
        self.select_editor_range(ctx, sheet, start, end);
    }

    /// Replace matches in `content` at char range `(s, e)` with
    /// `replacement`, returning the merged content and the (clamped)
    /// index the next match slides into.
    fn apply_replace_at(
        content: &str,
        matches: &[(usize, usize)],
        idx: usize,
        replacement: &str,
    ) -> (String, usize) {
        let idx = idx.min(matches.len().saturating_sub(1));
        let (s, e) = matches[idx];
        let mut chars: Vec<char> = content.chars().collect();
        chars.splice(s..e, replacement.chars());
        // The next match slides into this slot (the caller re-matches
        // and clamps against the new list).
        (chars.into_iter().collect(), idx)
    }

    /// Replace the current find hit (`all` = every hit instead) and save.
    /// Records a one-step undo (applied with Cmd+Z while the bar is open).
    fn do_find_replace(&mut self, ctx: &egui::Context, sel: usize, all: bool) {
        let query = self.find_query.clone();
        let replacement = self.find_replace.clone();
        let options = self.find_options_now();
        let count = {
            let Some(sheet) = self.sheets.get_mut(sel) else {
                return;
            };
            let matches =
                Self::find_matches_with(&sheet.content, &query, &options).unwrap_or_default();
            if matches.is_empty() {
                return;
            }
            let before = sheet.content.clone();
            let only = if all {
                None
            } else {
                Some(self.find_index.min(matches.len() - 1))
            };
            let (count, next);
            let (merged, n) =
                Self::replace_matching(&sheet.content, &query, &replacement, &options, only);
            if n == 0 {
                return;
            }
            sheet.content = merged;
            count = n;
            // The next match slides into this slot; "replace all" starts over.
            next = if all {
                0
            } else {
                self.find_index.min(matches.len() - 1)
            };
            let after = sheet.content.clone();
            sheet.modified = SystemTime::now();
            self.find_undo = Some(FindUndo { sel, before, after });
            self.find_index = next;
            count
        };
        self.save_library();
        self.find_matches = self.find_matches_now(
            &self
                .sheets
                .get(sel)
                .map(|s| s.content.clone())
                .unwrap_or_default(),
        );
        if all {
            self.status = format!(
                "Replaced {count} match{}",
                if count == 1 { "" } else { "es" }
            );
        }
        self.select_find_match(ctx, sel);
        self.find_scroll = true;
    }

    /// Undo the last find-bar replacement, if the sheet is otherwise
    /// untouched since. Returns whether anything was restored.
    fn undo_find_replace(&mut self, ctx: &egui::Context, sel: usize) -> bool {
        let Some(undo) = self.find_undo.take() else {
            return false;
        };
        if undo.sel != sel {
            return false;
        }
        let current = self
            .sheets
            .get(sel)
            .map(|s| s.content.clone())
            .unwrap_or_default();
        if current != undo.after {
            // Something else changed the sheet since; leave it alone.
            return false;
        }
        if let Some(sheet) = self.sheets.get_mut(sel) {
            sheet.content = undo.before;
            sheet.modified = SystemTime::now();
        }
        self.save_library();
        self.find_matches = self.find_matches_now(
            &self
                .sheets
                .get(sel)
                .map(|s| s.content.clone())
                .unwrap_or_default(),
        );
        self.find_index = 0;
        self.select_find_match(ctx, sel);
        self.find_scroll = true;
        self.status = "Undid replacement".to_string();
        true
    }

    /// Close the find bar and hand focus back to the editor.
    fn close_find(&mut self, ctx: &egui::Context, sel: usize) {
        self.find_open = false;
        self.find_query.clear();
        self.find_replace.clear();
        self.find_matches.clear();
        self.find_undo = None;
        self.find_index = 0;
        self.find_scroll = false;
        self.find_all_sheets = false;
        self.find_replace_open = false;
        self.find_global.clear();
        self.find_global_index = 0;
        let edit_id = self.editor_widget_id(sel);
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    /// In-document find bar: scope, count and named switches on two rows,
    /// with the replace row opening on demand.
    fn show_find_bar(&mut self, ui: &mut egui::Ui) {
        let sel = self.selected_sheet;
        let content = self
            .sheets
            .get(sel)
            .map(|s| s.content.clone())
            .unwrap_or_default();
        let options = self.find_options_now();
        let (bad_pattern, matches) =
            match Self::find_matches_with(&content, &self.find_query, &options) {
                Ok(m) => (false, m),
                Err(_) => (true, Vec::new()),
            };
        self.find_matches = matches;
        // All-sheets scope: one flat list in reading order, capped.
        if self.find_all_sheets && !bad_pattern && !self.find_query.trim().is_empty() {
            let mut global = Vec::new();
            'sheets: for (i, sheet) in self.sheets.iter().enumerate() {
                if sheet.trashed {
                    continue;
                }
                if let Ok(found) =
                    Self::find_matches_with(&sheet.content, &self.find_query, &options)
                {
                    for (s, e) in found {
                        global.push((i, s, e));
                        if global.len() >= FIND_MATCH_LIMIT {
                            break 'sheets;
                        }
                    }
                }
            }
            self.find_global = global;
        } else {
            self.find_global.clear();
        }
        let all_scope = self.find_all_sheets;
        let n = self.find_matches.len();
        let total = if all_scope {
            self.find_global.len()
        } else {
            self.find_matches.len()
        };
        if total == 0 {
            self.find_index = 0;
            self.find_global_index = 0;
        } else {
            self.find_index = self
                .find_index
                .min(self.find_matches.len().saturating_sub(1));
            self.find_global_index = self.find_global_index.min(total - 1);
        }

        let field = egui::Id::new("find_field");
        let replace_field = egui::Id::new("find_replace_field");
        let focused = ui.ctx().memory(|m| m.focused());
        if focused != Some(field) && focused != Some(replace_field) {
            ui.memory_mut(|m| m.request_focus(field));
        }
        // Cmd+Z undoes the last replace while one is pending.
        let mut do_undo = false;
        ui.input(|i| {
            do_undo = i.raw.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Z,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.command && !modifiers.shift
                )
            }) && self.find_undo.as_ref().is_some_and(|u| {
                u.sel == sel && self.sheets.get(sel).is_some_and(|s| s.content == u.after)
            });
        });
        if do_undo {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        }

        let mut go_prev = false;
        let mut go_next = false;
        let mut do_replace = false;
        let mut do_replace_all = false;
        let mut close = false;
        let mut scope_changed = false;

        // Row 1: the query, where we are, and movement.
        ui.horizontal(|ui| {
            let query_width = (ui.available_width() - 190.0).clamp(140.0, 320.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.find_query)
                    .id(field)
                    .hint_text(if all_scope {
                        "Find in all sheets"
                    } else {
                        "Find in sheet"
                    })
                    .desired_width(query_width),
            );
            if resp.changed() {
                self.find_index = 0;
                self.find_global_index = 0;
                self.find_scroll = true;
            }
            let position = if self.find_query.trim().is_empty() {
                String::new()
            } else if bad_pattern {
                "Bad pattern".to_string()
            } else if total == 0 {
                "No matches".to_string()
            } else {
                let index = if all_scope {
                    self.find_global_index
                } else {
                    self.find_index
                };
                format!("{} of {total}", index + 1)
            };
            ui.label(RichText::new(position).small().color(if bad_pattern {
                self.theme.accent()
            } else {
                self.theme.text_dim()
            }));
            if ui
                .add_enabled(
                    total > 0,
                    egui::Button::new(RichText::new(icon::ARROW_UP).size(14.0)),
                )
                .on_hover_text("Previous match (Shift+Enter)")
                .clicked()
            {
                go_prev = true;
            }
            if ui
                .add_enabled(
                    total > 0,
                    egui::Button::new(RichText::new(icon::ARROW_DOWN).size(14.0)),
                )
                .on_hover_text("Next match (Enter)")
                .clicked()
            {
                go_next = true;
            }
            if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                close = true;
            }
        });

        // Row 2: scope, then each switch named.
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Search in")
                    .size(9.5)
                    .color(self.theme.text_faint()),
            );
            egui::Frame::new()
                .fill(self.theme.bg_sheets_header())
                .corner_radius(5.0)
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (label, all) in [("This sheet", false), ("All sheets", true)] {
                        let on = self.find_all_sheets == all;
                        let button =
                            egui::Button::new(RichText::new(label).size(9.5).color(if on {
                                self.theme.accent()
                            } else {
                                self.theme.text_dim()
                            }))
                            .frame(on)
                            .fill(if on {
                                self.theme.accent_soft()
                            } else {
                                Color32::TRANSPARENT
                            });
                        if ui
                            .add_sized([66.0, 22.0], button)
                            .on_hover_text(if all {
                                "Search every sheet"
                            } else {
                                "Search the open sheet"
                            })
                            .clicked()
                            && !on
                        {
                            self.find_all_sheets = all;
                            self.find_index = 0;
                            self.find_global_index = 0;
                            self.find_scroll = true;
                            scope_changed = true;
                        }
                    }
                });
            for (label, on, tip) in [
                ("Aa  Case", self.find_case, "Match case"),
                ("ab|  Word", self.find_whole_word, "Whole words only"),
                (
                    ".*  Regex",
                    self.find_regex,
                    "Regular expression (groups expand in Replace: $1)",
                ),
            ] {
                if ui
                    .selectable_label(on, RichText::new(label).size(9.5))
                    .on_hover_text(tip)
                    .clicked()
                {
                    if label.starts_with("Aa") {
                        self.find_case = !on;
                    } else if label.starts_with("ab|") {
                        self.find_whole_word = !on;
                    } else {
                        self.find_regex = !on;
                    }
                    self.find_index = 0;
                    self.find_global_index = 0;
                    self.find_scroll = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.find_replace_open, "Replace…")
                    .on_hover_text("Show the replace row")
                    .clicked()
                {
                    self.find_replace_open = !self.find_replace_open;
                }
            });
        });

        // Row 3 (on demand): replacement. It works in one sheet at a time.
        if self.find_replace_open {
            ui.horizontal(|ui| {
                let replace_width = (ui.available_width() - 200.0).clamp(140.0, 320.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.find_replace)
                        .id(replace_field)
                        .hint_text("Replace with")
                        .desired_width(replace_width),
                );
                let ready = !all_scope && total > 0;
                if ui
                    .add_enabled(ready, egui::Button::new("Replace"))
                    .on_hover_text(if all_scope {
                        "Replace works in one sheet; choose This sheet"
                    } else {
                        "Replace the current match and move to the next (⌘Z undoes)"
                    })
                    .clicked()
                {
                    do_replace = true;
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Replace all"))
                    .on_hover_text(if all_scope {
                        "Replace works in one sheet; choose This sheet"
                    } else {
                        "Replace every match in this sheet (⌘Z undoes)"
                    })
                    .clicked()
                {
                    do_replace_all = true;
                }
            });
        }

        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let shift = ui.input(|i| i.modifiers.shift);
        if enter && shift {
            go_prev = true;
        } else if enter {
            go_next = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }

        if (go_prev || go_next) && total > 0 {
            if all_scope {
                self.find_global_index = if go_prev {
                    self.find_global_index.checked_sub(1).unwrap_or(total - 1)
                } else {
                    (self.find_global_index + 1) % total
                };
                self.select_global_find_match(ui.ctx());
            } else if n > 0 {
                self.find_index = if go_prev {
                    self.find_index.checked_sub(1).unwrap_or(n - 1)
                } else {
                    (self.find_index + 1) % n
                };
                self.select_find_match(ui.ctx(), sel);
            }
            self.find_scroll = true;
        }
        if scope_changed && all_scope && total > 0 {
            self.select_global_find_match(ui.ctx());
        }
        if do_replace && !all_scope && n > 0 {
            self.do_find_replace(ui.ctx(), sel, false);
        }
        if do_replace_all && !all_scope && n > 0 {
            self.do_find_replace(ui.ctx(), sel, true);
        }
        if do_undo {
            self.undo_find_replace(ui.ctx(), sel);
        }
        if close {
            self.close_find(ui.ctx(), sel);
        }
    }

    /// Sheet search in a Spotlight-style bar: a large top-centered field
    /// plus a clickable result list. Typing filters the sheets panel live;
    /// Up/Down moves the highlight and Enter jumps to it, Esc closes.
    fn show_search_popup(&mut self, ctx: &egui::Context) {
        if !self.search_open {
            return;
        }
        let mut open = true;
        let mut jump: Option<usize> = None;
        let mut run: Option<PaletteCommand> = None;
        egui::Window::new("Search sheets")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .show(ctx, |ui| {
                ui.set_min_width(640.0);
                let field = egui::Id::new("sheet_search_field");
                if self.search_focus {
                    ui.memory_mut(|m| m.request_focus(field));
                    self.search_focus = false;
                }
                // Enter commits singleline edits (the field loses focus):
                // jump to the highlighted hit. Read keys before the field
                // consumes them.
                let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let go_up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                let go_down = ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .id(field)
                        .hint_text("Type a command or search sheets…")
                        .font(egui::FontId::proportional(26.0))
                        .margin(egui::Vec2::new(12.0, 10.0))
                        .desired_width(f32::INFINITY),
                );
                if resp.changed() {
                    self.search_cursor = 0;
                }
                let confirm = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let query = self.search_query.trim().to_string();
                // Sheets matching the query, ranked best-first, plus
                // palette commands (all of them, in definition order, when
                // the query is empty).
                let sheet_hits: Vec<usize> = if query.is_empty() {
                    Vec::new()
                } else {
                    let query_lower = query.to_lowercase();
                    let mut scored: Vec<(usize, i32)> = self
                        .sheets
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| !s.trashed)
                        .filter_map(|(i, _)| {
                            let title = self.sheet_title(i);
                            match Self::fuzzy_score(&title, &query) {
                                // Title hits rank above body-only hits.
                                Some(score) => Some((i, score)),
                                None if self.sheet_lower(i).as_str().contains(&query_lower) => {
                                    Some((i, 5))
                                }
                                None => None,
                            }
                        })
                        .collect();
                    // Stable: ties keep library order.
                    scored.sort_by(|a, b| b.1.cmp(&a.1));
                    scored.into_iter().map(|(i, _)| i).collect()
                };
                let commands = Self::palette_commands();
                let cmd_hits: Vec<usize> = if query.is_empty() {
                    (0..commands.len()).collect()
                } else {
                    let mut scored: Vec<(usize, i32)> = commands
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (title, _, _))| {
                            Self::fuzzy_score(title, &query).map(|s| (i, s))
                        })
                        .collect();
                    // Stable: ties keep definition order.
                    scored.sort_by(|a, b| b.1.cmp(&a.1));
                    scored.into_iter().map(|(i, _)| i).collect()
                };
                let total = sheet_hits.len() + cmd_hits.len();
                if total > 0 {
                    self.search_cursor = self.search_cursor.min(total - 1);
                } else {
                    self.search_cursor = 0;
                }
                if confirm && total > 0 {
                    let at = self.search_cursor.min(total - 1);
                    if at < sheet_hits.len() {
                        jump = Some(sheet_hits[at]);
                    } else if let Some(&ci) = cmd_hits.get(at - sheet_hits.len()) {
                        run = Some(commands[ci].2);
                    }
                }
                if go_up && total > 0 {
                    self.search_cursor = self
                        .search_cursor
                        .checked_sub(1)
                        .unwrap_or(total - 1)
                        .min(total - 1);
                }
                if go_down && total > 0 {
                    self.search_cursor = (self.search_cursor + 1) % total;
                }
                ui.separator();
                ScrollArea::vertical()
                    .max_height(380.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if !sheet_hits.is_empty() {
                            ui.label(RichText::new("Sheets").small().color(self.theme.text_dim()));
                            for (n, idx) in sheet_hits.iter().enumerate() {
                                let (title, group) = self
                                    .sheets
                                    .get(*idx)
                                    .map(|s| {
                                        (
                                            Self::inferred_title(&s.content),
                                            s.group
                                                .and_then(|g| self.groups.get(g))
                                                .map(|g| g.name.clone())
                                                .unwrap_or_else(|| "No group".to_string()),
                                        )
                                    })
                                    .unwrap_or_else(|| ("Untitled".to_string(), String::new()));
                                if ui
                                    .selectable_label(
                                        n == self.search_cursor,
                                        RichText::new(format!("{title}  ·  {group}")).size(17.0),
                                    )
                                    .clicked()
                                {
                                    jump = Some(*idx);
                                }
                            }
                        }
                        if !cmd_hits.is_empty() {
                            ui.label(
                                RichText::new("Commands")
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                            for (m, ci) in cmd_hits.iter().enumerate() {
                                let (title, shortcut, cmd) = &commands[*ci];
                                let n = sheet_hits.len() + m;
                                let mut run_here = false;
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            n == self.search_cursor,
                                            RichText::new(*title).size(17.0),
                                        )
                                        .clicked()
                                    {
                                        run_here = true;
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if let Some((mods, key)) = shortcut {
                                                ui.label(
                                                    RichText::new(Self::shortcut_label(
                                                        ui.ctx(),
                                                        *mods,
                                                        *key,
                                                    ))
                                                    .small()
                                                    .color(self.theme.text_faint()),
                                                );
                                            }
                                        },
                                    );
                                });
                                if run_here {
                                    run = Some(*cmd);
                                }
                            }
                        }
                        if total == 0 {
                            ui.label(
                                RichText::new("No matches")
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                        }
                    });
                if cancel {
                    self.close_search();
                }
            });
        if let Some(idx) = jump {
            self.select_single_sheet(idx);
            self.close_search();
        }
        if let Some(cmd) = run {
            self.run_palette_command(ctx, cmd);
            self.close_search();
        }
        if !open {
            self.close_search();
        }
    }

    /// Move the editor caret to a character offset and focus it (the editor
    /// scrolls to follow). Creates editor state if needed and clamps the
    /// offset so stale jumps stay harmless.
    /// Char offset of the heading whose TOC slug matches `slug`.
    fn heading_offset_in(&self, idx: usize, slug: &str) -> Option<usize> {
        let content = &self.sheets.get(idx)?.content;
        Self::outline_entries(content)
            .into_iter()
            .find(|e| Self::toc_slug(&e.title).eq_ignore_ascii_case(slug))
            .map(|e| e.offset)
    }

    /// Follow an internal link and return true when it was one.
    /// Supported forms:
    /// - `#heading-slug` — a heading in the current sheet
    /// - `ariadne://<sheet-uuid>` or `ariadne://<sheet-uuid>#heading-slug`
    /// - `sheet:<sheet-uuid>` (same, short form)
    fn follow_internal_link(&mut self, ctx: &egui::Context, sel: usize, url: &str) -> bool {
        let url = url.trim();
        if let Some(slug) = url.strip_prefix('#') {
            if let Some(offset) = self.heading_offset_in(sel, slug) {
                self.jump_to_offset(ctx, sel, offset);
                self.status = format!("Jumped to {slug}");
            } else {
                self.status = format!("No heading matches #{slug}");
            }
            return true;
        }
        let rest = url
            .strip_prefix("ariadne://")
            .or_else(|| url.strip_prefix("sheet:"));
        let Some(rest) = rest else {
            return false;
        };
        let (target, fragment) = match rest.split_once('#') {
            Some((target, fragment)) => (target, Some(fragment)),
            None => (rest, None),
        };
        let target = target.trim_matches('/').trim_start_matches("sheet/");
        let Some(idx) = self.sheets.iter().position(|s| s.id == target) else {
            self.status = "Internal link target not found".to_string();
            return true;
        };
        if idx != sel {
            self.select_single_sheet(idx);
        }
        if let Some(slug) = fragment {
            if let Some(offset) = self.heading_offset_in(idx, slug) {
                self.jump_to_offset(ctx, idx, offset);
            }
        } else {
            self.jump_to_offset(ctx, idx, 0);
        }
        let title = Self::inferred_title(&self.sheets[idx].content);
        self.status = format!("Opened link to {title}");
        true
    }

    /// Markdown links in `content` as `(text, url)` pairs, for backlinks.
    fn internal_links_in(content: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut search = 0;
        while let Some(open_rel) = content[search..].find('[') {
            let open = search + open_rel;
            let Some(close_rel) = content[open..].find(']') else {
                break;
            };
            let close = open + close_rel;
            if let Some(rest) = content[close..].strip_prefix("](") {
                if let Some(end_rel) = rest.find(')') {
                    let url = rest[..end_rel].trim();
                    let text = content[open + 1..close].trim();
                    if url.starts_with("ariadne://") || url.starts_with("sheet:") {
                        out.push((text.to_string(), url.to_string()));
                    }
                    search = close + 2 + end_rel + 1;
                    continue;
                }
            }
            search = open + 1;
        }
        out
    }

    /// Sheets in the library that link to `idx`, as
    /// `(source sheet index, link text)`. Self-links are excluded.
    fn backlinks_for(&self, idx: usize) -> Vec<(usize, String)> {
        let Some(target) = self.sheets.get(idx).map(|s| s.id.clone()) else {
            return Vec::new();
        };
        let stamp = self.library_stamp();
        if let Some((cached_stamp, cached_target, cached)) = self.backlinks_cache.borrow().as_ref()
        {
            if *cached_stamp == stamp && cached_target == &target {
                return Self::backlink_indices(self, cached);
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for (si, sheet) in self.sheets.iter().enumerate() {
            if si == idx || sheet.trashed {
                continue;
            }
            for (text, url) in self.sheet_links(si).iter() {
                let rest = url
                    .strip_prefix("ariadne://")
                    .or_else(|| url.strip_prefix("sheet:"))
                    .unwrap_or(url);
                let link_target = rest
                    .split_once('#')
                    .map(|(t, _)| t)
                    .unwrap_or(rest)
                    .trim_matches('/')
                    .trim_start_matches("sheet/");
                if link_target == target {
                    out.push((
                        sheet.id.clone(),
                        if text.trim().is_empty() {
                            self.sheet_title(si)
                        } else {
                            text.clone()
                        },
                    ));
                }
            }
        }
        let cached = Arc::new(out);
        *self.backlinks_cache.borrow_mut() = Some((stamp, target, cached.clone()));
        Self::backlink_indices(self, &cached)
    }

    /// Map cached `(source UUID, link text)` pairs to current indices.
    fn backlink_indices(app: &WritingApp, links: &[(String, String)]) -> Vec<(usize, String)> {
        links
            .iter()
            .filter_map(|(uuid, text)| {
                app.sheets
                    .iter()
                    .position(|s| &s.id == uuid)
                    .map(|i| (i, text.clone()))
            })
            .collect()
    }

    fn jump_to_offset(&mut self, ctx: &egui::Context, sel: usize, char_offset: usize) {
        let max = self
            .sheets
            .get(sel)
            .map(|s| s.content.chars().count())
            .unwrap_or(0);
        let edit_id = self.editor_widget_id(sel);
        let mut state = egui::TextEdit::load_state(ctx, edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(char_offset.min(max)),
            )));
        egui::TextEdit::store_state(ctx, edit_id, state);
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    /// Outline popup: the current sheet's headings; clicking one moves the
    /// editor caret there (the editor scrolls to follow it).
    fn show_outline_popup(&mut self, ctx: &egui::Context) {
        if !self.outline_open {
            return;
        }
        let mut open = true;
        let mut jump: Option<(usize, usize)> = None;
        let mut copy_link: Option<String> = None;
        let sel = self.selected_sheet;
        let sheet_id = self
            .sheets
            .get(sel)
            .map(|s| s.id.clone())
            .unwrap_or_default();
        let title = self
            .sheets
            .get(sel)
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "Untitled".to_string());
        let entries = self
            .sheets
            .get(sel)
            .map(|s| Self::outline_entries(&s.content))
            .unwrap_or_default();
        egui::Window::new(format!("Outline — {title}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(300.0, 140.0))
            .show(ctx, |ui| {
                if entries.is_empty() {
                    ui.label(
                        RichText::new("No headings in this sheet yet.")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    return;
                }
                ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in &entries {
                            ui.horizontal(|ui| {
                                ui.add_space((entry.level.saturating_sub(1)) as f32 * 14.0);
                                let label = if entry.level == 1 {
                                    RichText::new(&entry.title).strong()
                                } else {
                                    RichText::new(&entry.title)
                                };
                                if ui.selectable_label(false, label).clicked() {
                                    jump = Some((sel, entry.offset));
                                }
                                let slug = Self::toc_slug(&entry.title);
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(icon::LINK)
                                            .size(10.0)
                                            .color(self.theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Copy an internal link to this heading")
                                .clicked()
                                .then(|| {
                                    copy_link = Some(format!("ariadne://{sheet_id}#{slug}"));
                                });
                            });
                        }
                    });
            });
        if let Some((sel, offset)) = jump {
            self.jump_to_offset(ctx, sel, offset);
            self.outline_open = false;
        }
        if let Some(link) = copy_link {
            ctx.copy_text(link.clone());
            self.status = format!("Copied internal link {link}");
        }
        if !open {
            self.outline_open = false;
        }
    }

    /// Where the transient "Saved" confirmation for the history tab lives.
    fn snapshot_flash_id(sheet: usize) -> egui::Id {
        egui::Id::new(("snapshot-flash", sheet))
    }

    /// True for a few seconds after a manual snapshot, so the sidebar can
    /// confirm the click instead of leaving the button looking inert.
    fn snapshot_flashed(ui: &egui::Ui, sheet: usize) -> bool {
        let now = Self::now_secs();
        ui.data(|d| d.get_temp::<u64>(Self::snapshot_flash_id(sheet)))
            .is_some_and(|at| now.saturating_sub(at) < 3)
    }

    /// History popup: automatic plus manual snapshots of the current sheet,
    /// newest first, with one-click restore. Restoring keeps the replaced
    /// text as a fresh snapshot so a misclick is itself undoable.
    /// History sidebar: snapshots for the selected sheet, newest first.
    /// Follows the goals/style right-panel pattern; restoring a snapshot
    /// leaves the panel open so versions can be compared.
    fn show_history_sidebar(&mut self, ui: &mut egui::Ui, sel: usize) {
        let theme = self.theme;
        let now = Self::now_secs();
        let mut restore: Option<(usize, usize)> = None;
        let mut snapshot_now = false;
        let mut clear = false;
        let list = self.history.get(&sel).cloned().unwrap_or_default();
        let count = list.len();
        let current_content = self.sheets.get(sel).map(|s| s.content.clone());
        let newest = list.last().map(|s| Self::snapshot_age(now, s.at));
        let newest_manual = list.last().is_some_and(|s| s.manual);
        let flashed = Self::snapshot_flashed(ui, sel);
        if flashed {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if count == 0 {
                                "No snapshots yet".to_string()
                            } else if count == 1 {
                                "1 snapshot".to_string()
                            } else {
                                format!("{count} snapshots")
                            })
                            .size(13.0)
                            .strong()
                            .color(theme.text_bright()),
                        );
                        let sub = if flashed {
                            "Saved just now".to_string()
                        } else if newest_manual {
                            match newest {
                                Some(age) => format!("Newest {age}  ·  manual"),
                                None => "Saved as you edit".to_string(),
                            }
                        } else {
                            match newest {
                                Some(age) => format!("Newest {age}  ·  automatic"),
                                None => "Saved as you edit".to_string(),
                            }
                        };
                        ui.label(RichText::new(sub).size(9.5).color(if flashed {
                            Color32::from_rgb(0x4f, 0x8b, 0x57)
                        } else {
                            theme.text_faint()
                        }));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if flashed {
                                        format!("{}  Saved", icon::CHECK)
                                    } else {
                                        "Snapshot now".to_string()
                                    })
                                    .size(9.5)
                                    .strong()
                                    .color(Color32::WHITE),
                                )
                                .fill(if flashed {
                                    Color32::from_rgb(0x4f, 0x8b, 0x57)
                                } else {
                                    theme.accent()
                                })
                                .min_size(Vec2::new(124.0, 32.0)),
                            )
                            .clicked()
                        {
                            snapshot_now = true;
                        }
                    });
                });
                if count > 0 {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Clear history")
                                            .size(9.0)
                                            .color(theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                clear = true;
                            }
                        });
                    });
                }
            });
        ui.add_space(6.0);
        if list.is_empty() {
            egui::Frame::new()
                .fill(theme.bg_sheets_header())
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Snapshots appear as you edit, about every five minutes.")
                            .size(10.0)
                            .color(theme.text_dim()),
                    );
                });
        } else {
            let scroll_h = (ui.available_height() - 30.0).max(160.0);
            ScrollArea::vertical()
                .id_salt("history-snapshots")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut last_bucket: Option<&'static str> = None;
                    for (n, snap) in list.iter().enumerate().rev() {
                        let bucket = {
                            let day = now / 86_400;
                            let snap_day = snap.at / 86_400;
                            match day.saturating_sub(snap_day) {
                                0 => "TODAY",
                                1 => "YESTERDAY",
                                _ => "OLDER",
                            }
                        };
                        if last_bucket != Some(bucket) {
                            if last_bucket.is_some() {
                                ui.add_space(4.0);
                            }
                            ui.label(
                                RichText::new(bucket)
                                    .size(9.0)
                                    .strong()
                                    .color(theme.text_faint()),
                            );
                            ui.add_space(4.0);
                            last_bucket = Some(bucket);
                        }
                        let is_current = current_content
                            .as_deref()
                            .is_some_and(|content| content == snap.content);
                        let (words, _) = Self::counts(&snap.content);
                        ui.horizontal(|ui| {
                            // Timeline dot.
                            ui.vertical(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(16.0, 72.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    egui::pos2(rect.center().x, rect.top() + 20.0),
                                    4.5,
                                    if is_current {
                                        theme.accent()
                                    } else {
                                        theme.text_faint()
                                    },
                                );
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(rect.center().x, rect.top() + 18.0),
                                        egui::pos2(rect.center().x, rect.top() + 22.0),
                                    ],
                                    egui::Stroke::new(1.0, theme.bg_sheets_header()),
                                );
                            });
                            egui::Frame::new()
                                .fill(if is_current {
                                    theme.accent_soft()
                                } else {
                                    theme.card_selected()
                                })
                                .stroke(egui::Stroke::new(
                                    if is_current { 2.0 } else { 1.0 },
                                    if is_current {
                                        theme.accent()
                                    } else {
                                        theme.bg_sheets_header()
                                    },
                                ))
                                .corner_radius(9.0)
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            let secs = snap.at;
                                            let time = format!(
                                                "{:02}:{:02}",
                                                (secs % 86_400) / 3_600,
                                                (secs % 3_600) / 60
                                            );
                                            ui.label(
                                                RichText::new(time)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(theme.text_bright()),
                                            );
                                            ui.label(
                                                RichText::new(format!("{words} words"))
                                                    .size(9.5)
                                                    .color(theme.text_main()),
                                            );
                                            let label = if is_current && snap.manual {
                                                "Current version · manual".to_string()
                                            } else if is_current {
                                                "Current version".to_string()
                                            } else if snap.manual {
                                                format!(
                                                    "Manual · {}",
                                                    Self::snapshot_age(now, snap.at)
                                                )
                                            } else {
                                                Self::snapshot_age(now, snap.at)
                                            };
                                            ui.label(RichText::new(label).size(9.0).color(
                                                if is_current {
                                                    theme.accent()
                                                } else {
                                                    theme.text_faint()
                                                },
                                            ));
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Restore")
                                                                .size(8.5)
                                                                .color(theme.text_main()),
                                                        )
                                                        .fill(theme.card_selected())
                                                        .stroke(egui::Stroke::new(
                                                            1.0,
                                                            theme.bg_sheets_header(),
                                                        ))
                                                        .min_size(Vec2::new(72.0, 26.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    restore = Some((sel, n));
                                                }
                                            },
                                        );
                                    });
                                });
                        });
                        ui.add_space(6.0);
                    }
                });
        }
        ui.add_space(2.0);
        ui.separator();
        ui.label(
            RichText::new("Snapshots are stored locally next to the library.")
                .size(9.0)
                .color(theme.text_faint()),
        );
        if snapshot_now {
            let added = self.snapshot_sheet_now(sel);
            ui.data_mut(|d| d.insert_temp(Self::snapshot_flash_id(sel), Self::now_secs()));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
            self.status = if added {
                "Snapshot saved".to_string()
            } else {
                "No changes since the last snapshot; timestamp refreshed".to_string()
            };
        }
        if clear {
            self.history.remove(&sel);
            self.save_history();
            self.status = "Cleared history for this sheet".to_string();
        }
        if let Some((idx, n)) = restore {
            if self.restore_snapshot(idx, n) {
                self.status = "Restored snapshot".to_string();
            }
        }
    }

    /// Settings window: app theme plus the editor font family and size.
    /// Everything applies live and is remembered across restarts.
    /// One theme picker grid. Returns the clicked theme, if any; the
    /// caller applies it through the deferred `apply_theme` slot.
    fn theme_grid(&self, ui: &mut egui::Ui, id: &str, themes: &[AppTheme]) -> Option<AppTheme> {
        let mut picked = None;
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                for theme in themes {
                    let selected = self.app_theme == *theme && self.active_custom.is_none();
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(128.0, 52.0), egui::Sense::click());
                    let palette = theme.palette();
                    ui.painter().rect(
                        rect,
                        9.0,
                        palette.bg_app,
                        egui::Stroke::new(
                            if selected { 2.0 } else { 1.0 },
                            if selected {
                                self.theme.accent()
                            } else {
                                self.theme.bg_sheets_header()
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let preview = egui::Rect::from_min_size(
                        rect.left_top() + Vec2::new(10.0, 8.0),
                        Vec2::new(108.0, 18.0),
                    );
                    ui.painter().rect_filled(preview, 5.0, palette.bg_panel);
                    let line = egui::Rect::from_min_size(
                        preview.left_top() + Vec2::new(10.0, 8.0),
                        Vec2::new(54.0, 4.0),
                    );
                    ui.painter().rect_filled(line, 2.0, palette.text_dim);
                    ui.painter().text(
                        egui::pos2(rect.left() + 10.0, rect.top() + 32.0),
                        egui::Align2::LEFT_TOP,
                        theme.title(),
                        FontId::proportional(10.5),
                        palette.text_bright,
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, theme.title())
                    });
                    if resp
                        .on_hover_text(format!("{} theme", theme.title()))
                        .clicked()
                    {
                        picked = Some(*theme);
                    }
                }
            });
        });
        picked
    }

    /// Unused theme name based on `base`, ignoring `except_id` (so saving
    /// without renaming keeps its name).
    fn unused_custom_name(&self, base: &str, except_id: Option<&str>) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Untitled" } else { base };
        let taken: Vec<&str> = self
            .custom_themes
            .iter()
            .filter(|t| Some(t.id.as_str()) != except_id)
            .map(|t| t.name.as_str())
            .collect();
        if !taken.contains(&base) {
            return base.to_string();
        }
        let mut n = 2;
        loop {
            let candidate = format!("{base} {n}");
            if !taken.iter().any(|t| *t == candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Open the theme editor: seeded from the current look for a new
    /// theme, or from the stored theme being edited. The draft
    /// live-previews until saved or cancelled.
    fn open_theme_editor(&mut self, which: Option<String>) {
        let (id, name, keys) = match which {
            Some(id) => match self.custom_themes.iter().find(|t| t.id == id) {
                Some(t) => (Some(t.id.clone()), t.name.clone(), t.keys),
                None => {
                    self.status = "That theme is gone".to_string();
                    return;
                }
            },
            None => {
                let keys = match self
                    .active_custom
                    .as_ref()
                    .and_then(|aid| self.custom_themes.iter().find(|t| &t.id == aid))
                {
                    Some(t) => t.keys,
                    None => self.app_theme.custom_keys(),
                };
                (None, self.unused_custom_name("My theme", None), keys)
            }
        };
        self.theme_draft = Some(keys);
        self.theme_editor = Some(ThemeEditorState { id, name, keys });
    }

    /// Commit the editor draft: update in place or create, then activate.
    fn save_theme_editor(&mut self) {
        let Some(ed) = self.theme_editor.take() else {
            return;
        };
        if ed.name.trim().is_empty() {
            self.theme_editor = Some(ed);
            self.status = "Give the theme a name first".to_string();
            return;
        }
        let id = match ed.id {
            Some(id) => {
                let name = self.unused_custom_name(&ed.name, Some(&id));
                if let Some(t) = self.custom_themes.iter_mut().find(|t| t.id == id) {
                    t.name = name;
                    t.keys = ed.keys;
                }
                id
            }
            None => {
                let name = self.unused_custom_name(&ed.name, None);
                let t = custom_theme::CustomTheme::new(name, ed.keys);
                let id = t.id.clone();
                self.custom_themes.push(t);
                id
            }
        };
        self.active_custom = Some(id);
        self.theme_draft = None;
        self.save_custom_themes();
        self.status = "Theme saved".to_string();
    }

    /// Delete a custom theme, falling back to the built-in when active.
    fn delete_custom_theme(&mut self, id: &str) {
        let before = self.custom_themes.len();
        self.custom_themes.retain(|t| t.id != id);
        if self.custom_themes.len() == before {
            return;
        }
        if self.active_custom.as_deref() == Some(id) {
            self.active_custom = None;
        }
        if self.theme_editor.as_ref().and_then(|e| e.id.as_deref()) == Some(id) {
            self.theme_editor = None;
            self.theme_draft = None;
        }
        self.save_custom_themes();
        self.status = "Theme deleted".to_string();
    }

    /// Duplicate a custom theme under a fresh name (not activated).
    fn duplicate_custom_theme(&mut self, id: &str) {
        let Some(src) = self.custom_themes.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let name = self.unused_custom_name(&format!("{} copy", src.name), None);
        self.custom_themes
            .push(custom_theme::CustomTheme::new(name.clone(), src.keys));
        self.save_custom_themes();
        self.status = format!("Duplicated as {name}");
    }

    /// Write a custom theme to a `.json` file.
    fn export_custom_theme(&mut self, id: &str) {
        let Some(t) = self.custom_themes.iter().find(|t| t.id == id) else {
            return;
        };
        #[cfg(feature = "dialogs")]
        {
            let filename = format!("{}.json", Self::sanitize_style_name(&t.name));
            let name = t.name.clone();
            self.dialogs.ask(
                craft_dialogs::FileDialog::save()
                    .file_name(filename)
                    .filter("JSON theme", &["json"]),
                PendingDialog::SaveTheme {
                    json: custom_theme::export_json(t),
                    name,
                },
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            // Browser build: no save dialog exists, so hand the theme to
            // the browser as a download.
            #[cfg(target_arch = "wasm32")]
            {
                let filename = format!("{}.json", Self::sanitize_style_name(&t.name));
                if crate::web::download(
                    &filename,
                    custom_theme::export_json(t).as_bytes(),
                    "application/json",
                ) {
                    self.status = format!("Downloaded {}", t.name);
                } else {
                    self.status = "Export failed: the browser blocked the download".to_string();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = id;
                self.status = "Exporting a theme needs the dialogs feature".to_string();
            }
        }
    }

    /// Read a `.json` theme file, validate it, and activate the result.
    fn import_custom_theme(&mut self) {
        #[cfg(feature = "dialogs")]
        self.dialogs.ask(
            craft_dialogs::FileDialog::open().filter("JSON theme", &["json"]),
            PendingDialog::ImportTheme,
        );
        #[cfg(not(feature = "dialogs"))]
        {
            self.status = "Importing a theme needs the dialogs feature".to_string();
        }
    }

    /// Theme builder window: name, base seed, and the ten key colors.
    /// Edits land in the draft for live preview; closing without saving
    /// discards them.
    fn show_theme_editor(&mut self, ctx: &egui::Context) {
        if self.theme_editor.is_none() {
            return;
        }
        let mut open = true;
        let mut do_save = false;
        let mut do_cancel = false;
        let mut reseed: Option<AppTheme> = None;
        let (mut name, mut keys) = self
            .theme_editor
            .as_ref()
            .map(|e| (e.name.clone(), e.keys))
            .unwrap_or_default();
        egui::Window::new("Theme editor")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(430.0, 540.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(390.0);
                ui.style_mut().override_font_id = Some(egui::FontId::proportional(16.0));
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut name);
                });
                egui::ComboBox::from_id_salt("theme base")
                    .selected_text("Start from a built-in…")
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for theme in AppTheme::all() {
                            if ui.selectable_label(false, theme.title()).clicked() {
                                reseed = Some(theme);
                            }
                        }
                    });
                ui.separator();
                for (label, slot) in keys.entries() {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let mut c = custom_theme::rgb(*slot);
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            *slot = custom_theme::triple(c);
                        }
                        ui.monospace(custom_theme::to_hex(*slot));
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Save theme").clicked() {
                        do_save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_cancel = true;
                    }
                });
            });
        if !open || do_cancel {
            self.theme_editor = None;
            self.theme_draft = None;
            return;
        }
        if do_save {
            // Name travels through the editor state so empty-name
            // rejection can restore the draft.
            if let Some(ed) = self.theme_editor.as_mut() {
                ed.name = name;
                ed.keys = keys;
            }
            self.save_theme_editor();
            return;
        }
        let mut preview = false;
        if let Some(ed) = self.theme_editor.as_mut() {
            if ed.name != name {
                ed.name = name;
            }
            if ed.keys != keys {
                ed.keys = keys;
                preview = true;
            }
        }
        if let Some(base) = reseed {
            if let Some(ed) = self.theme_editor.as_mut() {
                ed.keys = base.custom_keys();
                preview = true;
            }
            self.status = format!("Seeded from {}", base.title());
        }
        if preview {
            self.theme_draft = self.theme_editor.as_ref().map(|e| e.keys);
        }
    }

    fn show_settings_popup(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        // Deferred so the combo rows stay read-only inside their closures.
        let mut apply_family: Option<Option<String>> = None;
        let mut apply_theme: Option<AppTheme> = None;
        let mut apply_custom: Option<String> = None;
        let mut open_theme_editor: Option<Option<String>> = None;
        let mut delete_custom: Option<String> = None;
        let mut duplicate_custom: Option<String> = None;
        let mut export_custom: Option<String> = None;
        let mut do_import_custom = false;
        let mut do_move_icloud = false;
        let mut do_unmove_icloud = false;
        let mut do_review_conflicts = false;
        let mut do_gdrive_connect = false;
        let mut do_gdrive_disconnect = false;
        // Listed once per opening, not once per frame: the db is cached.
        let families = self.system_font_families();
        let mut close = false;
        let screen = ctx.viewport_rect();
        // Breakpoints from the design: the rail narrows below 980 and
        // becomes a tab strip below 760. The dialog itself never touches
        // the window edge.
        let narrow = screen.width() < 760.0;
        let mid = screen.width() < 980.0;
        let rail_w = if mid { 168.0 } else { 200.0 };
        let size = Vec2::new(
            (screen.width() - 48.0).min(760.0).max(420.0),
            (screen.height() - 96.0).clamp(420.0, 780.0),
        );
        eprintln!(
            "settings screen={screen:?} ppp={} size={size:?}",
            ctx.pixels_per_point()
        );
        egui::Window::new("Settings")
            .id(egui::Id::new("settings_modal"))
            .open(&mut open)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            // Position from the current screen every frame: an anchor is
            // applied once, so a later interface-scale change left the
            // dialog at the old size and off-centre.
            .fixed_pos(screen.center() - size * 0.5)
            .fixed_size(size)
            .frame(self.modal_frame())
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                self.modal_top_bar(ui, "Settings", &mut close, size.x - 8.0);
                // Roomier modal type: everything without an explicit size
                // inherits this instead of the default body text.
                ui.style_mut().override_font_id =
                    Some(egui::FontId::proportional(15.0));
                let content_h =
                    (size.y - 48.0 - 56.0 - if narrow { 40.0 } else { 0.0 }).max(300.0);
                // The window is auto-sized, so cap it: without this the
                // theme grid widens it past the screen and the title bar is
                // left short.
                ui.set_max_width(size.x);
                let body_max = (size.x - if narrow { 32.0 } else { rail_w + 40.0 })
                    .max(300.0);
                if narrow {
                    // The rail becomes the same tabs in a row, daily first,
                    // divider before the occasional ones.
                    ui.horizontal_wrapped(|ui| {
                        for tab in [
                            SettingsTab::Appearance,
                            SettingsTab::Editor,
                            SettingsTab::Checking,
                            SettingsTab::Sync,
                            SettingsTab::Updates,
                        ] {
                            if tab == SettingsTab::Sync {
                                ui.separator();
                            }
                            if ui
                                .selectable_label(
                                    self.settings_tab == tab,
                                    RichText::new(tab.title()).size(10.0),
                                )
                                .clicked()
                            {
                                self.settings_tab = tab;
                            }
                        }
                    });
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    if !narrow {
                    egui::Frame::new()
                        .fill(self.theme.bg_sidebar())
                        .inner_margin(egui::Margin {
                            left: 14,
                            right: 14,
                            top: 18,
                            bottom: 12,
                        })
                        .show(ui, |ui| {
                            ui.set_width(rail_w);
                            ui.set_height(content_h);
                            ui.vertical(|ui| {
                            ui.label(
                                RichText::new("PREFERENCES")
                                    .size(9.5)
                                    .strong()
                                    .color(self.theme.text_faint()),
                            );
                            ui.add_space(8.0);
                            for tab in [
                                SettingsTab::Appearance,
                                SettingsTab::Editor,
                                SettingsTab::Checking,
                                SettingsTab::Sync,
                                SettingsTab::Updates,
                            ] {
                                if self.settings_nav_row(
                                    ui,
                                    tab,
                                    self.settings_tab == tab,
                                ) {
                                    self.settings_tab = tab;
                                }
                            }
                            });
                        });
                    ui.separator();
                    }
                    // Right content: the selected tab, scrollable.
                    ui.vertical(|ui| {
                        ui.set_max_width(body_max);
                        // Force the column, not just cap it: a ScrollArea's
                        // outer width otherwise takes the window's full
                        // width and pushes the dialog wide.
                        ui.set_width(body_max);
                        if narrow {
                            ui.set_min_width(body_max);
                        } else {
                            ui.set_min_width(440.0);
                        }
                        // The rail used to be what held the dialog open; on
                        // the tab strip the content has to state its height.
                        ui.set_min_height(content_h);
                        let (title, subtitle) = match self.settings_tab {
                            SettingsTab::Appearance => (
                                "Appearance",
                                "Theme, interface scale, and scroll behavior",
                            ),
                            SettingsTab::Editor => {
                                ("Editor", "Font, size, and reading modes")
                            }
                            SettingsTab::Checking => (
                                "Checking",
                                "Spelling, grammar, and style suggestions",
                            ),
                            SettingsTab::Sync => {
                                ("Sync", "iCloud and Google Drive")
                            }
                            SettingsTab::Updates => {
                                ("Updates", "Version and update checks")
                            }
                        };
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(title)
                                .size(26.0)
                                .strong()
                                .color(self.theme.text_bright()),
                        );
                        ui.label(
                            RichText::new(subtitle)
                                .size(11.5)
                                .color(self.theme.text_dim()),
                        );
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        let scroll_h = (content_h - 104.0).max(180.0);
                        ScrollArea::vertical()
                            .max_height(scroll_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Wrap the tab's content at the column, not at
                                // the window: otherwise the theme grid widens
                                // the dialog past the screen at 125%.
                                ui.set_max_width(body_max);
                                match self.settings_tab {
                                SettingsTab::Appearance => {
                Self::dashboard_section(ui, self.theme, "THEME");
                let mut sections: Vec<(&str, Vec<AppTheme>, &str)> = Vec::new();
                if desktop_theme().is_some() {
                    sections.push(("Desktop", vec![AppTheme::Desktop], "theme grid desktop"));
                }
                sections.push(("Dark", AppTheme::dark_themes().to_vec(), "theme grid dark"));
                sections.push(("Light", AppTheme::light_themes().to_vec(), "theme grid light"));
                for (label, themes, grid_id) in sections {
                    let mut shown: Vec<AppTheme> = Vec::new();
                    if themes.contains(&self.app_theme) {
                        shown.push(self.app_theme);
                    }
                    for theme in &themes {
                        if shown.len() >= 4 {
                            break;
                        }
                        if !shown.contains(theme) {
                            shown.push(*theme);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).small().color(self.theme.text_dim()));
                        ui.add_space(6.0);
                        ui.menu_button(
                            RichText::new("More themes…")
                                .size(9.0)
                                .color(self.theme.accent()),
                            |ui| {
                                for theme in &themes {
                                    if ui
                                        .selectable_label(
                                            self.app_theme == *theme,
                                            theme.title(),
                                        )
                                        .clicked()
                                    {
                                        apply_theme = Some(*theme);
                                        ui.close();
                                    }
                                }
                            },
                        );
                    });
                    if let Some(theme) = self.theme_grid(ui, grid_id, &shown) {
                        apply_theme = Some(theme);
                    }
                    ui.add_space(4.0);
                }
                ui.label(RichText::new("Custom").small().color(self.theme.text_dim()));
                let custom_ids: Vec<(String, String, bool)> = self
                    .custom_themes
                    .iter()
                    .map(|t| {
                        (
                            t.id.clone(),
                            t.name.clone(),
                            self.active_custom.as_deref() == Some(t.id.as_str()),
                        )
                    })
                    .collect();
                for (id, name, is_active) in custom_ids {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(is_active, &name)
                            .on_hover_text("Apply this custom theme")
                            .clicked()
                        {
                            apply_custom = Some(id.clone());
                        }
                        if ui.small_button("Edit").on_hover_text("Edit this theme").clicked() {
                            open_theme_editor = Some(Some(id.clone()));
                        }
                        if ui.small_button("Save…").on_hover_text("Export to a file").clicked() {
                            export_custom = Some(id.clone());
                        }
                        if ui.small_button("Copy").on_hover_text("Duplicate this theme").clicked() {
                            duplicate_custom = Some(id.clone());
                        }
                        if ui.small_button("×").on_hover_text("Delete this theme").clicked() {
                            delete_custom = Some(id.clone());
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui.button("New theme…").clicked() {
                        open_theme_editor = Some(None);
                    }
                    if ui.button("Import…").clicked() {
                        do_import_custom = true;
                    }
                });
                ui.add_space(8.0);
                Self::dashboard_section(ui, self.theme, "INTERFACE");
                Self::dashboard_card(ui, self.theme, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{:.0}%",
                                        self.ui_scale * 100.0
                                    ))
                                    .size(13.0)
                                    .strong()
                                    .color(self.theme.accent()),
                                );
                            },
                        );
                    });
                    ui.add_space(6.0);
                    let mut scale = self.ui_scale;
                    ui.spacing_mut().slider_width = (ui.available_width() - 10.0).max(120.0);
                    let resp = ui.add(
                        egui::Slider::new(&mut scale, 0.75..=2.0)
                            .text("Interface scale")
                            .step_by(0.05)
                            .show_value(false),
                    );
                    if resp.changed() {
                        self.set_ui_scale(scale);
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for pct in [75u32, 90, 100, 110, 125, 150, 175, 200] {
                            let scale = pct as f32 / 100.0;
                            if ui
                                .selectable_label(
                                    (self.ui_scale - scale).abs() < 0.001,
                                    RichText::new(format!("{pct}%")).size(9.5),
                                )
                                .clicked()
                            {
                                self.set_ui_scale(scale);
                            }
                        }
                    });
                });
                ui.add_space(8.0);
                Self::dashboard_card(ui, self.theme, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Reset")
                                                .size(9.5)
                                                .color(self.theme.text_faint()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    self.set_scroll_speed(default_scroll_speed());
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{:.2}×",
                                        self.scroll_speed
                                    ))
                                    .size(13.0)
                                    .strong()
                                    .color(self.theme.accent()),
                                );
                            },
                        );
                    });
                    ui.add_space(6.0);
                    let mut speed = self.scroll_speed;
                    ui.spacing_mut().slider_width = (ui.available_width() - 10.0).max(120.0);
                    let resp = ui.add(
                        egui::Slider::new(&mut speed, 0.25..=4.0)
                            .text("Scroll speed")
                            .step_by(0.05)
                            .show_value(false),
                    );
                    if resp.changed() {
                        self.set_scroll_speed(speed);
                    }
                });
                                }
                                SettingsTab::Editor => {

                Self::dashboard_section(ui, self.theme, "EXPORT");
                Self::dashboard_card(ui, self.theme, |ui| {
                    // The card fills the pane, so its fields do too; at the
                    // narrow width the form is one full-width column.
                    let field_w = ui.available_width();
                    ui.set_min_width(field_w);
                    ui.label(RichText::new("Author").small().color(self.theme.text_dim()));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.export_author)
                                .hint_text("Name written into EPUB metadata")
                                .desired_width(field_w),
                        )
                        .changed()
                    {
                        self.save_library();
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("eBook language")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.export_language)
                                .hint_text("BCP 47, e.g. en, en-GB, de")
                                .desired_width(field_w),
                        )
                        .changed()
                    {
                        self.save_library();
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("EPUB cover")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    let current = self
                        .export_cover
                        .as_ref()
                        .and_then(|id| self.attached_images.iter().find(|img| &img.id == id))
                        .map(|img| img.name.clone())
                        .unwrap_or_else(|| "None".to_string());
                    egui::ComboBox::from_id_salt("epub cover")
                        .selected_text(current)
                        .width(field_w)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.export_cover.is_none(), "None")
                                .clicked()
                            {
                                self.export_cover = None;
                                self.save_library();
                            }
                            for img in self.attached_images.clone() {
                                let picked = self.export_cover.as_deref() == Some(img.id.as_str());
                                if ui.selectable_label(picked, &img.name).clicked() {
                                    self.export_cover = Some(img.id.clone());
                                    self.save_library();
                                }
                            }
                        });
                    ui.add_space(6.0);
                    if ui
                        .checkbox(&mut self.smart_quotes, "Smart quotes")
                        .on_hover_text(
                            "Straight quotes become typographic ones in HTML, EPUB, DOCX, ODT, LaTeX, RTF and PDF. The sheet keeps its straight quotes.",
                        )
                        .changed()
                    {
                        self.save_library();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Font:");
                    let current = self
                        .editor_font_family
                        .clone()
                        .unwrap_or_else(|| "Built-in".to_string());
                    egui::ComboBox::from_id_salt("editor font family")
                        .selected_text(current)
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    self.editor_font_family.is_none(),
                                    "Built-in",
                                )
                                .on_hover_text("The default proportional font")
                                .clicked()
                            {
                                apply_family = Some(None);
                            }
                            for name in &families {
                                if ui
                                    .selectable_label(
                                        self.editor_font_family.as_deref() == Some(name),
                                        name,
                                    )
                                    .clicked()
                                {
                                    apply_family = Some(Some(name.clone()));
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Size");
                    let resp = ui.add(
                        egui::Slider::new(&mut self.editor_font_size, 8.0..=32.0)
                            .text("Editor font size")
                            .suffix(" pt"),
                    );
                    if resp.changed() {
                        self.editor_font_size =
                            sanitize_editor_font_size(self.editor_font_size);
                        self.save_library();
                    }
                });
                if ui.button("Reset to default").clicked() {
                    self.editor_font_size = default_editor_font_size();
                    self.save_library();
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Reading").size(16.0).color(self.theme.text_dim()));
                if ui
                    .checkbox(&mut self.typewriter, "Typewriter scrolling (keep the caret line centered)")
                    .on_hover_text(format!(
                        "Keep the caret line centered ({})",
                        Self::shortcut_label(
                            ui.ctx(),
                            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                            egui::Key::T,
                        )
                    ))
                    .changed()
                {
                    // Recenter immediately when switched on.
                    self.typewriter_last = None;
                    self.save_library();
                }
                if ui
                    .checkbox(&mut self.focus_mode, "Focus mode (dim text outside the caret's)")
                    .on_hover_text(format!(
                        "Dim everything outside the caret's current region ({})",
                        Self::shortcut_label(
                            ui.ctx(),
                            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                            egui::Key::F,
                        )
                    ))
                    .changed()
                {
                    self.save_library();
                }
                if self.focus_mode {
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(
                            RichText::new("Keep bright:")
                                .size(12.0)
                                .color(self.theme.text_faint()),
                        );
                        for scope in [
                            FocusScope::Paragraph,
                            FocusScope::Line,
                            FocusScope::Sentence,
                        ] {
                            if ui
                                .selectable_label(self.focus_scope == scope, scope.title())
                                .clicked()
                            {
                                self.focus_scope = scope;
                                self.save_library();
                            }
                        }
                    });
                }
                ui.checkbox(&mut self.zen_mode, "Zen mode (hide all interface except the editor)")
                    .on_hover_text(format!(
                        "Show only the editor; Esc leaves ({})",
                        Self::shortcut_label(
                            ui.ctx(),
                            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                            egui::Key::Z,
                        )
                    ));
                                }
                                SettingsTab::Checking => {
                // Grammar checking: master toggle plus the synced custom
                // dictionary (words added from the fix popup land here and
                // can be removed again, which also syncs).
                if ui
                    .checkbox(&mut self.grammar.enabled, "Check spelling and grammar as I type")
                    .changed()
                {
                    self.grammar.cache.clear();
                    self.grammar.generation += 1;
                    self.save_library();
                }
                ui.horizontal(|ui| {
                    ui.label("Spelling variety:");
                    egui::ComboBox::from_id_salt("spell dialect")
                        .selected_text(self.grammar.dialect.label())
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for d in SpellDialect::ALL {
                                let picked = self.grammar.dialect == d;
                                if ui.selectable_label(picked, d.label()).clicked() && !picked {
                                    self.grammar.dialect = d;
                                    // Every cached issue was decided under the
                                    // old variety, and in-flight work too.
                                    self.grammar.cache.clear();
                                    self.grammar.generation += 1;
                                    self.save_library();
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Spelling language:");
                    egui::ComboBox::from_id_salt("proof language")
                        .selected_text(proof_language_label(&self.grammar.language))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (tag, label) in PROOF_LANGUAGES {
                                let picked = proof_language_tag(&self.grammar.language) == tag;
                                if ui.selectable_label(picked, label).clicked() && !picked {
                                    self.grammar.language = tag.to_string();
                                    // Cached issues came from the old language.
                                    self.grammar.cache.clear();
                                    self.grammar.generation += 1;
                                    self.save_library();
                                }
                            }
                        });
                });
                // A language other than English needs its Hunspell dictionary;
                // say so instead of leaving the page silently unmarked.
                if proof_language_tag(&self.grammar.language) != "en" {
                    if let Some(name) =
                        craft_proof::missing_dictionary(Some(&self.grammar.language))
                    {
                        ui.label(
                            RichText::new(format!(
                                "No {name} dictionary installed. Add a Hunspell .aff/.dic pair where craft-proof looks (your Hunspell or LibreOffice dictionaries folder)."
                            ))
                            .small()
                            .color(self.theme.text_dim()),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Dictionary: {} word{}",
                        self.grammar.dict_adds.len(),
                        if self.grammar.dict_adds.len() == 1 { "" } else { "s" }
                    ));
                });
                if !self.grammar.dict_adds.is_empty() {
                    let mut remove_word: Option<String> = None;
                    egui::ScrollArea::vertical()
                        .max_height(90.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for w in self.grammar.dict_adds.iter() {
                                ui.horizontal(|ui| {
                                    ui.label(w);
                                    if ui.small_button("×").on_hover_text(format!("Remove “{w}” from the dictionary")).clicked() {
                                        remove_word = Some(w.clone());
                                    }
                                });
                            }
                        });
                    if let Some(w) = remove_word {
                        self.grammar.dict_adds.remove(&w);
                        self.grammar.dict_removes.insert(w);
                        self.grammar.cache.clear();
                        self.grammar.generation += 1;
                        self.save_library();
                        self.status = "Removed from dictionary".to_string();
                    }
                }
                                }
                                SettingsTab::Sync => {
                // Each sync backend gets its own card so the two
                // sections and their actions stay visually distinct.
                #[cfg(target_arch = "wasm32")]
                ui.label(
                    RichText::new(
                        "Sync isn't available in the browser build: your library stays in this browser. Use the desktop app for iCloud and Google Drive sync.",
                    )
                    .small()
                    .color(self.theme.text_dim()),
                );
                #[cfg(target_arch = "wasm32")]
                ui.add_space(4.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(420.0);
                // iCloud sync for the iCloud section (Documents stays local).

                let using_drive = Self::icloud_drive_dir().is_some();
                let on_drive = Self::icloud_store_dir(self.icloud_dir.as_deref())
                    .map(|d| Some(d) == Self::icloud_drive_dir().map(|dd| dd.join("Ariadne")))
                    .unwrap_or(false);
                ui.label(
                    RichText::new(if on_drive {
                        "iCloud section syncs via iCloud Drive."
                    } else if using_drive {
                        "iCloud section is on this Mac only."
                    } else {
                        "iCloud Drive is off; iCloud section is on this Mac only."
                    })
                    .small()
                    .color(self.theme.text_dim()),
                );
                ui.horizontal(|ui| {
                    if !on_drive && using_drive {
                        if ui.button("Move iCloud section to iCloud Drive").clicked() {
                            do_move_icloud = true;
                        }
                    }
                    if on_drive {
                        if ui.button("Move iCloud section back to this Mac").clicked() {
                            do_unmove_icloud = true;
                        }
                    }
                    let conflicts = self.conflict_pairs().len();
                    if conflicts > 0 {
                        let label = if conflicts == 1 {
                            "Review 1 sync conflict".to_string()
                        } else {
                            format!("Review {conflicts} sync conflicts")
                        };
                        if ui.button(label).clicked() {
                            do_review_conflicts = true;
                        }
                    }
                });
                });
                ui.add_space(8.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(420.0);
                // Google Drive sync for the Google Drive section. Auth is
                // OAuth in the browser; tokens stay in the OS keychain.
                ui.label(
                    RichText::new("Google Drive")
                        .size(16.0)
                        .color(self.theme.text_dim()),
                );
                let gdrive_status = match self.gdrive.mode {
                    GdriveMode::Disabled => {
                        "Google Drive is not configured in this build.".to_string()
                    }
                    GdriveMode::SigningIn => {
                        "Waiting for the browser sign-in to complete…".to_string()
                    }
                    GdriveMode::SignedIn => {
                        let when = self
                            .gdrive
                            .last_synced
                            .and_then(|t| {
                                t.elapsed().ok().map(|d| {
                                    if d.as_secs() < 60 {
                                        "just now".to_string()
                                    } else {
                                        format!("{}m ago", d.as_secs() / 60)
                                    }
                                })
                            })
                            .unwrap_or_else(|| "never".to_string());
                        if self.gdrive.email.is_empty() {
                            format!("Google Drive section syncs (last sync {when}).")
                        } else {
                            format!(
                                "Google Drive section syncs as {} (last sync {when}).",
                                self.gdrive.email
                            )
                        }
                    }
                    GdriveMode::SignedOut => {
                        "Google Drive section is on this Mac only.".to_string()
                    }
                };
                ui.label(
                    RichText::new(gdrive_status)
                        .small()
                        .color(self.theme.text_dim()),
                );
                ui.horizontal(|ui| {
                    match self.gdrive.mode {
                        GdriveMode::SignedOut => {
                            if ui.button("Connect Google Drive").clicked() {
                                do_gdrive_connect = true;
                            }
                        }
                        GdriveMode::SignedIn | GdriveMode::SigningIn => {
                            if ui.button("Disconnect Google Drive").clicked() {
                                do_gdrive_disconnect = true;
                            }
                        }
                        GdriveMode::Disabled => {}
                    }
                });
                });
            }
                                SettingsTab::Updates => {
                // In-app updates: check GitHub Releases, download the
                // installer for this OS. The app never replaces itself.
                // Browser build: the site serves the latest build; nothing to check.
                #[cfg(target_arch = "wasm32")]
                ui.label(
                    RichText::new(
                        "The browser build updates itself: reloading the page loads the latest version.",
                    )
                    .small()
                    .color(self.theme.text_dim()),
                );
                let mut do_check_updates = false;
                let mut do_open_download: Option<String> = None;

                ui.label(match option_env!("ARIADNE_GIT_HASH") {
                    Some(hash) if !hash.is_empty() => {
                        format!("Ariadne {} · build {hash}", update::current_version())
                    }
                    _ => format!("Ariadne {}", update::current_version()),
                });
                match &self.update_state.status {
                    UpdateStatus::Idle => {
                        ui.label(
                            RichText::new("Never checked for updates in this session.")
                                .small()
                                .color(self.theme.text_dim()),
                        );
                    }
                    UpdateStatus::Checking => {
                        ui.label(
                            RichText::new("Checking for updates…")
                                .small()
                                .color(self.theme.text_dim()),
                        );
                        ui.spinner();
                    }
                    UpdateStatus::UpToDate { .. } => {
                        ui.label(
                            RichText::new("You are on the latest version.")
                                .small()
                                .color(self.theme.text_dim()),
                        );
                    }
                    UpdateStatus::Available { info } => {
                        let title = if info.name.is_empty() {
                            info.tag.clone()
                        } else {
                            info.name.clone()
                        };
                        ui.label(RichText::new(format!("{title} is available")).strong());
                        if !info.notes.is_empty() {
                            let excerpt: String = info.notes.chars().take(500).collect();
                            let more = if info.notes.chars().count() > 500 { "…" } else { "" };
                            ui.label(
                                RichText::new(format!("{excerpt}{more}"))
                                    .small()
                                    .color(self.theme.text_dim()),
                            );
                        }
                        if ui.button("Download update").clicked() {
                            do_open_download = Some(info.download_url.clone());
                        }
                    }
                    UpdateStatus::Failed(msg) => {
                        ui.label(
                            RichText::new(format!("Last check failed: {msg}"))
                                .small()
                                .color(self.theme.text_dim()),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Check for updates").clicked() {
                        do_check_updates = true;
                    }
                });
                let mut auto = self.update_state.prefs.auto_check;
                if ui.checkbox(&mut auto, "Check for updates automatically").changed() {
                    self.update_state.prefs.auto_check = auto;
                    update::save_prefs(Self::library_dir(), &self.update_state.prefs);
                }
                if do_check_updates {
                    // Deferred: the borrow of `self.update_state.status`
                    // above ends before the check mutates it.
                    self.update_check_now();
                    self.status = "Checking for updates…".to_string();
                }
                if let Some(url) = do_open_download {
                    // Browser build: open the release page in a new tab.
                    #[cfg(target_arch = "wasm32")]
                    {
                        crate::web::open_new_tab(&url);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        gdrive::open_url(&url);
                    }
                    self.status = "Opening the download in your browser…".to_string();
                }
            }
            }
            });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if narrow
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Cancel").size(10.5),
                                        )
                                        .min_size(Vec2::new(90.0, 26.0)),
                                    )
                                    .clicked()
                            {
                                close = true;
                            }
                            ui.label(
                                RichText::new("Changes save automatically")
                                    .size(10.0)
                                    .color(self.theme.text_faint()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Done")
                                                    .size(11.0)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(self.theme.accent())
                                            .min_size(Vec2::new(80.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                },
                            );
                        });
                    });
                });
                self.modal_bar_finish(ui, "Settings", &mut close);
            });
        if !open || close {
            self.settings_open = false;
            return;
        }
        if let Some(theme) = apply_theme {
            if theme != self.app_theme || self.active_custom.is_some() {
                self.app_theme = theme;
                // A built-in pick wins over any custom.
                self.active_custom = None;
                self.save_library();
            }
        }
        if let Some(id) = apply_custom {
            if self.active_custom.as_deref() != Some(id.as_str()) {
                self.active_custom = Some(id);
                self.save_custom_themes();
                self.status = "Custom theme applied".to_string();
            }
        }
        if let Some(which) = open_theme_editor {
            self.open_theme_editor(which);
        }
        if let Some(id) = delete_custom {
            self.delete_custom_theme(&id);
        }
        if let Some(id) = duplicate_custom {
            self.duplicate_custom_theme(&id);
        }
        if let Some(id) = export_custom {
            self.export_custom_theme(&id);
        }
        if do_import_custom {
            self.import_custom_theme();
        }
        if let Some(family) = apply_family {
            if family != self.editor_font_family {
                self.editor_font_family = family;
                // The loader picks the new bytes up next frame; a stale
                // custom font falls back to built-in until then.
                self.loaded_editor_font = None;
                self.save_library();
            }
        }
        if do_move_icloud {
            if let Some(drive) = Self::icloud_drive_dir() {
                let dest = drive.join("Ariadne");
                if Some(dest.clone()) != Self::icloud_store_dir(self.icloud_dir.as_deref()) {
                    self.move_icloud_store(dest);
                } else {
                    self.status = "Already using iCloud Drive".to_string();
                }
            } else {
                self.status = "iCloud Drive is not available on this Mac".to_string();
            }
        }
        if do_unmove_icloud {
            if let Some(local) = Self::library_dir() {
                let dest = local.join("icloud");
                if Some(dest.clone()) != Self::icloud_store_dir(self.icloud_dir.as_deref()) {
                    self.move_icloud_store(dest);
                } else {
                    self.status = "Already stored on this Mac".to_string();
                }
            }
        }
        if do_review_conflicts {
            self.show_conflicts = true;
        }
        if do_gdrive_disconnect {
            gdrive::KeyringTokenStore.clear();
            self.gdrive.mode = GdriveMode::SignedOut;
            self.gdrive.email.clear();
            self.gdrive.busy = false;
            self.gdrive.pending_push = false;
            self.status = "Disconnected Google Drive".to_string();
        }
        if do_gdrive_connect {
            if !Self::gdrive_configured() {
                self.status = "Google Drive is not configured in this build".to_string();
            } else {
                self.ensure_gdrive_worker();
                self.gdrive.mode = GdriveMode::SigningIn;
                if self.gdrive_send(gdrive::DriveJob::Login) {
                    self.status = "Opening the browser to sign in…".to_string();
                } else {
                    self.gdrive.mode = GdriveMode::SignedOut;
                    self.status = "Google Drive sync is busy; try again in a moment".to_string();
                }
            }
        }
    }

    /// Sync-conflict review: each pair shows the surviving sheet and its
    /// conflict copy with their timestamps. Keeping either side deletes the
    /// other (tombstoned, so the choice propagates); keeping both unlinks
    /// them into independent sheets.
    fn show_conflicts_popup(&mut self, ctx: &egui::Context) {
        if !self.show_conflicts {
            return;
        }
        let mut open = true;
        let mut resolve: Vec<(usize, usize, Option<bool>)> = Vec::new();
        let mut resolve_all_keep = false;
        egui::Window::new("Sync conflicts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label(
                    RichText::new(
                        "The same sheet changed on two devices. Pick which version to keep per conflict, or keep both as separate sheets.",
                    )
                    .small()
                    .color(self.theme.text_dim()),
                );
                ui.add_space(6.0);
                for (wi, ci) in self.conflict_pairs() {
                    let (wtitle, wtime) = self.sheets.get(wi).map(|s| {
                        (
                            Self::inferred_title(&s.content),
                            s.modified
                                .duration_since(SystemTime::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0),
                        )
                    }).unwrap_or_else(|| ("(missing)".to_string(), 0));
                    let ctime = self.sheets.get(ci).and_then(|s| {
                        s.modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).ok()
                    }).unwrap_or(0);
                    ui.group(|ui| {
                        ui.label(RichText::new(format!("“{wtitle}”")).strong());
                        ui.label(
                            RichText::new(format!(
                                "Current (saved {wtime}) vs copy (saved {ctime})"
                            ))
                            .small()
                            .color(self.theme.text_dim()),
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("Keep current").clicked() {
                                resolve.push((wi, ci, Some(true)));
                            }
                            if ui.small_button("Keep copy").clicked() {
                                resolve.push((wi, ci, Some(false)));
                            }
                            if ui.small_button("Keep both").clicked() {
                                resolve.push((wi, ci, None));
                            }
                        });
                    });
                }
                ui.add_space(4.0);
                if ui.button("Resolve all: keep current versions").clicked() {
                    resolve_all_keep = true;
                }
            });
        if !open {
            self.show_conflicts = false;
            return;
        }
        if resolve_all_keep {
            for (wi, ci) in self.conflict_pairs() {
                resolve.push((wi, ci, Some(true)));
            }
        }
        // Apply deepest-first so indices stay valid as sheets are removed.
        resolve.sort_by(|a, b| b.1.cmp(&a.1));
        for (wi, ci, action) in resolve {
            self.resolve_conflict(wi, ci, action);
        }
    }

    /// Export popover: style list and format grid, style/file management,
    /// and Preview / Save / Share actions. Opened from the toolbar.
    /// One row in the Settings preference rail.
    fn settings_nav_row(&self, ui: &mut egui::Ui, tab: SettingsTab, active: bool) -> bool {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
        if active {
            ui.painter()
                .rect_filled(rect, 8.0, self.theme.accent_soft());
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, self.theme.card_hover());
        }
        let icon =
            egui::Rect::from_min_size(rect.left_top() + Vec2::new(8.0, 13.0), Vec2::splat(8.0));
        ui.painter().rect_filled(
            icon,
            2.0,
            if active {
                self.theme.accent()
            } else {
                self.theme.text_faint()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 28.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            tab.title(),
            FontId::proportional(13.0),
            if active {
                self.theme.accent()
            } else {
                self.theme.text_main()
            },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    /// Shared shell frame for the Settings and Export modals.
    fn modal_frame(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.theme.bg_app())
            .corner_radius(16.0)
            .stroke(egui::Stroke::new(1.0, self.theme.bg_sheets_header()))
            .shadow(egui::epaint::Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(70),
            })
    }

    /// Custom title bar: window dots, title, and close button.
    fn modal_top_bar(&self, ui: &mut egui::Ui, _title: &str, _close: &mut bool, _width: f32) {
        ui.add_space(40.0);
    }

    /// Paint the title bar across the dialog's final width. Run at the end of
    /// the body, when the auto-sized window's real width is known.
    fn modal_bar_finish(&self, ui: &mut egui::Ui, title: &str, close: &mut bool) {
        let top = ui.max_rect().top();
        let right = ui.min_rect().right().max(ui.max_rect().right());
        let rect = egui::Rect::from_min_max(
            egui::pos2(ui.max_rect().left(), top),
            egui::pos2(right, top + 40.0),
        );
        ui.painter().rect_filled(rect, 0.0, self.theme.bg_panel());
        ui.painter().text(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            FontId::proportional(14.0),
            self.theme.text_bright(),
        );
        let close_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 24.0, rect.center().y),
            egui::vec2(28.0, 28.0),
        );
        let resp = ui.interact(
            close_rect,
            ui.id().with("modal-close"),
            egui::Sense::click(),
        );
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            icon::X,
            FontId::proportional(14.0),
            if resp.hovered() {
                self.theme.text_bright()
            } else {
                self.theme.text_faint()
            },
        );
        if resp.clicked() {
            *close = true;
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(1.0, self.theme.bg_sheets_header()),
        );
    }

    /// One styled row in the export style list.
    fn export_style_row(&self, ui: &mut egui::Ui, name: &str, selected: bool) -> bool {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
        if selected {
            ui.painter()
                .rect_filled(rect, 8.0, self.theme.accent_soft());
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, self.theme.card_hover());
        }
        let swatch = egui::Rect::from_min_size(
            rect.left_top() + Vec2::new(12.0, 9.0),
            Vec2::new(12.0, 12.0),
        );
        ui.painter().rect_filled(
            swatch,
            3.0,
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_faint()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_main()
            },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    /// One format card in the export grid.
    fn export_format_card(
        &self,
        ui: &mut egui::Ui,
        fmt: ExportFormat,
        selected: bool,
        width: f32,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 76.0), egui::Sense::click());
        let fill = if selected {
            self.theme.accent_soft()
        } else if resp.hovered() {
            self.theme.card_hover()
        } else {
            self.theme.card_selected()
        };
        ui.painter().rect(
            rect,
            10.0,
            fill,
            egui::Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    self.theme.accent()
                } else {
                    self.theme.bg_sheets_header()
                },
            ),
            egui::StrokeKind::Inside,
        );
        let tile =
            egui::Rect::from_min_size(rect.left_top() + Vec2::new(12.0, 12.0), Vec2::splat(26.0));
        ui.painter().rect_filled(
            tile,
            6.0,
            if selected {
                self.theme.card_selected()
            } else {
                self.theme.bg_sidebar()
            },
        );
        ui.painter().text(
            tile.center(),
            egui::Align2::CENTER_CENTER,
            fmt.icon(),
            FontId::proportional(13.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_dim()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.top() + 44.0),
            egui::Align2::LEFT_TOP,
            fmt.short_label(),
            FontId::proportional(12.0),
            if selected {
                self.theme.accent()
            } else {
                self.theme.text_bright()
            },
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.top() + 60.0),
            egui::Align2::LEFT_TOP,
            match fmt {
                ExportFormat::Pdf => "Print-ready",
                ExportFormat::Docx => "Word",
                ExportFormat::Epub => "Ebook",
                ExportFormat::Html => "Web page",
                ExportFormat::Rtf => "Rich text",
                ExportFormat::Md => "Source",
                ExportFormat::Odt => "LibreOffice",
                ExportFormat::Latex => "Typesetting",
            },
            FontId::proportional(9.5),
            self.theme.text_faint(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn show_export_popover(&mut self, ctx: &egui::Context) {
        if !self.show_export_popover {
            return;
        }
        // Deferred so the card rows stay read-only inside their closures.
        let mut apply_style: Option<String> = None;
        let mut apply_format: Option<ExportFormat> = None;
        let mut do_new_style = false;
        let mut do_edit_style = false;
        let mut do_remove_style = false;
        let mut do_import_style = false;
        let mut do_attach_font = false;
        let mut do_clear_fonts = false;
        let mut do_preview = false;
        let mut do_save = false;
        let mut do_share = false;
        let mut do_archive = false;
        let mut do_import_archive = false;
        let mut close = false;
        let targets = self.export_targets();
        let count = targets.len();
        let can_act = !targets.is_empty();
        let mut styles = vec!["Built-in".to_string()];
        styles.extend(VIRTUAL_STYLES.iter().map(|(n, _)| n.to_string()));
        styles.extend(Self::list_styles());
        if !styles.contains(&self.export_css_name) {
            styles.push(self.export_css_name.clone());
        }
        let preview_title = self
            .sheets
            .get(self.selected_sheet)
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "Untitled".to_string());
        let preview_theme = ExportTheme::from_css(&self.export_css);
        let preview_title_family = self.preview_font(ctx, &preview_theme.title);
        let preview_body_family = self.preview_font(ctx, &preview_theme.body);
        let preview_title_size = (preview_theme.title.size_pt * 0.62).clamp(7.0, 10.0);
        let preview_body_size = (preview_theme.body.size_pt * 0.62).clamp(6.0, 8.5);
        let preview_body_text = self
            .sheets
            .get(self.selected_sheet)
            .map(|s| {
                s.content
                    .lines()
                    .map(|line| line.trim())
                    .find(|line| !line.is_empty() && !line.starts_with('#'))
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect::<String>()
            })
            .unwrap_or_default();
        let screen = ctx.viewport_rect();
        // The rail stays as long as it fits (down to 640, a wasm case);
        // the preview goes first, below 860. The popover keeps clear of the
        // window edges.
        let dropdown = screen.width() < 640.0;
        let no_preview = screen.width() < 860.0;
        let size = Vec2::new(
            (screen.width() - 40.0).clamp(660.0, 760.0),
            (screen.height() - 40.0).clamp(380.0, 640.0),
        );
        egui::Window::new("Export")
            .id(egui::Id::new("export_modal"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(screen.center() - size * 0.5)
            .fixed_size(size)
            .frame(self.modal_frame())
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                self.modal_top_bar(ui, "Export", &mut close, size.x - 8.0);
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: 32,
                        right: 32,
                        top: 18,
                        bottom: 14,
                    })
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        ui.label(
                            RichText::new("Export")
                                .size(24.0)
                                .strong()
                                .color(self.theme.text_bright()),
                        );
                        ui.label(
                            RichText::new(if count == 0 {
                                "Nothing selected to export".to_string()
                            } else if count == 1 {
                                "1 sheet selected  ·  Ariadne library".to_string()
                            } else {
                                format!("{count} sheets selected  ·  Ariadne library")
                            })
                            .size(11.5)
                            .color(self.theme.text_dim()),
                        );
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(12.0);
                        let body_h = (size.y - 250.0).max(290.0);
                        if dropdown {
                            let block_w = 396.0;
                            let body_max = (size.y - 170.0).max(160.0);
                            ScrollArea::vertical()
                                .max_height(body_max)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add_space(
                                            ((ui.available_width() - block_w) * 0.5).max(0.0),
                                        );
                                        ui.vertical(|ui| {
                                            ui.set_width(block_w);
                                            Self::dashboard_section(
                                                ui,
                                                self.theme,
                                                "STYLE",
                                            );
                                            let mut chosen: Option<String> = None;
                                            egui::ComboBox::from_id_salt(
                                                "export style narrow",
                                            )
                                            .selected_text(self.export_css_name.clone())
                                            .width(block_w)
                                            .show_ui(ui, |ui| {
                                                for name in &styles {
                                                    if ui
                                                        .selectable_label(
                                                            self.export_css_name == *name,
                                                            name,
                                                        )
                                                        .clicked()
                                                    {
                                                        chosen = Some(name.clone());
                                                    }
                                                }
                                                ui.separator();
                                                if ui.button("New style…").clicked() {
                                                    do_new_style = true;
                                                    ui.close();
                                                }
                                                if ui
                                                    .button("Edit this style…")
                                                    .clicked()
                                                {
                                                    do_edit_style = true;
                                                    ui.close();
                                                }
                                                if ui
                                                    .button("Import a .css style…")
                                                    .clicked()
                                                {
                                                    do_import_style = true;
                                                    ui.close();
                                                }
                                                if ui.button("Attach a font…").clicked() {
                                                    do_attach_font = true;
                                                    ui.close();
                                                }
                                            });
                                            if let Some(name) = chosen {
                                                apply_style = Some(name);
                                            }
                                            ui.add_space(10.0);
                                            Self::dashboard_section(
                                                ui,
                                                self.theme,
                                                "FORMAT",
                                            );
                                            for row in
                                                ExportFormat::grid_order().chunks(3)
                                            {
                                                ui.horizontal(|ui| {
                                                    for &fmt in row {
                                                        if self.export_format_card(
                                                            ui,
                                                            fmt,
                                                            self.export_format == fmt,
                                                            128.0,
                                                        ) {
                                                            apply_format = Some(fmt);
                                                        }
                                                        ui.add_space(6.0);
                                                    }
                                                });
                                                ui.add_space(8.0);
                                            }
                                            ui.horizontal(|ui| {
                                                ui.checkbox(
                                                    &mut self.handout_notes,
                                                    RichText::new(
                                                        "Handout notes  ·  include speaker notes",
                                                    )
                                                    .size(10.5),
                                                );
                                            });
                                            if !no_preview {
                                                ui.add_space(10.0);
                                                Self::dashboard_section(
                                                    ui,
                                                    self.theme,
                                                    "PREVIEW",
                                                );
                                                egui::Frame::new()
                                                    .fill(self.theme.bg_sheets())
                                                    .stroke(egui::Stroke::new(
                                                        1.0,
                                                        self.theme.bg_sheets_header(),
                                                    ))
                                                    .corner_radius(10.0)
                                                    .inner_margin(egui::Margin::symmetric(
                                                        14, 12,
                                                    ))
                                                    .show(ui, |ui| {
                                                        ui.horizontal(|ui| {
                                                            egui::Frame::new()
                                                                .fill(Color32::WHITE)
                                                                .corner_radius(4.0)
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(
                                                                        9, 9,
                                                                    ),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.set_width(118.0);
                                                                    ui.vertical(|ui| {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                &preview_title,
                                                                            )
                                                                            .font(FontId::new(
                                                                                preview_title_size,
                                                                                preview_title_family.clone(),
                                                                            ))
                                                                            .color(Color32::from_rgb(45, 42, 38)),
                                                                        );
                                                                        for width in
                                                                            [104.0, 88.0, 112.0]
                                                                        {
                                                                            let (rect, _) = ui.allocate_exact_size(
                                                                                Vec2::new(width, 3.0),
                                                                                egui::Sense::hover(),
                                                                            );
                                                                            ui.painter().rect_filled(
                                                                                rect,
                                                                                2.0,
                                                                                Color32::from_rgb(217, 208, 194),
                                                                            );
                                                                            ui.add_space(4.0);
                                                                        }
                                                                    });
                                                                });
                                                            ui.add_space(14.0);
                                                            ui.vertical(|ui| {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{}  ·  {}",
                                                                        self.export_css_name,
                                                                        self.export_format.short_label()
                                                                    ))
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(self.theme.text_bright()),
                                                                );
                                                                ui.label(
                                                                    RichText::new(
                                                                        "Preview opens a separate window with every page.",
                                                                    )
                                                                    .size(9.5)
                                                                    .color(self.theme.text_faint()),
                                                                );
                                                            });
                                                        });
                                                    });
                                            }
                                        });
                                    });
                                });
                        } else {
                        // Content 624 wide at the 660 popover: rail 168 +
                        // 14 + 3x128 + 2x6 = 598, centred in the slack.
                        let block_w = 598.0;
                        ui.horizontal(|ui| {
                            ui.add_space(((ui.available_width() - block_w) * 0.5).max(0.0));
                            ui.allocate_ui_with_layout(
                                Vec2::new(168.0, body_h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    Self::dashboard_section(ui, self.theme, "STYLE");
                                    for name in &styles {
                                        if self.export_style_row(
                                            ui,
                                            name,
                                            self.export_css_name == *name,
                                        ) {
                                            apply_style = Some(name.clone());
                                        }
                                    }
                                    ui.add_space(12.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "{}  New style",
                                                    icon::PLUS
                                                ))
                                                .size(11.0)
                                                .color(self.theme.accent()),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        do_new_style = true;
                                    }
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Built-ins open as a copy to edit.")
                                            .size(9.5)
                                            .color(self.theme.text_faint()),
                                    );
                                    ui.add_space(12.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::PENCIL_SIMPLE)
                                                        .size(15.0),
                                                )
                                                .fill(Color32::TRANSPARENT),
                                            )
                                            .on_hover_text(if self.export_css_name == "Built-in" {
                                                "Built-in cannot be edited"
                                            } else if is_reserved_style(&self.export_css_name) {
                                                "Open a customizable copy"
                                            } else {
                                                "Edit this style"
                                            })
                                            .clicked()
                                        {
                                            do_edit_style = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::DOWNLOAD_SIMPLE)
                                                        .size(15.0),
                                                )
                                                .fill(Color32::TRANSPARENT),
                                            )
                                            .on_hover_text("Import a .css style file")
                                            .clicked()
                                        {
                                            do_import_style = true;
                                        }
                                        if ui
                                            .add_enabled(
                                                !is_reserved_style(&self.export_css_name),
                                                egui::Button::new(
                                                    RichText::new(icon::TRASH).size(15.0),
                                                )
                                                .fill(Color32::TRANSPARENT),
                                            )
                                            .on_hover_text("Delete this style file")
                                            .clicked()
                                        {
                                            do_remove_style = true;
                                        }
                                        ui.label(
                                            RichText::new(if self.attached_fonts.is_empty() {
                                                "system fonts".to_string()
                                            } else {
                                                format!(
                                                    "{} attached",
                                                    self.attached_fonts.len()
                                                )
                                            })
                                            .size(9.0)
                                            .color(self.theme.text_faint()),
                                        );
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::PAPERCLIP).size(14.0),
                                                )
                                                .fill(Color32::TRANSPARENT),
                                            )
                                            .on_hover_text(
                                                "Attach a font file (.ttf, .otf, .ttc)",
                                            )
                                            .clicked()
                                        {
                                            do_attach_font = true;
                                        }
                                        if !self.attached_fonts.is_empty()
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(icon::X).size(14.0),
                                                    )
                                                    .fill(Color32::TRANSPARENT),
                                                )
                                                .on_hover_text("Clear attached fonts")
                                                .clicked()
                                        {
                                            do_clear_fonts = true;
                                        }
                                    });
                                },
                            );
                            ui.add_space(14.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), body_h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    Self::dashboard_section(ui, self.theme, "FORMAT");
                                    for row in ExportFormat::grid_order().chunks(3) {
                                        ui.horizontal(|ui| {
                                            for &fmt in row {
                                                if self.export_format_card(
                                                    ui,
                                                    fmt,
                                                    self.export_format == fmt,
                                                    128.0,
                                                ) {
                                                    apply_format = Some(fmt);
                                                }
                                                ui.add_space(6.0);
                                            }
                                        });
                                        ui.add_space(10.0);
                                    }
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut self.handout_notes,
                                            RichText::new(
                                                "Handout notes  ·  include speaker notes",
                                            )
                                            .size(10.5),
                                        );
                                    });
                                    ui.add_space(10.0);
                                    if !no_preview {
                                    Self::dashboard_section(ui, self.theme, "PREVIEW");
                                    egui::Frame::new()
                                        .fill(self.theme.bg_sheets())
                                        .stroke(egui::Stroke::new(
                                            1.0,
                                            self.theme.bg_sheets_header(),
                                        ))
                                        .corner_radius(10.0)
                                        .inner_margin(egui::Margin::symmetric(16, 14))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                egui::Frame::new()
                                                    .fill(Color32::WHITE)
                                                    .stroke(egui::Stroke::new(
                                                        1.0,
                                                        self.theme.bg_sheets_header(),
                                                    ))
                                                    .corner_radius(4.0)
                                                    .inner_margin(egui::Margin::symmetric(10, 10))
                                                    .show(ui, |ui| {
                                                        ui.set_width(158.0);
                                                        ui.vertical(|ui| {
                                                            let mut title_text =
                                                                RichText::new(&preview_title)
                                                                    .font(FontId::new(
                                                                        preview_title_size,
                                                                        preview_title_family
                                                                            .clone(),
                                                                    ))
                                                                    .color(Color32::from_rgb(
                                                                        45, 42, 38,
                                                                    ));
                                                            if preview_theme.title.bold {
                                                                title_text = title_text.strong();
                                                            }
                                                            ui.label(title_text);
                                                            if !preview_body_text.is_empty() {
                                                                ui.add_space(2.0);
                                                                ui.label(
                                                                    RichText::new(
                                                                        &preview_body_text,
                                                                    )
                                                                    .font(FontId::new(
                                                                        preview_body_size,
                                                                        preview_body_family
                                                                            .clone(),
                                                                    ))
                                                                    .color(Color32::from_rgb(
                                                                        92, 86, 76,
                                                                    )),
                                                                );
                                                            }
                                                            ui.add_space(4.0);
                                                            for width in [
                                                                146.0, 122.0, 138.0, 100.0,
                                                                142.0, 128.0,
                                                            ] {
                                                                let (rect, _) = ui
                                                                    .allocate_exact_size(
                                                                        Vec2::new(width, 4.0),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                ui.painter().rect_filled(
                                                                    rect,
                                                                    2.0,
                                                                    Color32::from_rgb(
                                                                        217, 208, 194,
                                                                    ),
                                                                );
                                                                ui.add_space(4.0);
                                                            }
                                                        });
                                                    });
                                                ui.add_space(20.0);
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}  ·  {}",
                                                            self.export_css_name,
                                                            self.export_format.short_label()
                                                        ))
                                                        .size(12.0)
                                                        .strong()
                                                        .color(self.theme.text_bright()),
                                                    );
                                                    ui.add_space(3.0);
                                                    ui.label(
                                                        RichText::new(
                                                            "The selected style applies to every page.",
                                                        )
                                                        .size(10.0)
                                                        .color(self.theme.text_faint()),
                                                    );
                                                    ui.label(
                                                        RichText::new(
                                                            "Preview opens a separate window with every page.",
                                                        )
                                                        .size(10.0)
                                                        .color(self.theme.text_faint()),
                                                    );
                                                });
                                            });
                                        });
                                    }
                                },
                            );
                        });
                        }
                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if dropdown
                                            || screen.width() < 760.0
                                        {
                                            format!("{}  Share", icon::ARCHIVE)
                                        } else {
                                            format!(
                                                "{}  Share project archive (.zip)",
                                                icon::ARCHIVE
                                            )
                                        })
                                        .size(10.5)
                                        .color(self.theme.accent()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                do_archive = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(
                                            can_act,
                                            egui::Button::new(
                                                RichText::new("Save to file")
                                                    .size(10.5)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(self.theme.accent())
                                            .min_size(Vec2::new(100.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        do_save = true;
                                    }
                                    if !no_preview {
                                        ui.add_space(6.0);
                                        if ui
                                            .add_enabled(
                                                can_act,
                                                egui::Button::new(
                                                    RichText::new("Preview").size(10.5),
                                                )
                                                .fill(self.theme.card_selected())
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    self.theme.bg_sheets_header(),
                                                ))
                                                .min_size(Vec2::new(72.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            do_preview = true;
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if ui
                                        .add_enabled(
                                            can_act,
                                            egui::Button::new(
                                                RichText::new("Open").size(10.5),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Open with the default app")
                                        .clicked()
                                    {
                                        do_share = true;
                                    }
                                },
                            );
                        });
                    });
                    // Rare enough for the wide layout; at the narrow sizes
                    // it would push the dialog past the window.
                    if screen.width() >= 760.0 {
                        ui.add_space(6.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!(
                                        "{}  Import project archive…",
                                        icon::FILE_ZIP
                                    ))
                                    .size(10.5)
                                    .color(self.theme.text_faint()),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Merge a .zip backup into this library")
                            .clicked()
                        {
                            do_import_archive = true;
                        }
                    }
                self.modal_bar_finish(ui, "Export", &mut close);
            });
        if close {
            self.show_export_popover = false;
            return;
        }
        if let Some(name) = apply_style {
            self.apply_named_style(&name);
        }
        if let Some(fmt) = apply_format {
            self.export_format = fmt;
            self.save_library();
        }
        if do_new_style {
            self.style_editor = Some(StyleEditState {
                name: String::new(),
                content: STYLE_TEMPLATE.to_string(),
                is_new: true,
            });
        }
        if do_edit_style {
            match self.export_css_name.as_str() {
                "Built-in" => {}
                name if virtual_style_css(name).is_some() => {
                    self.style_editor = Some(StyleEditState {
                        name: format!("{name} copy"),
                        content: virtual_style_css(name).unwrap_or_default().to_string(),
                        is_new: true,
                    });
                }
                name => {
                    let content = Self::styles_dir()
                        .and_then(|d| std::fs::read_to_string(d.join(format!("{name}.css"))).ok())
                        .unwrap_or_default();
                    self.style_editor = Some(StyleEditState {
                        name: name.to_string(),
                        content,
                        is_new: false,
                    });
                }
            }
        }
        if do_remove_style {
            let name = self.export_css_name.clone();
            self.remove_style(&name);
        }
        if do_import_style {
            #[cfg(feature = "dialogs")]
            self.dialogs.ask(
                craft_dialogs::FileDialog::open().filter("CSS stylesheet", &["css"]),
                PendingDialog::ImportStyle,
            );
            #[cfg(not(feature = "dialogs"))]
            {
                self.status = "Loading a style needs the dialogs feature".to_string();
            }
        }
        if do_attach_font {
            self.attach_font_file();
        }
        if do_clear_fonts {
            self.attached_fonts.clear();
            self.status = "Attached fonts cleared".to_string();
            self.save_library();
        }
        let fmt = self.export_format;
        if do_import_archive {
            self.show_export_popover = false;
            self.import_project_archive();
        } else if do_archive {
            self.save_project_archive();
            self.show_export_popover = false;
        } else if do_preview {
            self.open_preview_window(fmt);
        } else if do_save {
            self.export_format = fmt;
            self.save_library();
            self.do_export(fmt);
            self.show_export_popover = false;
        } else if do_share {
            self.share_export(fmt);
        }
    }

    /// Live export preview in a separate OS window, refreshed every frame
    /// from the current sheets and stylesheet. Save / Open / Copy act on
    /// the live content; closing happens via the window chrome or Close.
    fn show_preview_window(&mut self, ctx: &egui::Context) {
        // Browser build: eframe serves a single canvas, so second OS windows
        // don't exist. Host the same preview contents in a modal main-window
        // panel instead.
        if cfg!(target_arch = "wasm32") {
            if !self.preview_window_open {
                return;
            }
            let mut open = true;
            egui::Window::new("Export preview")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .default_size(Vec2::new(640.0, 560.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_width(560.0);
                    self.render_preview_viewport(ctx, ui);
                });
            if !open {
                self.preview_window_open = false;
                self.preview_window_placed = false;
            }
            return;
        }
        if !self.preview_window_open {
            return;
        }
        // Respect the OS close button: a closed window must not reopen.
        let closed = ctx.input(|i| {
            i.raw
                .viewports
                .get(&Self::preview_viewport_id())
                .map(|v| v.close_requested())
                .unwrap_or(false)
        });
        if closed {
            self.preview_window_open = false;
            self.preview_window_placed = false;
            return;
        }
        let fmt = self.export_format;
        let targets = self.export_targets();
        let title = if targets.is_empty() {
            "Preview".to_string()
        } else {
            format!(
                "Preview — {}.{}",
                Self::export_stem(&self.sheets, &targets),
                fmt.extension()
            )
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([660.0, 560.0])
            .with_min_inner_size([380.0, 300.0]);
        if !self.preview_window_placed {
            // Open beside the main window so the two snap side by side.
            if let Some(outer) = ctx.input(|i| i.raw.viewport().outer_rect) {
                builder = builder.with_position([outer.right() + 24.0, outer.top().max(0.0)]);
            }
            self.preview_window_placed = true;
        }
        ctx.show_viewport_immediate(Self::preview_viewport_id(), builder, |ui, _| {
            // 0.37 hands the viewport's Ui to the callback; panels hang off it.
            let vctx = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                self.render_preview_viewport(&vctx, ui);
            });
        });
    }

    /// Live export preview window contents: format/style header, actions,
    /// and the current export rendered from today's sheets and stylesheet.
    /// Everything rebuilds when the inputs change, so edits, style tweaks,
    /// and format switches show up immediately.
    fn render_preview_viewport(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let fmt = self.export_format;
        let targets = self.export_targets();
        if targets.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label("Nothing selected to export.");
            });
            return;
        }
        let docs = self.live_preview_docs(&targets);
        let css = self.export_css.clone();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} · Style: {} · {} {}",
                    fmt.label(),
                    self.export_css_name,
                    targets.len(),
                    if targets.len() == 1 {
                        "sheet"
                    } else {
                        "sheets"
                    },
                ))
                .small()
                .color(self.theme.text_dim()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    self.preview_window_open = false;
                    self.preview_window_placed = false;
                }
            });
        });
        let rendered = matches!(
            fmt,
            ExportFormat::Html | ExportFormat::Pdf | ExportFormat::Docx
        );
        if rendered && fmt != ExportFormat::Html {
            ui.label(
                RichText::new("Page breaks are estimates — check the actual export.")
                    .small()
                    .color(self.theme.text_dim()),
            );
        }
        ui.separator();
        if rendered {
            ScrollArea::vertical().show(ui, |ui| {
                self.show_rendered_preview(ctx, ui, fmt, &docs, &css);
            });
        } else if matches!(
            fmt,
            ExportFormat::Md | ExportFormat::Rtf | ExportFormat::Latex
        ) {
            // Plain text is cheap to rebuild; refresh it on content change.
            let tkey = Self::preview_cache_key(fmt, &css, &docs, 0.0);
            if self.preview_cache.text_key != Some(tkey) {
                let text = match fmt {
                    ExportFormat::Md => self.export_markdown(&targets),
                    ExportFormat::Latex => self.export_latex(&targets),
                    _ => self.export_rtf(&targets),
                };
                self.preview_cache.text = Some(text);
                self.preview_cache.text_key = Some(tkey);
            }
            let mut text = self.preview_cache.text.clone().unwrap_or_default();
            ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .interactive(false)
                        .desired_rows(20)
                        .desired_width(f32::INFINITY),
                );
            });
        } else {
            // ePub: rebuilding the whole book every frame is wasteful, so
            // only the one-line summary refreshes with the content.
            let tkey = Self::preview_cache_key(fmt, &css, &docs, 0.0);
            if self.preview_cache.text_key != Some(tkey) {
                let bytes = match fmt {
                    ExportFormat::Epub => self.export_epub_bytes(&targets),
                    _ => self.export_bytes_for(fmt, &targets).0,
                };
                self.preview_cache.summary = Some(Self::export_summary(fmt, &bytes));
                self.preview_cache.text_key = Some(tkey);
            }
            ui.label(self.preview_cache.summary.clone().unwrap_or_default());
            ui.label(
                RichText::new("Binary output cannot be shown as text.")
                    .small()
                    .color(self.theme.text_dim()),
            );
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Save…").clicked() {
                self.do_export(fmt);
            }
            if ui.button("Open").clicked() {
                self.open_export_with_default_app(fmt);
            }
            if matches!(
                fmt,
                ExportFormat::Md | ExportFormat::Html | ExportFormat::Rtf | ExportFormat::Latex
            ) && ui.button("Copy").clicked()
            {
                let targets = self.export_targets();
                if targets.is_empty() {
                    self.status = "Nothing to export".to_string();
                } else {
                    let (bytes, _) = self.export_bytes_for(fmt, &targets);
                    ctx.copy_text(String::from_utf8_lossy(&bytes).into_owned());
                    self.status = "Preview copied to the clipboard".to_string();
                }
            }
        });
    }

    /// Write the current export to a temp file and open it with the
    /// operating system's default application. Browser build: no OS handoff
    /// exists, so the export opens in a new browser tab instead.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn open_export_with_default_app(&mut self, fmt: ExportFormat) {
        let targets = self.export_targets();
        if targets.is_empty() {
            self.status = "Nothing to export".to_string();
            return;
        }
        let stem = Self::export_stem(&self.sheets, &targets);
        let filename = format!("{stem}.{}", fmt.extension());
        let (bytes, warnings) = self.export_bytes_for(fmt, &targets);
        #[cfg(target_arch = "wasm32")]
        {
            if crate::web::open_blob_new_tab(
                &filename,
                &bytes,
                crate::web::mime_for_ext(&fmt.extension()),
            ) {
                self.status = format!("Opened {filename}");
                Self::append_warnings(&mut self.status, &warnings);
            } else {
                self.status = "Could not open: the browser blocked the new tab".to_string();
            }
            return;
        }
        match self.write_temp_export(&bytes, &filename) {
            Some(path) => match Self::open_with_default_app(&path) {
                Ok(()) => {
                    self.status = format!("Opened {filename}");
                    Self::append_warnings(&mut self.status, &warnings);
                }
                Err(e) => self.status = format!("Could not open: {e}"),
            },
            None => self.status = "Could not prepare the preview".to_string(),
        }
    }
}

impl WritingApp {
    /// Prebuilt slide background palettes (from the author's Coolors
    /// page). Applying one copies all its colors into the rotating
    /// custom colors, so slides cycle through the full palette.
    const PRESENT_THEMES: [(&'static str, [&'static str; 5]); 10] = [
        (
            "Evergreen",
            ["#cad2c5", "#84a98c", "#52796f", "#354f52", "#2f3e46"],
        ),
        (
            "Rosette",
            ["#ffcdb2", "#ffb4a2", "#e5989b", "#b5838d", "#6d6875"],
        ),
        (
            "Spring",
            ["#ccd5ae", "#e9edc9", "#fefae0", "#faedcd", "#d4a373"],
        ),
        (
            "Warm",
            ["#8c1c13", "#bf4342", "#e7d7c1", "#a78a7f", "#735751"],
        ),
        (
            "Neutral",
            ["#fbfbfb", "#eee4e1", "#e7d8c9", "#e6beae", "#b2967d"],
        ),
        (
            "Lowkey",
            ["#f6bd60", "#f7ede2", "#f5cac3", "#84a59d", "#f28482"],
        ),
        (
            "Pastel",
            ["#ff99c8", "#fcf6bd", "#d0f4de", "#a9def9", "#e4c1f9"],
        ),
        (
            "Cobalt",
            ["#01161e", "#124559", "#598392", "#aec3b0", "#eff6e0"],
        ),
        (
            "Cherry Blossom",
            ["#724319", "#d88180", "#f7b1b0", "#feeac7", "#cad182"],
        ),
        (
            "Rainbow",
            ["#bd5d5d", "#f6b46e", "#f2db6b", "#629e55", "#546a8f"],
        ),
    ];
}

impl WritingApp {
    /// Paint a drag ghost following the pointer, in the tooltip layer.
    /// A floating [`egui::Area`] is used (rather than a scoped child ui)
    /// so the ghost takes no space in the list itself. Drawn
    /// semi-transparent so the drop target stays visible underneath it.
    /// Call only while egui reports the widget as being dragged.
    /// Floating drag preview. The area gets its own id namespace: sharing
    /// the row's interact id here once panicked egui ("widget changed
    /// layer_id") because the same id ended up registered on both the
    /// content layer and the tooltip layer within one frame.
    fn drag_ghost(ui: &mut egui::Ui, id: egui::Id, render: impl FnOnce(&mut egui::Ui)) {
        if let Some(pointer_pos) = ui.ctx().pointer_interact_pos() {
            egui::Area::new(id.with("ghost"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer_pos)
                .pivot(egui::Align2::CENTER_CENTER)
                .show(ui.ctx(), |ui| {
                    ui.multiply_opacity(0.55);
                    render(ui);
                });
        }
    }

    /// One headerbar icon slot. Every toolbar icon gets the same fixed
    /// box, so the bar keeps a constant height and icon positions never
    /// shift when sidebar zones appear or disappear.
    fn header_button(ui: &mut egui::Ui, label: RichText) -> egui::Response {
        ui.add_sized(Vec2::new(28.0, 28.0), egui::Button::new(label).frame(false))
    }

    /// Words in the current selection: the same sheets the editor and the
    /// status bar count.
    fn selection_words(&self) -> usize {
        self.export_targets()
            .iter()
            .map(|i| self.sheet_metrics(*i).0)
            .sum()
    }

    /// Fraction of the word goal reached, or `None` when no goal is set.
    /// Over-goal progress reports above 1.0 so the caller can celebrate.
    #[cfg_attr(not(test), allow(dead_code))]
    fn goal_progress(&self) -> Option<f32> {
        if self.word_goal == 0 {
            None
        } else {
            Some(self.selection_words() as f32 / self.word_goal as f32)
        }
    }

    /// Commit the sidebar's goal draft as the new word target. Returns
    /// true when the draft parsed to 1 or more words; anything else
    /// leaves the goal alone and explains why in the status line.
    fn commit_goal_draft(&mut self) -> bool {
        match self.goal_draft.trim().parse::<u32>() {
            Ok(n) if n >= 1 => {
                self.word_goal = n;
                self.goal_draft = n.to_string();
                self.save_library();
                self.status = format!("Writing goal set: {n} words");
                true
            }
            _ => {
                self.status = "Enter a word count of 1 or more".to_string();
                false
            }
        }
    }

    /// Total editable words in the library, excluding trash and material.
    fn total_library_words(&self) -> u64 {
        let indices: Vec<usize> = self
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.trashed && !s.material)
            .map(|(i, _)| i)
            .collect();
        indices
            .into_iter()
            .map(|i| self.sheet_metrics(i).0 as u64)
            .sum()
    }

    /// Re-baseline the daily word counter after a change that adds or
    /// removes text without typing (trash/restore, material toggles, sync
    /// merges, imports), so those words are not recorded as "written today".
    fn reset_word_baseline(&mut self) {
        self.last_counted_words = Some(self.total_library_words());
    }

    /// UTC date key (`YYYY-MM-DD`) used by the daily metric store.
    fn today_key() -> String {
        let (year, month, day) = Self::local_today_parts();
        format!("{year:04}-{month:02}-{day:02}")
    }

    /// Today's calendar date in the user's local timezone. Daily goals and
    /// streaks must roll over at local midnight, not UTC (a UTC key moved
    /// the writing day at 17:00 for US-Pacific users).
    fn local_today_parts() -> (i64, u32, u32) {
        #[cfg(target_arch = "wasm32")]
        {
            let date = js_sys::Date::new_0();
            (
                date.get_full_year() as i64,
                date.get_month() as u32 + 1,
                date.get_date() as u32,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // jiff reads the operating system's local timezone.
            let today = jiff::Zoned::now().date();
            (
                today.year() as i64,
                today.month() as u32,
                today.day() as u32,
            )
        }
    }

    /// Local day index (days since 1970-01-01), for the 14-day chart and
    /// deadline countdown.
    fn local_today_day() -> i64 {
        let (year, month, day) = Self::local_today_parts();
        days_from_civil(year, month, day)
    }

    /// Words written today (positive deltas only).
    fn today_daily_words(&self) -> u64 {
        self.daily_words
            .get(&Self::today_key())
            .copied()
            .unwrap_or(0)
    }

    /// Turn library-word growth into a daily words-written delta. Runs at
    /// most once a second; deletions lower the baseline without erasing
    /// earlier progress. Saves the store periodically while writing.
    fn maybe_track_daily_words(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now - self.last_metrics_tick < 1.0 {
            return;
        }
        self.last_metrics_tick = now;
        let current = self.total_library_words();
        if let Some(previous) = self.last_counted_words {
            if current > previous {
                let delta = current - previous;
                let key = Self::today_key();
                *self.daily_words.entry(key).or_insert(0) += delta;
                if now - self.last_metrics_save >= 30.0 {
                    self.last_metrics_save = now;
                    self.save_library();
                }
            }
        }
        self.last_counted_words = Some(current);
        if self.last_metrics_save == 0.0 {
            self.last_metrics_save = now;
        }
    }

    /// Whole days from today to the deadline (negative = past).
    fn deadline_days_left(&self) -> Option<i64> {
        let deadline = self.deadline?;
        let secs = deadline.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        let deadline_day = secs.div_euclid(86_400);
        Some(deadline_day - Self::local_today_day())
    }

    /// Words per day needed to hit the deadline target.
    fn required_daily_words(&self) -> Option<u64> {
        let target = self.deadline_target as u64;
        if target == 0 {
            return None;
        }
        let remaining = target.saturating_sub(self.total_library_words());
        let days = self.deadline_days_left().unwrap_or(0).max(1) as u64;
        Some(remaining.div_ceil(days))
    }

    /// True while the right-hand sheet dashboard is showing, regardless of
    /// which tab (overview, review, or history) is active.
    fn dashboard_open(&self) -> bool {
        self.goals_visible || self.grammar.style_visible || self.history_open
    }

    /// Close every dashboard tab.
    fn close_dashboard(&mut self) {
        self.goals_visible = false;
        self.grammar.style_visible = false;
        self.history_open = false;
        self.save_library();
    }

    /// Switch to the overview tab, seeding the goal field when the panel
    /// opens from a keyboard shortcut or palette command.
    fn open_dashboard_overview(&mut self) {
        self.goals_visible = true;
        self.grammar.style_visible = false;
        self.history_open = false;
        if self.goal_draft.trim().is_empty() && self.word_goal > 0 {
            self.goal_draft = self.word_goal.to_string();
        }
        self.save_library();
    }

    fn dashboard_section(ui: &mut egui::Ui, theme: ResolvedTheme, text: &str) {
        ui.label(
            RichText::new(text)
                .size(9.5)
                .strong()
                .color(theme.text_faint()),
        );
        ui.add_space(4.0);
    }

    fn dashboard_card(ui: &mut egui::Ui, theme: ResolvedTheme, add: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .outer_margin(egui::Margin {
                left: 0,
                right: 0,
                top: 3,
                bottom: 3,
            })
            .show(ui, add);
    }

    fn dashboard_stat(ui: &mut egui::Ui, theme: ResolvedTheme, label: &str, value: String) {
        ui.label(RichText::new(label).size(9.5).color(theme.text_faint()));
        ui.label(
            RichText::new(value)
                .size(12.0)
                .strong()
                .color(theme.text_bright()),
        );
    }

    /// The unified right sidebar: a header, three tabs, and the selected
    /// sheet's overview, review, or history.
    fn show_dashboard_sidebar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme;
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Sheet details")
                    .size(14.5)
                    .strong()
                    .color(theme.text_bright()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(icon::X).size(13.0).color(theme.text_faint()),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Close dashboard")
                    .clicked()
                {
                    close = true;
                }
            });
        });
        let sel = self.grammar_focused_sheet();
        if let Some(sel) = sel {
            if let Some(sheet) = self.sheets.get(sel) {
                let title = Self::inferred_title(&sheet.content);
                let group = sheet
                    .group
                    .and_then(|g| self.groups.get(g))
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| sheet.section.title().to_string());
                let at = sheet
                    .modified
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ui.label(
                    RichText::new(title)
                        .size(15.5)
                        .strong()
                        .color(theme.text_bright()),
                );
                ui.label(
                    RichText::new(format!(
                        "{group} · edited {}",
                        Self::snapshot_age(Self::now_secs(), at)
                    ))
                    .size(10.5)
                    .color(theme.text_faint()),
                );
            }
        }
        ui.add_space(7.0);
        ui.horizontal(|ui| {
            let tabs = [(0u8, "Overview"), (1u8, "Review"), (2u8, "History")];
            let width = ((ui.available_width() - 8.0) / 3.0).max(70.0);
            for (id, label) in tabs {
                let active = (id == 0 && self.goals_visible)
                    || (id == 1 && self.grammar.style_visible)
                    || (id == 2 && self.history_open);
                let response = ui.add_sized(
                    [width, 30.0],
                    egui::Button::new(RichText::new(label).size(10.5).color(if active {
                        theme.accent()
                    } else {
                        theme.text_dim()
                    }))
                    .frame(active)
                    .fill(if active {
                        theme.accent_soft()
                    } else {
                        Color32::TRANSPARENT
                    }),
                );
                if response.clicked() {
                    match id {
                        0 => self.open_dashboard_overview(),
                        1 => {
                            self.grammar.style_visible = true;
                            self.goals_visible = false;
                            self.history_open = false;
                            self.save_library();
                        }
                        _ => {
                            self.history_open = true;
                            self.goals_visible = false;
                            self.grammar.style_visible = false;
                            self.save_library();
                        }
                    }
                }
            }
        });
        ui.separator();
        if self.goals_visible {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.show_dashboard_overview(ui, sel);
                });
        } else if self.grammar.style_visible {
            self.show_style_sidebar(ui);
        } else if self.history_open {
            if let Some(sel) = sel {
                self.show_history_sidebar(ui, sel);
            }
        }
        if close {
            self.close_dashboard();
        }
    }

    /// Overview tab: writing goal, outline, sheet facts, review, history.
    fn show_dashboard_overview(&mut self, ui: &mut egui::Ui, sel: Option<usize>) {
        let theme = self.theme;
        let Some(sel) = sel else {
            ui.label(
                RichText::new("No sheet open.")
                    .small()
                    .color(theme.text_dim()),
            );
            return;
        };
        let sheet = match self.sheets.get(sel) {
            Some(sheet) => sheet,
            None => return,
        };
        let (words, chars) = self.sheet_metrics(sel);
        let media = sheet
            .content
            .lines()
            .filter(|line| Self::is_image_line(line.trim()))
            .count();
        let goal = self.word_goal;
        let selection_words = self.selection_words();

        Self::dashboard_section(ui, theme, "WRITING GOAL");
        Self::dashboard_card(ui, theme, |ui| {
            let progress = if goal == 0 {
                0.0
            } else {
                selection_words as f32 / goal as f32
            };
            ui.horizontal(|ui| {
                let label = if goal == 0 {
                    "—".to_string()
                } else {
                    format!("{:.0}%", (progress * 100.0).round())
                };
                let faint = theme.text_faint();
                let track = Color32::from_rgba_unmultiplied(
                    faint.r(),
                    faint.g(),
                    faint.b(),
                    if theme.dark { 80 } else { 45 },
                );
                Self::progress_ring(
                    ui,
                    58.0,
                    progress,
                    &label,
                    if goal == 0 { "" } else { "of goal" },
                    theme.accent(),
                    track,
                    theme.text_bright(),
                    theme.text_faint(),
                );
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    if goal == 0 {
                        ui.label(
                            RichText::new("No target yet")
                                .size(12.0)
                                .strong()
                                .color(theme.text_bright()),
                        );
                        ui.label(
                            RichText::new("Set a word target below.")
                                .size(10.0)
                                .color(theme.text_faint()),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("{selection_words} of {goal} words"))
                                .size(12.0)
                                .strong()
                                .color(theme.text_bright()),
                        );
                        let remaining = goal.saturating_sub(selection_words as u32);
                        ui.label(
                            RichText::new(if remaining == 0 {
                                "Goal reached".to_string()
                            } else {
                                format!("{remaining} to go")
                            })
                            .size(10.0)
                            .color(theme.text_faint()),
                        );
                        ui.add_space(3.0);
                        ui.add(
                            egui::ProgressBar::new(progress.clamp(0.0, 1.0))
                                .desired_width(150.0)
                                .desired_height(4.0),
                        );
                    }
                });
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Target").size(10.0).color(theme.text_faint()));
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut self.goal_draft)
                        .hint_text(if goal == 0 {
                            "e.g. 50000"
                        } else {
                            "New target"
                        })
                        .desired_width(74.0),
                )
                .on_hover_text("Word target for the current selection");
            let commit = ui.small_button("Set").clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if commit {
                self.commit_goal_draft();
            }
            if goal > 0
                && ui
                    .small_button("Clear")
                    .on_hover_text("Remove the word goal")
                    .clicked()
            {
                self.word_goal = 0;
                self.goal_draft.clear();
                self.save_library();
                self.status = "Writing goal cleared".to_string();
            }
        });
        // Daily goal: separate from the selection target above.
        let daily_today = self.today_daily_words();
        let daily_goal = self.daily_goal;
        let daily_draft_id = egui::Id::new("dashboard-daily-goal-draft");
        let mut daily_draft = ui.data(|d| {
            d.get_temp::<String>(daily_draft_id).unwrap_or_else(|| {
                if daily_goal == 0 {
                    String::new()
                } else {
                    daily_goal.to_string()
                }
            })
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Daily").size(10.0).color(theme.text_faint()));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut daily_draft)
                    .hint_text("e.g. 500")
                    .desired_width(70.0),
            );
            let commit = ui.small_button("Set").clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if commit {
                if let Ok(n) = daily_draft.trim().parse::<u32>() {
                    self.daily_goal = n;
                    self.save_library();
                    self.status = if n == 0 {
                        "Daily goal cleared".to_string()
                    } else {
                        format!("Daily goal set: {n} words")
                    };
                } else {
                    self.status = "Enter a daily word count".to_string();
                }
            }
            if daily_goal > 0 && ui.small_button("Clear").clicked() {
                self.daily_goal = 0;
                daily_draft.clear();
                self.save_library();
                self.status = "Daily goal cleared".to_string();
            }
        });
        ui.data_mut(|d| d.insert_temp(daily_draft_id, daily_draft));
        if daily_goal > 0 {
            let progress = (daily_today as f32 / daily_goal as f32).clamp(0.0, 1.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_width(180.0)
                    .desired_height(4.0)
                    .text(RichText::new(format!("{daily_today} / {daily_goal} today")).size(9.0)),
            );
        } else {
            ui.label(
                RichText::new(format!("{daily_today} words today"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "DEADLINE");
        let days_left = self.deadline_days_left();
        let required = self.required_daily_words();
        let total_words = self.total_library_words();
        Self::dashboard_card(ui, theme, |ui| {
            match self.deadline {
                Some(at) => {
                    let date = format_created_date(at);
                    let when = match days_left {
                        Some(d) if d < 0 => format!("passed {} days ago", -d),
                        Some(0) => "due today".to_string(),
                        Some(1) => "1 day left".to_string(),
                        Some(d) => format!("{d} days left"),
                        None => String::new(),
                    };
                    ui.label(
                        RichText::new(format!("{date} · {when}"))
                            .size(11.5)
                            .color(theme.text_bright()),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("No deadline set")
                            .size(10.5)
                            .color(theme.text_faint()),
                    );
                }
            }
            if self.deadline_target > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} of {} words",
                        Self::thousands(total_words as usize),
                        Self::thousands(self.deadline_target as usize)
                    ))
                    .size(9.5)
                    .color(theme.text_faint()),
                );
            }
            if let Some(required) = required {
                ui.label(
                    RichText::new(format!("Need {required} words/day to finish"))
                        .size(9.5)
                        .color(if days_left.is_some_and(|d| d < 0) {
                            theme.grammar_issue()
                        } else {
                            theme.accent()
                        }),
                );
            }
        });
        let date_draft_id = egui::Id::new("dashboard-deadline-date-draft");
        let target_draft_id = egui::Id::new("dashboard-deadline-target-draft");
        let mut date_draft = ui.data(|d| {
            d.get_temp::<String>(date_draft_id)
                .unwrap_or_else(|| self.deadline.map(format_created_date).unwrap_or_default())
        });
        let mut target_draft = ui.data(|d| {
            d.get_temp::<String>(target_draft_id).unwrap_or_else(|| {
                if self.deadline_target == 0 {
                    String::new()
                } else {
                    self.deadline_target.to_string()
                }
            })
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Due").size(10.0).color(theme.text_faint()));
            ui.add(
                egui::TextEdit::singleline(&mut date_draft)
                    .hint_text("YYYY-MM-DD")
                    .desired_width(92.0),
            );
            ui.label(RichText::new("Target").size(10.0).color(theme.text_faint()));
            ui.add(
                egui::TextEdit::singleline(&mut target_draft)
                    .hint_text("80000")
                    .desired_width(62.0),
            );
            if ui.small_button("Set").clicked() {
                match parse_created_date(&date_draft) {
                    Some(at) => {
                        self.deadline = Some(at);
                        self.deadline_target = target_draft.trim().parse::<u32>().unwrap_or(0);
                        self.save_library();
                        self.status = format!(
                            "Deadline set: {} ({} words)",
                            format_created_date(at),
                            Self::thousands(self.deadline_target as usize)
                        );
                    }
                    None => self.status = "Enter a due date as YYYY-MM-DD".to_string(),
                }
            }
            if self.deadline.is_some() && ui.small_button("Clear").clicked() {
                self.deadline = None;
                self.deadline_target = 0;
                date_draft.clear();
                target_draft.clear();
                self.save_library();
                self.status = "Deadline cleared".to_string();
            }
        });
        ui.data_mut(|d| {
            d.insert_temp(date_draft_id, date_draft);
            d.insert_temp(target_draft_id, target_draft);
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "WRITING HISTORY");
        let today_day = Self::local_today_day();
        let series: Vec<(String, u64)> = (0..14)
            .rev()
            .map(|offset| {
                let (y, m, d) = civil_from_days(today_day - offset);
                let key = format!("{y:04}-{m:02}-{d:02}");
                let words = self.daily_words.get(&key).copied().unwrap_or(0);
                (key, words)
            })
            .collect();
        let max = series.iter().map(|(_, n)| *n).max().unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            if max == 0 {
                ui.label(
                    RichText::new("Write a little to start the chart.")
                        .size(10.0)
                        .color(theme.text_faint()),
                );
                return;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (key, words) in &series {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(12.0, 46.0), egui::Sense::hover());
                    let ratio = *words as f32 / max as f32;
                    let h = (ratio * rect.height()).max(if *words > 0 { 2.0 } else { 0.0 });
                    if h > 0.0 {
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - h),
                            rect.max,
                        );
                        ui.painter().rect_filled(bar, 2.0, theme.accent());
                    } else {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(rect.left(), rect.bottom() - 1.0),
                                rect.max,
                            ),
                            1.0,
                            theme.text_faint(),
                        );
                    }
                    resp.on_hover_text(format!("{key}: {words} words"));
                }
            });
            ui.label(
                RichText::new(format!(
                    "{} words today · peak {}",
                    series.last().map(|(_, n)| *n).unwrap_or(0),
                    Self::thousands(max as usize)
                ))
                .size(9.5)
                .color(theme.text_faint()),
            );
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "STRUCTURE");
        let entries = self
            .sheets
            .get(sel)
            .map(|s| Self::outline_entries(&s.content))
            .unwrap_or_default();
        Self::dashboard_card(ui, theme, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(icon::LIST_BULLETS)
                        .size(13.0)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Outline")
                        .size(12.0)
                        .color(theme.text_bright()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(entries.len().to_string())
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                });
            });
            if entries.is_empty() {
                ui.label(
                    RichText::new("No headings yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                let mut jump: Option<(usize, usize)> = None;
                for entry in entries.iter().take(5) {
                    ui.horizontal(|ui| {
                        ui.add_space((entry.level.saturating_sub(1) as f32) * 10.0);
                        ui.label(
                            RichText::new(format!("H{}", entry.level))
                                .size(8.5)
                                .color(theme.text_faint()),
                        );
                        let response = ui.add(
                            egui::Button::new(
                                RichText::new(&entry.title)
                                    .size(11.0)
                                    .color(theme.text_main()),
                            )
                            .frame(false),
                        );
                        if response.clicked() {
                            jump = Some((sel, entry.offset));
                        }
                    });
                }
                if entries.len() > 5 {
                    ui.label(
                        RichText::new(format!("+{} more", entries.len() - 5))
                            .size(9.5)
                            .color(theme.text_faint()),
                    );
                }
                if let Some((sheet, offset)) = jump {
                    self.jump_to_offset(ui.ctx(), sheet, offset);
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "DETAILS");
        let created_at = self.sheet_created(sel);
        let modified_at = self
            .sheets
            .get(sel)
            .map(|s| {
                s.modified
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let created_secs = created_at
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let created = Self::snapshot_age(Self::now_secs(), created_secs);
        let modified = Self::snapshot_age(Self::now_secs(), modified_at);
        let mut corrected_created: Option<SystemTime> = None;
        Self::dashboard_card(ui, theme, |ui| {
            ui.columns(2, |cols| {
                Self::dashboard_stat(&mut cols[0], theme, "Words", Self::thousands(words));
                Self::dashboard_stat(&mut cols[0], theme, "Characters", Self::thousands(chars));
                Self::dashboard_stat(
                    &mut cols[1],
                    theme,
                    "Reading",
                    format!("{} min", Self::reading_minutes(words)),
                );
                Self::dashboard_stat(&mut cols[1], theme, "Media", media.to_string());
            });
            ui.add_space(5.0);
            ui.label(
                RichText::new(format!("Created {created}"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
            ui.label(
                RichText::new(format!("Edited {modified}"))
                    .size(9.5)
                    .color(theme.text_faint()),
            );
            let edit_id = egui::Id::new(("created-edit-open", sel));
            let draft_id = egui::Id::new(("created-edit-draft", sel));
            let mut editing = ui.data(|d| d.get_temp::<bool>(edit_id).unwrap_or(false));
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Correct created date")
                            .size(9.5)
                            .color(theme.accent()),
                    )
                    .frame(false),
                )
                .on_hover_text("Set when this sheet was created (YYYY-MM-DD)")
                .clicked()
            {
                editing = !editing;
                ui.data_mut(|d| d.insert_temp(edit_id, editing));
                if editing {
                    ui.data_mut(|d| {
                        d.insert_temp(draft_id, format_created_date(created_at));
                    });
                }
            }
            if editing {
                let mut draft = ui.data(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut draft)
                            .hint_text("YYYY-MM-DD")
                            .desired_width(105.0),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.small_button("Save").clicked() || enter {
                        if let Some(at) = parse_created_date(&draft) {
                            corrected_created = Some(at);
                            ui.data_mut(|d| d.insert_temp(edit_id, false));
                        }
                    }
                    if ui.small_button("Cancel").clicked() {
                        ui.data_mut(|d| d.insert_temp(edit_id, false));
                    }
                });
                ui.data_mut(|d| d.insert_temp(draft_id, draft));
            }
        });
        if let Some(at) = corrected_created {
            self.set_sheet_created(sel, at);
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "KEYWORDS");
        let draft_id = egui::Id::new(("dashboard-keyword-draft", sel));
        let mut draft = ui.data_mut(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
        let mut add_keyword: Option<String> = None;
        let mut remove_keyword: Option<String> = None;
        let mut open_keyword_manager = false;
        Self::dashboard_card(ui, theme, |ui| {
            ui.horizontal(|ui| {
                let total = self.keyword_counts().len();
                if total > 0 {
                    ui.label(
                        RichText::new(format!("{total} in library"))
                            .size(10.0)
                            .color(theme.text_faint()),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Manage…")
                        .on_hover_text("Rename, merge, color, or delete keywords")
                        .clicked()
                    {
                        open_keyword_manager = true;
                    }
                });
            });
            let keywords = self
                .sheets
                .get(sel)
                .map(|s| s.keywords.clone())
                .unwrap_or_default();
            if keywords.is_empty() {
                ui.label(
                    RichText::new("No keywords yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for keyword in &keywords {
                        let color = self
                            .keyword_styles
                            .get(&keyword.to_lowercase())
                            .and_then(|s| s.color.as_deref())
                            .and_then(Self::present_color_from_hex)
                            .unwrap_or(theme.accent());
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(
                                color.r(),
                                color.g(),
                                color.b(),
                                38,
                            ))
                            .corner_radius(10.0)
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(keyword)
                                            .size(10.2)
                                            .color(readable_group_color(color, theme.bg_sheets())),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×")
                                                    .size(10.0)
                                                    .color(theme.text_faint()),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Remove keyword")
                                        .clicked()
                                    {
                                        remove_keyword = Some(keyword.clone());
                                    }
                                });
                            });
                    }
                });
            }
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .hint_text("Add keyword")
                        .desired_width(130.0),
                );
                let submit = ui.small_button("Add").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if submit && !draft.trim().is_empty() {
                    add_keyword = Some(draft.trim().to_string());
                }
            });
        });
        let keywords_changed = add_keyword.is_some() || remove_keyword.is_some();
        if open_keyword_manager {
            self.keywords_open = true;
        }
        if let Some(keyword) = add_keyword {
            let keyword = keyword.to_lowercase();
            let deduped = self
                .sheets
                .get(sel)
                .map(|s| s.keywords.iter().any(|k| k.eq_ignore_ascii_case(&keyword)))
                .unwrap_or(false);
            if !deduped {
                if let Some(sheet) = self.sheets.get_mut(sel) {
                    sheet.keywords.push(keyword);
                    sheet.modified = SystemTime::now();
                }
                self.save_library();
            }
        }
        if let Some(keyword) = remove_keyword {
            if let Some(sheet) = self.sheets.get_mut(sel) {
                sheet.keywords.retain(|k| !k.eq_ignore_ascii_case(&keyword));
                sheet.modified = SystemTime::now();
            }
            self.save_library();
        }
        if keywords_changed {
            draft.clear();
        }
        ui.data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "MEDIA");
        let media: Vec<(String, String)> = self
            .sheets
            .get(sel)
            .map(|s| {
                s.content
                    .lines()
                    .filter_map(|line| Self::parse_image_ref(line.trim()))
                    .take(6)
                    .collect()
            })
            .unwrap_or_default();
        let thumbs: Vec<Option<egui::TextureHandle>> = media
            .iter()
            .map(|(_, src)| self.export_preview_texture(ui.ctx(), src))
            .collect();
        Self::dashboard_card(ui, theme, |ui| {
            if media.is_empty() {
                ui.label(
                    RichText::new("No images in this sheet yet.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Paste or drop an image to attach it.")
                        .size(9.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for ((alt, _src), texture) in media.iter().zip(thumbs.iter()) {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(58.0, 58.0), egui::Sense::hover());
                        match texture {
                            Some(texture) => {
                                let size = Vec2::splat(52.0);
                                let image_rect = egui::Rect::from_center_size(rect.center(), size);
                                ui.painter().image(
                                    texture.id(),
                                    image_rect,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                            }
                            None => {
                                ui.painter().rect_filled(
                                    rect.shrink(3.0),
                                    6.0,
                                    theme.bg_sheets_header(),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    icon::IMAGE,
                                    FontId::proportional(18.0),
                                    theme.text_faint(),
                                );
                            }
                        }
                        let label = if alt.trim().is_empty() {
                            "Image"
                        } else {
                            alt.as_str()
                        };
                        resp.on_hover_text(label);
                    }
                });
                if media.len() >= 6 {
                    ui.label(
                        RichText::new("First 6 images shown")
                            .size(9.0)
                            .color(theme.text_faint()),
                    );
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "BACKLINKS");
        let backlinks = self.backlinks_for(sel);
        let mut open_backlink: Option<usize> = None;
        Self::dashboard_card(ui, theme, |ui| {
            if backlinks.is_empty() {
                ui.label(
                    RichText::new("No other sheet links here yet.")
                        .size(10.0)
                        .color(theme.text_faint()),
                );
                ui.label(
                    RichText::new("Copy a heading link from the outline to start a web of links.")
                        .size(9.0)
                        .color(theme.text_faint()),
                );
            } else {
                for (source, text) in &backlinks {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(icon::ARROW_BEND_UP_RIGHT)
                                .size(10.0)
                                .color(theme.text_faint()),
                        );
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(text).size(10.5).color(theme.accent()),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            open_backlink = Some(*source);
                        }
                    });
                }
            }
        });
        if let Some(source) = open_backlink {
            self.select_single_sheet(source);
        }
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "REVIEW");
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let style_count = Self::grammar_style_issues(&self.grammar, sel).len();
        let other_count = self
            .grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind != grammar::IssueKind::Style)
                    .count()
            })
            .unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            if !self.grammar.enabled {
                ui.label(
                    RichText::new("Checking is off in Settings.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else if style_count == 0 && other_count == 0 {
                ui.label(
                    RichText::new("No suggestions. Clear, concise prose.")
                        .size(10.5)
                        .color(theme.text_faint()),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} style · {} spelling & grammar",
                            style_count, other_count
                        ))
                        .size(10.5)
                        .color(theme.text_main()),
                    );
                });
                ui.add_space(2.0);
                if ui
                    .small_button("Open review")
                    .on_hover_text("See every suggestion in this sheet")
                    .clicked()
                {
                    self.grammar.style_visible = true;
                    self.goals_visible = false;
                    self.history_open = false;
                    self.save_library();
                }
            }
        });
        ui.add_space(12.0);

        Self::dashboard_section(ui, theme, "HISTORY");
        let count = self.history.get(&sel).map(|l| l.len()).unwrap_or(0);
        Self::dashboard_card(ui, theme, |ui| {
            let flashed = Self::snapshot_flashed(ui, sel);
            if flashed {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            }
            ui.horizontal(|ui| {
                let label = if flashed {
                    "Saved just now".to_string()
                } else if count == 0 {
                    "No snapshots yet".to_string()
                } else if count == 1 {
                    "1 snapshot".to_string()
                } else {
                    format!("{count} snapshots")
                };
                ui.label(RichText::new(label).size(10.5).color(if flashed {
                    Color32::from_rgb(0x4f, 0x8b, 0x57)
                } else {
                    theme.text_main()
                }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Open").clicked() {
                        self.history_open = true;
                        self.goals_visible = false;
                        self.grammar.style_visible = false;
                        self.save_library();
                    }
                    if ui
                        .small_button(if flashed { "Saved" } else { "Snapshot" })
                        .on_hover_text("Save a version right now")
                        .clicked()
                    {
                        let added = self.snapshot_sheet_now(sel);
                        ui.data_mut(|d| {
                            d.insert_temp(Self::snapshot_flash_id(sel), Self::now_secs())
                        });
                        self.status = if added {
                            "Snapshot saved".to_string()
                        } else {
                            "No changes since the last snapshot; timestamp refreshed".to_string()
                        };
                    }
                });
            });
        });
    }

    /// Library-wide keyword occurrence counts, keyed by lowercased text.
    fn keyword_counts(&self) -> std::collections::BTreeMap<String, usize> {
        let mut counts = std::collections::BTreeMap::new();
        for sheet in &self.sheets {
            for keyword in &sheet.keywords {
                *counts.entry(keyword.to_lowercase()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// Replace (or delete, when `to` is `None`) one keyword across every
    /// sheet. Returns how many sheets changed.
    fn replace_keyword_in_sheets(&mut self, from: &str, to: Option<&str>) -> usize {
        let from = from.trim().to_lowercase();
        let to = to
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty() && t != &from);
        let now = SystemTime::now();
        let mut changed_sheets = 0;
        for sheet in &mut self.sheets {
            let mut changed = false;
            let mut out: Vec<String> = Vec::new();
            for keyword in std::mem::take(&mut sheet.keywords) {
                if keyword.eq_ignore_ascii_case(&from) {
                    changed = true;
                    if let Some(target) = &to {
                        if !out.iter().any(|k| k.eq_ignore_ascii_case(target)) {
                            out.push(target.clone());
                        }
                    }
                } else if !out.iter().any(|k| k.eq_ignore_ascii_case(&keyword)) {
                    out.push(keyword);
                }
            }
            sheet.keywords = out;
            if changed {
                sheet.modified = now;
                changed_sheets += 1;
            }
        }
        changed_sheets
    }

    fn rename_keyword(&mut self, from: &str, to: &str) {
        let from = from.trim().to_lowercase();
        let to = to.trim().to_lowercase();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&from, Some(&to));
        // Keep the target's existing color/favorite when both exist.
        if let Some(mut style) = self.keyword_styles.remove(&from) {
            style.modified = SystemTime::now();
            self.keyword_styles.entry(to.clone()).or_insert(style);
        }
        self.status = format!(
            "Renamed keyword to “{to}” in {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    fn merge_keyword(&mut self, from: &str, into: &str) {
        let from = from.trim().to_lowercase();
        let into = into.trim().to_lowercase();
        if from.is_empty() || into.is_empty() || from == into {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&from, Some(&into));
        self.keyword_styles.remove(&from);
        self.status = format!(
            "Merged “{from}” into “{into}” across {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    fn delete_keyword(&mut self, keyword: &str) {
        let keyword = keyword.trim().to_lowercase();
        if keyword.is_empty() {
            return;
        }
        let changed = self.replace_keyword_in_sheets(&keyword, None);
        self.keyword_styles.remove(&keyword);
        self.status = format!(
            "Deleted keyword from {changed} {}",
            if changed == 1 { "sheet" } else { "sheets" }
        );
        self.save_library();
    }

    fn set_keyword_color(&mut self, keyword: &str, color: Option<String>) {
        let keyword = keyword.trim().to_lowercase();
        let style = self.keyword_styles.entry(keyword).or_default();
        style.color = color;
        style.modified = SystemTime::now();
        self.save_library();
    }

    fn toggle_keyword_favorite(&mut self, keyword: &str) {
        let keyword = keyword.trim().to_lowercase();
        let entry = self.keyword_styles.entry(keyword).or_default();
        entry.favorite = !entry.favorite;
        entry.modified = SystemTime::now();
        self.save_library();
    }

    /// Library-wide keyword manager: rename, merge, delete, color, favorite,
    /// and filter. Works on every sheet at once, so tags stay consistent.
    fn show_keyword_manager(&mut self, ctx: &egui::Context) {
        if !self.keywords_open {
            return;
        }
        enum KeywordAction {
            Color(String, Option<String>),
            Favorite(String),
            Rename(String, String),
            Merge(String, String),
            Delete(String),
        }
        let counts = self.keyword_counts();
        let mut open = true;
        let mut action: Option<KeywordAction> = None;
        let filter_id = egui::Id::new("keyword-manager-filter");
        let edit_id = egui::Id::new("keyword-manager-edit");
        let edit_draft_id = egui::Id::new("keyword-manager-edit-draft");
        let merge_id = egui::Id::new("keyword-manager-merge");
        let merge_draft_id = egui::Id::new("keyword-manager-merge-draft");
        egui::Window::new("Keywords")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(560.0, 520.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                let mut filter = ui.data(|d| d.get_temp::<String>(filter_id).unwrap_or_default());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("All keywords in this library")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut filter)
                                .hint_text("Filter")
                                .desired_width(140.0),
                        );
                    });
                });
                ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
                ui.separator();
                if counts.is_empty() {
                    ui.label(
                        RichText::new("No keywords yet. Add them from a sheet's Overview.")
                            .small()
                            .color(self.theme.text_faint()),
                    );
                    return;
                }
                let needle = filter.trim().to_lowercase();
                let mut rows: Vec<(String, usize)> = counts
                    .into_iter()
                    .filter(|(k, _)| needle.is_empty() || k.contains(&needle))
                    .collect();
                rows.sort_by(|a, b| {
                    let fav_a = self
                        .keyword_styles
                        .get(&a.0)
                        .map(|s| s.favorite)
                        .unwrap_or(false);
                    let fav_b = self
                        .keyword_styles
                        .get(&b.0)
                        .map(|s| s.favorite)
                        .unwrap_or(false);
                    fav_b.cmp(&fav_a).then_with(|| a.0.cmp(&b.0))
                });
                ui.label(
                    RichText::new(format!("{} keywords", rows.len()))
                        .small()
                        .color(self.theme.text_faint()),
                );
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (keyword, count) in rows {
                            let style = self
                                .keyword_styles
                                .get(&keyword)
                                .cloned()
                                .unwrap_or_default();
                            let color = style
                                .color
                                .as_deref()
                                .and_then(Self::present_color_from_hex)
                                .unwrap_or(self.theme.accent());
                            let editing = ui.data(|d| {
                                d.get_temp::<Option<String>>(edit_id).flatten().as_deref()
                                    == Some(keyword.as_str())
                            });
                            let merging = ui.data(|d| {
                                d.get_temp::<Option<String>>(merge_id).flatten().as_deref()
                                    == Some(keyword.as_str())
                            });
                            egui::Frame::new()
                                .fill(self.theme.bg_sheets())
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .outer_margin(egui::Margin::symmetric(2, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.menu_button(
                                            RichText::new(icon::CIRCLE).size(16.0).color(color),
                                            |ui| {
                                                if ui.button("No color").clicked() {
                                                    action = Some(KeywordAction::Color(
                                                        keyword.clone(),
                                                        None,
                                                    ));
                                                    ui.close();
                                                }
                                                for (hex, label) in GROUP_COLORS {
                                                    let c = Self::present_color_from_hex(hex)
                                                        .unwrap_or(Color32::GRAY);
                                                    if ui
                                                        .button(
                                                            RichText::new(format!(
                                                                "{}  {label}",
                                                                icon::CIRCLE
                                                            ))
                                                            .color(readable_group_color(
                                                                c,
                                                                self.theme.bg_sheets(),
                                                            )),
                                                        )
                                                        .clicked()
                                                    {
                                                        action = Some(KeywordAction::Color(
                                                            keyword.clone(),
                                                            Some(hex.to_string()),
                                                        ));
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(icon::STAR).size(13.0).color(
                                                        if style.favorite {
                                                            self.theme.accent()
                                                        } else {
                                                            self.theme.text_faint()
                                                        },
                                                    ),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(if style.favorite {
                                                "Remove from favorites"
                                            } else {
                                                "Favorite keyword"
                                            })
                                            .clicked()
                                        {
                                            action = Some(KeywordAction::Favorite(keyword.clone()));
                                        }
                                        ui.label(RichText::new(&keyword).size(12.5).color(
                                            if style.favorite {
                                                self.theme.text_bright()
                                            } else {
                                                self.theme.text_main()
                                            },
                                        ));
                                        ui.label(
                                            RichText::new(format!("{count}"))
                                                .size(9.5)
                                                .color(self.theme.text_faint()),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Delete").clicked() {
                                                    action = Some(KeywordAction::Delete(
                                                        keyword.clone(),
                                                    ));
                                                }
                                                if ui.small_button("Merge…").clicked() {
                                                    ui.data_mut(|d| {
                                                        d.insert_temp(
                                                            merge_id,
                                                            Some(keyword.clone()),
                                                        );
                                                        d.insert_temp(
                                                            merge_draft_id,
                                                            String::new(),
                                                        );
                                                    });
                                                }
                                                if ui.small_button("Rename").clicked() {
                                                    ui.data_mut(|d| {
                                                        d.insert_temp(
                                                            edit_id,
                                                            Some(keyword.clone()),
                                                        );
                                                        d.insert_temp(
                                                            edit_draft_id,
                                                            keyword.clone(),
                                                        );
                                                    });
                                                }
                                            },
                                        );
                                    });
                                    if editing {
                                        let mut draft = ui.data(|d| {
                                            d.get_temp::<String>(edit_draft_id).unwrap_or_default()
                                        });
                                        ui.horizontal(|ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut draft)
                                                    .hint_text("New keyword")
                                                    .desired_width(160.0),
                                            );
                                            let enter = resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui.small_button("Save").clicked() || enter {
                                                action = Some(KeywordAction::Rename(
                                                    keyword.clone(),
                                                    draft.clone(),
                                                ));
                                                ui.data_mut(|d| {
                                                    d.insert_temp(edit_id, Option::<String>::None)
                                                });
                                            }
                                            if ui.small_button("Cancel").clicked() {
                                                ui.data_mut(|d| {
                                                    d.insert_temp(edit_id, Option::<String>::None)
                                                });
                                            }
                                        });
                                        ui.data_mut(|d| d.insert_temp(edit_draft_id, draft));
                                    }
                                    if merging {
                                        let mut draft = ui.data(|d| {
                                            d.get_temp::<String>(merge_draft_id).unwrap_or_default()
                                        });
                                        ui.horizontal(|ui| {
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut draft)
                                                    .hint_text("Merge into…")
                                                    .desired_width(160.0),
                                            );
                                            let enter = resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            if ui.small_button("Merge").clicked() || enter {
                                                action = Some(KeywordAction::Merge(
                                                    keyword.clone(),
                                                    draft.clone(),
                                                ));
                                                ui.data_mut(|d| {
                                                    d.insert_temp(merge_id, Option::<String>::None)
                                                });
                                            }
                                            if ui.small_button("Cancel").clicked() {
                                                ui.data_mut(|d| {
                                                    d.insert_temp(merge_id, Option::<String>::None)
                                                });
                                            }
                                        });
                                        ui.data_mut(|d| d.insert_temp(merge_draft_id, draft));
                                    }
                                });
                        }
                    });
            });
        if let Some(action) = action {
            match action {
                KeywordAction::Color(keyword, color) => self.set_keyword_color(&keyword, color),
                KeywordAction::Favorite(keyword) => self.toggle_keyword_favorite(&keyword),
                KeywordAction::Rename(from, to) => self.rename_keyword(&from, &to),
                KeywordAction::Merge(from, into) => self.merge_keyword(&from, &into),
                KeywordAction::Delete(keyword) => self.delete_keyword(&keyword),
            }
        }
        if !open {
            self.keywords_open = false;
        }
    }

    /// Style sidebar: Harper's style-bucket lints for the focused sheet,
    /// with click-to-jump and one-click fixes. Inline squiggles stay
    /// spelling + grammar; this panel owns clarity and concision.
    fn show_style_sidebar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme;
        if self.revision_mode {
            let mut exit = false;
            egui::Frame::new()
                .fill(theme.accent_soft())
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}  Revision mode", icon::CHECK))
                                .strong()
                                .size(12.0)
                                .color(theme.accent()),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.small_button("Exit").clicked() {
                                    exit = true;
                                }
                            },
                        );
                    });
                    ui.label(
                        RichText::new(
                            "Outside-paragraph text is dimmed. Apply suggestions below, then move on.",
                        )
                        .size(9.5)
                        .color(theme.text_faint()),
                    );
                });
            ui.add_space(8.0);
            if exit {
                self.set_revision_mode(false);
                return;
            }
        }
        if !self.grammar.enabled {
            egui::Frame::new()
                .fill(theme.card_selected())
                .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Checking is off")
                            .size(12.0)
                            .strong()
                            .color(theme.text_bright()),
                    );
                    ui.label(
                        RichText::new(
                            "Turn on “Check spelling and grammar as I type” in Settings to see suggestions.",
                        )
                        .size(10.0)
                        .color(theme.text_faint()),
                    );
                });
            return;
        }
        let Some(sel) = self.grammar_focused_sheet() else {
            ui.label("No sheet open.");
            return;
        };
        Self::refresh_grammar_for_sheets(&self.sheets, &mut self.grammar, sel);
        let all: Vec<grammar::Issue> = self
            .grammar
            .cache
            .get(&sel)
            .map(|c| c.issues.clone())
            .unwrap_or_default();
        let style_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Style)
            .count();
        let spelling_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Spelling)
            .count();
        let grammar_count = all
            .iter()
            .filter(|i| i.kind == grammar::IssueKind::Grammar)
            .count();
        let total = all.len();
        // Summary card: clarity score at a glance.
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if style_count == 1 {
                                "1 style note".to_string()
                            } else {
                                format!("{style_count} style notes")
                            })
                            .size(13.0)
                            .strong()
                            .color(theme.text_bright()),
                        );
                        ui.label(
                            RichText::new("Concision and clarity")
                                .size(9.5)
                                .color(theme.text_faint()),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(46.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(rect.center(), 23.0, theme.bg_sidebar());
                        ui.painter().circle_stroke(
                            rect.center(),
                            23.0,
                            egui::Stroke::new(1.0, theme.bg_sheets_header()),
                        );
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            style_count.to_string(),
                            FontId::proportional(14.0),
                            theme.accent(),
                        );
                    });
                });
            });
        // Filter chips.
        let filter_id = egui::Id::new("review-filter");
        let mut filter = ui
            .data(|d| d.get_temp::<ReviewFilter>(filter_id))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let chips = [
                ("All", total, ReviewFilter::All),
                ("Style", style_count, ReviewFilter::Style),
                ("Spelling", spelling_count, ReviewFilter::Spelling),
                ("Grammar", grammar_count, ReviewFilter::Grammar),
            ];
            for (label, count, value) in chips {
                let active = filter == value;
                let text = format!("{label} {count}");
                // Chip labels are small; measure each against the fill the
                // text actually sits on and lift it to 4.5:1 when a theme
                // (or a custom one) leaves it too faint.
                let (fill, text_color, stroke) = review_chip_colors(theme, active);
                let label = if active {
                    RichText::new(text).size(9.0).strong()
                } else {
                    RichText::new(text).size(9.0)
                };
                let resp = ui.add(
                    egui::Button::new(label.color(text_color))
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0, stroke))
                        .min_size(Vec2::new(0.0, 24.0)),
                );
                if resp.clicked() {
                    filter = value;
                    ui.data_mut(|d| d.insert_temp(filter_id, filter));
                }
            }
        });
        ui.add_space(6.0);
        let shown: Vec<&grammar::Issue> = all
            .iter()
            .filter(|i| match filter {
                ReviewFilter::All => true,
                ReviewFilter::Style => i.kind == grammar::IssueKind::Style,
                ReviewFilter::Spelling => i.kind == grammar::IssueKind::Spelling,
                ReviewFilter::Grammar => i.kind == grammar::IssueKind::Grammar,
            })
            .collect();
        let mut jump: Option<(usize, usize)> = None;
        let mut apply: Option<(usize, usize, usize, grammar::AppliedSuggestion)> = None;
        let scroll_h = (ui.available_height() - 38.0).max(120.0);
        ScrollArea::vertical()
            .id_salt("review-suggestions")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if shown.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(if total == 0 {
                            "No suggestions for this sheet. Clear, concise prose."
                        } else {
                            "No suggestions in this category."
                        })
                        .size(10.5)
                        .color(theme.text_faint()),
                    );
                }
                for issue in shown.iter().take(100) {
                    let (kind, kind_color) = match issue.kind {
                        grammar::IssueKind::Style => ("STYLE", theme.accent()),
                        grammar::IssueKind::Spelling => ("SPELLING", theme.ed_code()),
                        grammar::IssueKind::Grammar => ("GRAMMAR", theme.ed_italic()),
                    };
                    // The badge is a translucent tint of the category color
                    // over the card. Flatten it, then lift the small label
                    // to 4.5:1 so grammar/spelling stay readable on themes
                    // where the raw green and amber are too pale.
                    let (kind_bg, kind_color) = tinted_badge(kind_color, theme.card_selected());
                    let excerpt = if issue.covered.chars().count() > 90 {
                        let mut s: String = issue.covered.chars().take(89).collect();
                        s.push('…');
                        s
                    } else {
                        issue.covered.clone()
                    };
                    egui::Frame::new()
                        .fill(theme.card_selected())
                        .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                egui::Frame::new()
                                    .fill(kind_bg)
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(icon::CIRCLE)
                                                    .size(6.0)
                                                    .color(kind_color),
                                            );
                                            ui.label(
                                                RichText::new(kind)
                                                    .size(8.0)
                                                    .strong()
                                                    .color(kind_color),
                                            );
                                        });
                                    });
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(issue.message.clone())
                                    .size(12.0)
                                    .strong()
                                    .color(theme.text_bright()),
                            );
                            ui.label(
                                RichText::new(format!("“{excerpt}”"))
                                    .size(10.0)
                                    .italics()
                                    .color(theme.text_faint()),
                            );
                            ui.add_space(6.0);
                            let mut primary: Option<&grammar::AppliedSuggestion> = None;
                            ui.horizontal(|ui| {
                                if let Some(first) = issue.suggestions.first() {
                                    let label = match first {
                                        grammar::AppliedSuggestion::Replace(t) => {
                                            format!("Apply: {}", Self::truncate_suggestion(t))
                                        }
                                        grammar::AppliedSuggestion::InsertAfter(t) => {
                                            format!("Apply: +{}", Self::truncate_suggestion(t))
                                        }
                                        grammar::AppliedSuggestion::Remove => {
                                            "Apply: remove".to_string()
                                        }
                                    };
                                    if ui
                                        .add_sized(
                                            Vec2::new(142.0, 28.0),
                                            egui::Button::new(
                                                RichText::new(label)
                                                    .size(9.5)
                                                    .strong()
                                                    .color(contrasting_text(theme.accent())),
                                            )
                                            .fill(theme.accent()),
                                        )
                                        .clicked()
                                    {
                                        primary = Some(first);
                                    }
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Show in editor")
                                                .size(9.5)
                                                .color(theme.accent()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    jump = Some((sel, issue.start));
                                }
                            });
                            if issue.suggestions.len() > 1 {
                                ui.horizontal_wrapped(|ui| {
                                    for s in issue.suggestions.iter().skip(1).take(2) {
                                        let label = match s {
                                            grammar::AppliedSuggestion::Replace(t) => {
                                                format!("→ {}", Self::truncate_suggestion(t))
                                            }
                                            grammar::AppliedSuggestion::InsertAfter(t) => {
                                                format!("+ {}", Self::truncate_suggestion(t))
                                            }
                                            grammar::AppliedSuggestion::Remove => {
                                                "Remove".to_string()
                                            }
                                        };
                                        if ui.small_button(label).clicked() {
                                            apply = Some((sel, issue.start, issue.end, s.clone()));
                                        }
                                    }
                                });
                            }
                            if let Some(first) = primary {
                                apply = Some((sel, issue.start, issue.end, first.clone()));
                            }
                        });
                }
                if shown.len() > 100 {
                    ui.label(
                        RichText::new(format!("…and {} more", shown.len() - 100))
                            .size(9.5)
                            .color(theme.text_faint()),
                    );
                }
            });
        ui.add_space(4.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(icon::CIRCLE)
                    .size(7.0)
                    .color(Color32::from_rgb(0x4f, 0xa8, 0x64)),
            );
            ui.label(
                RichText::new(format!(
                    "Checking is on  ·  {total} suggestion{}",
                    if total == 1 { "" } else { "s" }
                ))
                .size(9.0)
                .color(theme.text_faint()),
            );
        });
        if let Some((s, at)) = jump {
            self.jump_to_offset(ui.ctx(), s, at);
        }
        if let Some((s, start, end, suggestion)) = apply {
            self.apply_grammar_suggestion(ui.ctx(), s, start, end, &suggestion);
        }
    }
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

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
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
        // Tooltip hint helper: renders as ⌘P on macOS, Ctrl+P elsewhere.
        let hint = |ctx: &egui::Context, label: &str, mods: egui::Modifiers, key: egui::Key| {
            format!("{label} ({})", Self::shortcut_label(ctx, mods, key))
        };
        let hint_cmd = |ctx: &egui::Context, label: &str, key: egui::Key| {
            hint(ctx, label, egui::Modifiers::COMMAND, key)
        };
        let hint_cmd_alt = |ctx: &egui::Context, label: &str, key: egui::Key| {
            hint(
                ctx,
                label,
                egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                key,
            )
        };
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
            .show_animated_inside(ui, !self.zen_mode && !self.present_window_open, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let narrow_dashboard =
                        self.dashboard_open() && ui.ctx().viewport_rect().width() < 1100.0;
                    // Panes as one segmented control: each halves a toggle, so
                    // both off is the editor-only view.
                    // Painted at an exact 26 px, the same as the search
                    // field: laid-out children settle at slightly different
                    // heights, which showed up as a vertical misalignment.
                    let seg_w = 2.0 + 3.0 * 46.0 + 2.0;
                    let (seg_rect, _) =
                        ui.allocate_exact_size(egui::vec2(seg_w, 26.0), egui::Sense::hover());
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
                        let resp =
                            ui.interact(r, ui.id().with(("pane-mode", mode)), egui::Sense::click());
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
                    let (search_rect, search_resp) =
                        ui.allocate_exact_size(egui::vec2(search_w, 26.0), egui::Sense::click());
                    let search_lit = search_resp.hovered();
                    ui.painter()
                        .rect_filled(search_rect, 6.0, self.theme.bg_sheets_header());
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
                    if search_resp.clicked() || key_search {
                        self.search_open = true;
                        self.search_focus = true;
                    }
                    if key_new {
                        self.create_sheet();
                    }
                    if key_settings {
                        self.settings_open = !self.settings_open;
                    }
                    if key_goals {
                        if self.goals_visible {
                            self.close_dashboard();
                        } else {
                            self.open_dashboard_overview();
                        }
                    }
                    if key_export {
                        self.show_export_popover = !self.show_export_popover;
                    }
                    if key_present {
                        self.toggle_present();
                    }
                    // Named actions on the right; everything occasional folds
                    // into one menu.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let gear = Self::header_button(ui, RichText::new(icon::GEAR).size(16.0))
                            .on_hover_text(hint_cmd(ui.ctx(), "Settings", egui::Key::Comma));
                        if matches!(self.update_state.status, UpdateStatus::Available { .. }) {
                            ui.painter().circle_filled(
                                gear.rect.right_top() + egui::vec2(-1.0, 1.0),
                                4.0,
                                Color32::from_rgb(220, 60, 60),
                            );
                        }
                        if gear.clicked() {
                            self.settings_open = !self.settings_open;
                        }
                        ui.menu_button(RichText::new(icon::DOTS_THREE).size(16.0), |ui| {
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
                                .add_enabled(can_forward, egui::Button::new("Forward"))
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
                                self.run_palette_command(ui.ctx(), PaletteCommand::CheckUpdates);
                                ui.close();
                            }
                        });
                        let present = ui
                            .add(egui::Button::new(RichText::new("Present").size(10.5)))
                            .on_hover_text(if self.present_window_open {
                                "End presentation".to_string()
                            } else {
                                hint_cmd(ui.ctx(), "Present", egui::Key::P)
                            });
                        if present.clicked() {
                            self.toggle_present();
                        }
                        let export = ui
                            .add(egui::Button::new(
                                RichText::new(format!("Export  {}", icon::CARET_DOWN)).size(10.5),
                            ))
                            .on_hover_text(hint_cmd(ui.ctx(), "Share / export", egui::Key::E));
                        if export.clicked() {
                            self.show_export_popover = !self.show_export_popover;
                        }
                    });
                });
            });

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
        let _ = egui::Panel::left("groups")
            .resizable(true)
            .default_size(200.0)
            .max_size(240.0)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_sidebar())
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show_animated_inside(
                ui,
                self.library_visible && chrome_visible && !self.zen_mode && !narrow_dashboard,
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
                                egui::Id::new(("filter-row", fi)),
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
                                let drag_id = egui::Id::new(("group-drag", gi));
                                // Inline rename: the row being renamed shows
                                // a text field instead of its label.
                                let renaming = self.group_rename.as_deref()
                                    == self.groups.get(gi).map(|g| g.id.as_str());
                                let rename_id = egui::Id::new("group_rename_field");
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

        let _ = egui::Panel::left("sheets")
            .resizable(true)
            .default_size(290.0)
            .min_size(230.0)
            .max_size(320.0)
            .frame(egui::Frame::new().fill(self.theme.bg_sheets()))
            .show_animated_inside(
                ui,
                self.sheets_visible && chrome_visible && !self.zen_mode && !very_narrow_dashboard,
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
                                    egui::Id::new(("sheet-drag", idx)),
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
                                    .is_being_dragged(egui::Id::new(("sheet-drag", idx)))
                            {
                                egui::DragAndDrop::set_payload(ui.ctx(), idx);
                                Self::drag_ghost(ui, egui::Id::new(("sheet-drag", idx)), |ui| {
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
            .show_animated_inside(ui, dashboard_open && !self.zen_mode, |ui| {
                self.show_dashboard_sidebar(ui);
            });

        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(self.theme.bg_panel())
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show_animated_inside(ui, !self.zen_mode && !self.present_window_open, |ui| {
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
            });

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
            egui::Area::new(egui::Id::new("drop overlay"))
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

impl WritingApp {
    pub(crate) const PDF_MARGIN: f32 = 56.0;
}

#[cfg(test)]
mod tests;
