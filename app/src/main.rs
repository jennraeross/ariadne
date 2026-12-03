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

mod app;

mod editor;

mod fonts;

mod export;

mod present;

mod ui;

#[cfg(target_arch = "wasm32")]
mod web;

use editor::blocks::{Block, ExportAlign};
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
use theme::desktop::load_desktop_theme;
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

    /// Current revision of the built-in guide text.
    const STYLE_GUIDE_VERSION: u32 = 15;

    /// The presentation demo talk. The Markdown file at the repository root
    /// is the single source of truth; it is baked in at compile time.
    const PRESENT_DEMO: &str = include_str!("../../example-slideshow.md");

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

    /// Cross-device sync and per-section storage.
    ///
    /// The library is split across two stores sharing one schema. The local
    /// `library.json` holds the Documents/GoogleDrive sections plus all
    /// settings; the iCloud store file holds only the iCloud section. Both
    /// are union-merged on load and reconciled on save, so either side can
    /// advance independently without silent overwrites.

    /// The user's iCloud Drive folder, if iCloud Drive is enabled.
    #[cfg(not(target_os = "macos"))]
    fn icloud_drive_dir() -> Option<PathBuf> {
        None
    }

    /// Quiet period after the last local edit before a save is pushed to
    /// Google Drive (coalesces keystrokes into one upload).
    const GDRIVE_PUSH_QUIET_SECS: f64 = 5.0;
    /// Background Drive poll cadence, mirroring the iCloud check.
    const GDRIVE_POLL_SECS: f64 = 30.0;

    /// Quiet period after the last edit before the deferred save runs.
    const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
    /// Delay between automatic retries of a failed local save.
    const SAVE_RETRY: Duration = Duration::from_secs(5);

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

    /// Maximum snapshots kept per sheet, and minimum age between automatic
    /// ones. Manual snapshots always go through (unless identical).
    const MAX_SNAPSHOTS: usize = 10;
    const AUTOSNAPSHOT_SECS: u64 = 300;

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

    /// Ink for the preview paper. The HTML export defaults to near-black on
    /// a white page, and user styles target light backgrounds, so paper is
    /// always white and unset colors fall back to ink.
    const PREVIEW_INK: (u8, u8, u8) = (34, 34, 34);
    const PREVIEW_PAPER: Color32 = Color32::WHITE;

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
