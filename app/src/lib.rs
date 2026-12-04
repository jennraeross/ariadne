//! The application crate: all feature modules plus the startup wiring.
//! `main.rs` is the thin binary entry point.

mod icons;

#[cfg(not(target_arch = "wasm32"))]
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
// std clocks panic on wasm; web_time mirrors the std API (browser clock)
// with a matching serde format.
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

mod util;

mod ui;

#[cfg(target_arch = "wasm32")]
mod web;

pub(crate) use app::state::WritingApp;
pub(crate) use app::storage::{MirrorAssetState, MirrorFileState};
pub(crate) use app::table_editor::TableEditorState;
use editor::blocks::{Block, ExportAlign};
pub(crate) use editor::content::Span;
pub(crate) use export::worker::{
    ExportPending, ExportWorkerResult, PresentExportPending, PresentExportResult,
};
pub(crate) use export::ImageStore;
use model::editor::{
    ExportFormat, FocusScope, MarkupKind, OutlineEntry, PaneFocus, PreviewCache, PreviewDoc,
    PreviewItem, ReviewFilter, Snapshot,
};
pub(crate) use model::library::{AttachedImage, KeywordStyle, SavedLibrary};
use model::sheet::PendingDialog;
use model::sheet::{
    group_icon_glyph, new_group_id, new_sheet_id, DropZone, DroppedKind, Group, GroupPayload,
    GroupSort, GroupStyle, Section, Sheet, SidebarSelection, SmartFilter, Tombstone, GROUP_COLORS,
    GROUP_ICONS,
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
pub(crate) use state::workers::{ConfirmDelete, SheetHover, StyleEditState, ThemeEditorState};
use theme::desktop::load_desktop_theme;
use theme::export::{
    pdf_family_for, ElStyle, EmbeddedFont, ExportTheme, PdfBlock, PdfFamily, PdfFontPlan,
    PdfFontWidths, PdfImage, PdfLine, PdfMetrics, PdfPlaced, PdfPlacedImage,
};
use theme::{AppTheme, ResolvedTheme, ThemePalette};

use util::{
    civil_from_days, days_from_civil, default_editor_font_size, default_export_language,
    default_scroll_speed, default_style_name, default_true, default_ui_scale, format_created_date,
    format_utc_timestamp, parse_created_date, sanitize_editor_font_size, sanitize_scroll_speed,
    sanitize_ui_scale, screenshot_deterministic,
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

/// Start Ariadne: the native window on desktop, the canvas app in a browser.
pub fn run() -> eframe::Result<()> {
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

/// The desktop id: the Wayland app id and X11 class of the window, which desktops match to the
/// installed `<APP_ID>.desktop` file and icon (dist/linux, the Flatpak id).
#[cfg(not(target_arch = "wasm32"))]
pub const APP_ID: &str = "io.jennraeross.ariadne";

#[cfg(not(target_arch = "wasm32"))]
fn main_native() -> eframe::Result<()> {
    let args: Vec<String> = env::args().collect();
    // Answered without opening a window: the packaging scripts check the packaged binary starts.
    if args.iter().skip(1).any(|a| a == "--version") {
        println!("ariadne {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let mut screenshot_path: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot_path = Some(PathBuf::from(&args[i + 1]));
            i += 1;
        }
        i += 1;
    }

    let initial_window = WritingApp::load_window_state();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([700.0, 420.0])
        .with_title("Ariadne")
        .with_app_id(APP_ID)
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

impl WritingApp {
    pub(crate) const PDF_MARGIN: f32 = 56.0;
}

#[cfg(test)]
mod tests;
