//! The application state itself: every field the feature modules reach into,
//! and the constructor that wires them up.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use egui::{Color32, Vec2};
use std::time::{Duration, Instant, SystemTime};

use crate::icons;
use crate::{
    custom_theme, default_scroll_speed, load_desktop_theme, new_group_id, new_sheet_id,
    sanitize_editor_font_size, sanitize_scroll_speed, sanitize_ui_scale, screenshot_deterministic,
    update, AppTheme, AttachedImage, ConfirmDelete, ExportAlign, ExportFormat, FindUndo,
    FocusScope, GdriveSync, GrammarState, Group, GroupStyle, KeywordStyle, MirrorAssetState,
    MirrorFileState, PaneFocus, PendingDialog, PresentAspect, PresentDecodedImage, PresentImageJob,
    PresentSlidesCache, PresentTab, PreviewCache, ResolvedTheme, Section, SettingsTab, Sheet,
    SheetHover, SidebarSelection, SmartFilter, Snapshot, StyleEditState, ThemeEditorState,
    Tombstone, UpdateState, WindowState,
};

pub(crate) struct WritingApp {
    pub(crate) groups: Vec<Group>,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) selection: SidebarSelection,
    pub(crate) selected_sheet: usize,
    /// Multi-selection for the middle panel / editor / export. `selected_sheet`
    /// stays the focused (primary) sheet so old save files keep working.
    pub(crate) selected_sheets: Vec<usize>,
    /// Sheet UUIDs visited before/after the current one, for Back/Forward.
    /// Session-only: resolved by UUID so reorders and merges cannot misjump.
    pub(crate) nav_back: Vec<String>,
    pub(crate) nav_forward: Vec<String>,
    /// Whether material sheets are grouped in their own section of the
    /// sheets list (persisted). On unless turned off.
    pub(crate) group_material: bool,
    /// Raw user-supplied CSS restyling exports. Empty = built-in style.
    pub(crate) export_css: String,
    /// Display name of the loaded style (file name or "Built-in").
    pub(crate) export_css_name: String,
    /// Author and language written into exported metadata, and an optional
    /// attachment id used as the EPUB cover.
    pub(crate) export_author: String,
    pub(crate) export_language: String,
    pub(crate) export_cover: Option<String>,
    /// Render straight quotes as typographic ones in exports (the sheet
    /// itself is never rewritten).
    pub(crate) smart_quotes: bool,
    /// Whether the style guide sheet has been added, so existing libraries
    /// get it exactly once and deleting it is respected.
    pub(crate) style_guide_added: bool,
    /// Whether the presentation demo sheet has been added, so existing
    /// libraries get it exactly once and deleting it is respected.
    pub(crate) present_demo_added: bool,
    /// Guide content revision (2 documents `font-family`).
    pub(crate) style_guide_version: u32,
    /// User-attached font files (absolute paths), matched by family name
    /// ahead of system fonts. Bytes are read at export time, never stored.
    pub(crate) attached_fonts: Vec<String>,
    /// Image registry. The files live in the assets folder; sheets refer to
    /// them as `![alt](attachment:<id>)`.
    pub(crate) attached_images: Vec<AttachedImage>,
    /// Lazily built system font index. Skipped when it would be empty.
    pub(crate) font_db: Option<fontdb::Database>,
    /// GPU textures for previewed images, keyed by content hash.
    pub(crate) image_textures: std::collections::HashMap<String, egui::TextureHandle>,
    /// Open in-app style editor, if any.
    pub(crate) style_editor: Option<StyleEditState>,
    /// Format preselected in the export popover.
    pub(crate) export_format: ExportFormat,
    /// Editor text size in points. Adjustable from Settings.
    pub(crate) editor_font_size: f32,
    /// Interface scale (zoom factor) for this display. Persisted with the
    /// window geometry so different screens can use different scales.
    pub(crate) ui_scale: f32,
    /// Last scale applied to egui, so setting it does not fight in-session
    /// Ctrl+Plus/Minus zoom. Session-only.
    pub(crate) applied_ui_scale: f32,
    /// Multiplier applied to smooth wheel/trackpad scrolling.
    pub(crate) scroll_speed: f32,
    /// Inner window size in points from the current frame. Wayland gives
    /// clients no window position, so egui's `viewport().inner_rect` is
    /// absent there; this is the fallback size used to persist geometry
    /// and preferences. Session-only.
    pub(crate) last_viewport_size: Vec2,
    /// Typewriter scrolling: keep the caret line centered. Remembered.
    pub(crate) typewriter: bool,
    /// Focus mode: dim paragraphs outside the caret's. Remembered.
    pub(crate) focus_mode: bool,
    /// Region focus mode keeps bright (paragraph, line, or sentence).
    pub(crate) focus_scope: FocusScope,
    /// Zen mode: hide all chrome (headerbar, sidebars, status bar) and
    /// show only the editor. Session-only: always starts off, never
    /// persisted, so a restart can never trap the app chromeless.
    pub(crate) zen_mode: bool,
    /// Whether the library sidebar is shown. Remembered across runs;
    /// toggled from the headerbar or with a two-finger swipe.
    pub(crate) library_visible: bool,
    /// Whether the sheets sidebar is shown. Remembered across runs;
    /// the swipe gesture opens this one first and closes it last.
    pub(crate) sheets_visible: bool,
    /// Target word count for the writing-goal sidebar. `0` = no goal set.
    /// Remembered across runs.
    pub(crate) word_goal: u32,
    /// Daily word target. `0` = no daily goal. Remembered across runs.
    pub(crate) daily_goal: u32,
    /// Optional project deadline (UTC date). Remembered across runs.
    pub(crate) deadline: Option<SystemTime>,
    /// Total word target for the deadline. `0` = not set.
    pub(crate) deadline_target: u32,
    /// Positive words added per day (`YYYY-MM-DD` UTC). Persisted and
    /// included in project archives; the chart and daily goal read it.
    pub(crate) daily_words: std::collections::HashMap<String, u64>,
    /// Library word count at the last metric tick, for turning edits into
    /// a daily words-written delta. Session-only.
    pub(crate) last_counted_words: Option<u64>,
    /// `ctx.time()` of the last metric tick (throttles the full recount).
    pub(crate) last_metrics_tick: f64,
    /// `ctx.time()` of the last daily-store save (throttles disk writes).
    pub(crate) last_metrics_save: f64,
    /// Whether the writing-goal sidebar is shown. Session-only: always
    /// starts collapsed and is never persisted.
    pub(crate) goals_visible: bool,
    /// Sheets-panel hover target from the previous frame (cards and header
    /// buttons brighten on hover). Session-only, reset every frame before
    /// the panel paints.
    pub(crate) sheets_hover: Option<SheetHover>,
    /// Creation timestamps keyed by sheet UUID. Missing entries fall back
    /// to `modified` (older saves never recorded a creation date).
    pub(crate) created_dates: std::collections::HashMap<String, SystemTime>,
    /// Per-group icon, color and sheet ordering keyed by group UUID.
    pub(crate) group_styles: std::collections::HashMap<String, GroupStyle>,
    /// Library-wide keyword colors and favorites keyed by lowercased text.
    pub(crate) keyword_styles: std::collections::HashMap<String, KeywordStyle>,
    /// Whether the keyword manager window is open. Session-only.
    pub(crate) keywords_open: bool,
    /// Pane owning arrow-key navigation (library, sheets, or editor).
    /// Session-only; the focused text editor always takes precedence.
    pub(crate) pane_focus: PaneFocus,
    /// Whether the starter-project template picker is open. Session-only.
    pub(crate) templates_open: bool,
    /// Whether the two-editor split view is open. Session-only.
    pub(crate) split_open: bool,
    /// Side-by-side (true) or stacked (false) split layout.
    pub(crate) split_side_by_side: bool,
    /// Sheet shown in the secondary pane. Session-only.
    pub(crate) split_sheet: Option<usize>,
    /// Open table editor, if any. Session-only.
    pub(crate) table_editor: Option<TableEditorState>,
    /// Focused review state: dims the text, hides the library pane, and
    /// opens the Review tab. Session-only (never persisted); the previous
    /// pane/mode state is restored when it is turned off.
    pub(crate) revision_mode: bool,
    /// Saved UI state to restore when revision mode ends:
    /// (library_visible, sheets_visible, focus_mode, goals, style, history).
    pub(crate) revision_prev: Option<(bool, bool, bool, bool, bool, bool)>,
    /// App chrome color scheme. Remembered across runs.
    pub(crate) app_theme: AppTheme,
    /// Effectively active chrome (built-in or custom), recomputed every
    /// frame. Paint code reads this; the setting above stays untouched.
    pub(crate) theme: ResolvedTheme,
    /// User-built themes, persisted per-machine in `themes.json`.
    pub(crate) custom_themes: Vec<custom_theme::CustomTheme>,
    /// Active custom theme id, if any. `None` = the built-in `app_theme`.
    pub(crate) active_custom: Option<String>,
    /// Live preview keys while the theme editor is open. Session-only.
    pub(crate) theme_draft: Option<custom_theme::CustomKeys>,
    /// Open theme editor state, if any. Session-only.
    pub(crate) theme_editor: Option<ThemeEditorState>,
    /// Editor font family (a system font name). `None` = built-in font.
    /// Remembered across runs.
    pub(crate) editor_font_family: Option<String>,
    /// Explicit iCloud store directory override (Settings → Move). Mirrors
    /// the persisted anchor in the local library file. `None` = automatic.
    pub(crate) icloud_dir: Option<String>,
    /// Which family is currently loaded into egui, if any. Session-only:
    /// reloaded from `editor_font_family` after restarts.
    pub(crate) loaded_editor_font: Option<String>,
    /// Preview families already queued for loading (binding applies the
    /// next pass; see `preview_font`). Session-only.
    pub(crate) preview_fonts_queued: std::collections::HashSet<String>,
    /// Whether the settings window is open. Session-only.
    pub(crate) settings_open: bool,
    /// Selected tab in the settings window. Session-only.
    pub(crate) settings_tab: SettingsTab,
    /// Uncommitted word-goal text typed in the goals sidebar. Committed
    /// with Set/Enter so typing never fights live updates. Session-only.
    pub(crate) goal_draft: String,
    /// Whether the outline popup is open. Session-only.
    pub(crate) outline_open: bool,
    /// Two-finger swipe accumulator (device px) for sidebar control.
    pub(crate) swipe_accum_x: f32,
    pub(crate) swipe_accum_y: f32,
    /// `ctx.time()` until which swipe input is swallowed (post-fire momentum).
    pub(crate) swipe_cooldown_until: f64,
    /// Whether the export popover is open.
    pub(crate) show_export_popover: bool,
    /// Whether the sheet search popup is open. Session-only.
    pub(crate) search_open: bool,
    /// Current search text; while non-empty the sheets panel shows only
    /// matches. Session-only: cleared when the popup closes.
    pub(crate) search_query: String,
    /// Highlighted search result for arrow-key navigation. Session-only:
    /// reset whenever the query changes.
    pub(crate) search_cursor: usize,
    /// In-document find bar: open state, query, case toggle, current hit,
    /// and highlight ranges for the selected sheet. Session-only.
    pub(crate) find_open: bool,
    pub(crate) find_query: String,
    /// Replacement text for the find bar's Replace actions. Session-only.
    pub(crate) find_replace: String,
    /// One-step undo for find-bar replaces: the sheet plus its content
    /// before and after. Applies only if the sheet is otherwise untouched.
    /// Session-only, cleared on close.
    pub(crate) find_undo: Option<FindUndo>,
    pub(crate) find_case: bool,
    /// Whole-word matching in the find bar (session).
    pub(crate) find_whole_word: bool,
    /// Treat the find text as a regular expression (session).
    pub(crate) find_regex: bool,
    /// Search every sheet instead of the open one (session).
    pub(crate) find_all_sheets: bool,
    /// The replace row is open (session).
    pub(crate) find_replace_open: bool,
    /// Matches across sheets for the all-sheets scope: (sheet, start, end).
    pub(crate) find_global: Vec<(usize, usize, usize)>,
    /// Position in `find_global`.
    pub(crate) find_global_index: usize,
    pub(crate) find_index: usize,
    pub(crate) find_matches: Vec<(usize, usize)>,
    pub(crate) find_scroll: bool,
    /// Typewriter scrolling + focus mode (Settings → Editor). Remembered.
    /// Last centered (sheet, galley row), so scrolling only recenters on
    /// caret moves and never fights the mouse wheel. Session-only.
    pub(crate) typewriter_last: Option<(usize, usize)>,
    /// Request keyboard focus in the search field on the next frame.
    pub(crate) search_focus: bool,
    /// Whether the history popup is open. Session-only.
    pub(crate) history_open: bool,
    /// Group being renamed inline in the library list, if any.
    /// Stored by UUID so list reorders can't desync it. Session-only:
    /// cancelled on selection change, never persisted.
    pub(crate) group_rename: Option<String>,
    /// Editable draft of the renamed group's title.
    pub(crate) group_rename_draft: String,
    /// Request keyboard focus (plus select-all) in the rename field once.
    pub(crate) group_rename_focus: bool,
    /// Saved versions of sheet contents, keyed by sheet index. Bounded per
    /// sheet; persisted to a sidecar file next to the library.
    pub(crate) history: std::collections::HashMap<usize, Vec<Snapshot>>,
    /// Whether the live export preview window (separate OS window) is open.
    /// Session-only: never persisted, never screenshotted.
    pub(crate) preview_window_open: bool,
    /// Set once per opening so the window is placed beside the main one
    /// without being repositioned every frame.
    pub(crate) preview_window_placed: bool,
    /// Whether the presentation audience window (separate OS window) is
    /// open. Session-only: the main window becomes the presenter console
    /// while this is open.
    pub(crate) present_window_open: bool,
    /// Set once per opening so the audience window is placed beside the
    /// main one without being repositioned every frame.
    pub(crate) present_window_placed: bool,
    /// Sheet under presentation (`sheets` index at open time). `None` when
    /// the sheet list is empty.
    pub(crate) present_sheet: Option<usize>,
    /// Current slide index within the live slide list.
    pub(crate) present_index: usize,
    /// Whether speaker notes show in the presenter console. Session-only.
    pub(crate) present_notes_visible: bool,
    /// `ctx.input(|i| i.time)` snapshot when the current presentation
    /// started, for the elapsed timer. Session-only.
    pub(crate) present_started_at: Option<f64>,
    /// Clock paused and when; the elapsed time excludes the paused spans.
    pub(crate) present_paused: bool,
    pub(crate) present_paused_at: Option<f64>,
    pub(crate) present_paused_total: f64,
    /// Audience window blacked out (B). Session-only.
    pub(crate) present_black: bool,
    /// Export toggle: emit the handout article (one section per slide with
    /// speaker notes as body text) instead of the plain export.
    /// Session-only.
    pub(crate) handout_notes: bool,
    /// Custom slide background colors as `#rrggbb`. Slides rotate through
    /// them; empty means the app theme. Remembered across runs.
    pub(crate) present_colors: Vec<String>,
    /// Legacy single slide font (replaced by header/body). Kept for
    /// migration; new saves leave it as `None`.
    pub(crate) present_font_family: Option<String>,
    /// Custom slide header font family (a system font name). `None` = built-in.
    /// Remembered across runs.
    pub(crate) present_header_font: Option<String>,
    /// Custom slide body font family (a system font name). `None` = built-in.
    /// Remembered across runs.
    pub(crate) present_body_font: Option<String>,
    /// Slide aspect ratio for presenter exports. Remembered across runs.
    pub(crate) present_aspect: PresentAspect,
    /// Selected tab in the presenter console. Session-only.
    pub(crate) present_tab: PresentTab,
    /// Draft Coolors palette link typed in the Style tab. Session-only:
    /// never persisted; cleared after a successful import.
    pub(crate) coolors_draft: String,
    /// Laid-out live preview, rebuilt when the inputs change.
    pub(crate) preview_cache: PreviewCache,
    /// Cached presenter deck (parsed slides + layouts). Session-only.
    pub(crate) present_slides_cache: Option<PresentSlidesCache>,
    /// Sorted system font families, cached after first load. Session-only.
    pub(crate) cached_font_families: Option<Vec<String>>,
    /// Background system-font scan receiver. Session-only.
    pub(crate) font_db_rx: Option<std::sync::mpsc::Receiver<fontdb::Database>>,
    /// Finished presenter export bytes from the worker thread. Session-only.
    pub(crate) present_export_rx: Option<std::sync::mpsc::Receiver<PresentExportResult>>,
    /// Save metadata while the worker thread renders. Session-only.
    pub(crate) present_export_pending: Option<PresentExportPending>,
    /// Finished document-export bytes from the worker thread. Session-only.
    pub(crate) export_rx: Option<std::sync::mpsc::Receiver<ExportWorkerResult>>,
    /// Where the finished document export should go. Session-only.
    pub(crate) export_pending: Option<ExportPending>,
    /// Image decodes allowed this frame (budget spreads work). Session-only.
    pub(crate) image_decodes_this_frame: usize,
    /// Background presenter-image decode worker. Session-only.
    pub(crate) present_image_tx: Option<std::sync::mpsc::Sender<PresentImageJob>>,
    /// Finished background decodes, uploaded on the UI thread. Session-only.
    pub(crate) present_image_rx: Option<std::sync::mpsc::Receiver<PresentDecodedImage>>,
    /// Image `src`s with a decode in flight (never double-queue). Session-only.
    pub(crate) present_image_pending: std::collections::HashSet<String>,
    /// Image `src`s proven missing/undecodable (permanent placeholder,
    /// never requeued). Session-only.
    pub(crate) present_image_failed: std::collections::HashSet<String>,
    /// Frames since presenter mode opened. Images are not even queued until
    /// the shell has painted (~2 frames), so the console + audience window
    /// appear instantly with placeholders and images pop in after.
    /// Session-only.
    pub(crate) present_open_ticks: usize,
    /// Resolved image bytes cache (`src` -> bytes + kind). Session-only.
    pub(crate) image_bytes_cache:
        std::cell::RefCell<std::collections::HashMap<String, Option<(Vec<u8>, String)>>>,
    /// Decoded image dimensions cache (`src` -> w/h). Session-only.
    pub(crate) image_dims_cache:
        std::cell::RefCell<std::collections::HashMap<String, Option<(u32, u32)>>>,
    /// Last local-save failure, if any. Drives the status bar and retry.
    /// Session-only: cleared by the next successful write.
    pub(crate) save_error: Option<String>,
    /// An autosave is scheduled but not written yet. Session-only.
    pub(crate) save_pending: bool,
    /// When the deferred autosave becomes due. Session-only.
    pub(crate) save_due: Option<Instant>,
    /// Earliest time to retry after a failed save. Session-only.
    pub(crate) save_retry_at: Option<Instant>,
    /// Mirror files last written, so an unchanged save only stats them
    /// instead of re-reading every `.md`. Session-only.
    pub(crate) mirror_files: std::collections::HashMap<PathBuf, MirrorFileState>,
    /// Mirror attachments last copied, keyed by destination path.
    pub(crate) mirror_assets: std::collections::HashMap<PathBuf, MirrorAssetState>,
    /// Pending irreversible action awaiting confirmation. Session-only.
    pub(crate) confirm_delete: Option<ConfirmDelete>,
    /// Per-sheet metrics (words, chars) keyed by UUID. Session-only.
    pub(crate) metrics_cache:
        std::cell::RefCell<std::collections::HashMap<String, (SystemTime, usize, usize)>>,
    /// Per-sheet card title + preview keyed by UUID. Session-only.
    pub(crate) card_cache:
        std::cell::RefCell<std::collections::HashMap<String, (SystemTime, Arc<(String, String)>)>>,
    /// Per-sheet lowercased body, for search without re-lowercasing every
    /// frame. Session-only.
    pub(crate) lower_cache:
        std::cell::RefCell<std::collections::HashMap<String, (SystemTime, Arc<String>)>>,
    /// Per-sheet parsed internal links keyed by UUID. Session-only.
    pub(crate) links_cache: std::cell::RefCell<
        std::collections::HashMap<String, (SystemTime, Arc<Vec<(String, String)>>)>,
    >,
    /// Dashboard backlink scan for one target sheet, keyed by a library
    /// stamp and target UUID. Session-only.
    pub(crate) backlinks_cache:
        std::cell::RefCell<Option<(u64, String, Arc<Vec<(String, String)>>)>>,
    pub(crate) status: String,
    pub(crate) screenshot_path: Option<PathBuf>,
    pub(crate) frame_count: u32,
    pub(crate) screenshot_requested: bool,
    pub(crate) caret_blink_start: f64,
    pub(crate) caret_key: (usize, usize),
    /// Pending autoscroll target for each sidebar list, applied to the
    /// ScrollArea on the next frame (`State` has no public setter in 0.37).
    pub(crate) group_scroll_next: Option<f32>,
    pub(crate) sheet_scroll_next: Option<f32>,
    /// Native pickers that never block the frame: requests are queued and
    /// answers arrive through `take_answers` (craft-dialogs).
    #[cfg(feature = "dialogs")]
    pub(crate) dialogs: craft_dialogs::Dialogs<PendingDialog>,
    /// Deleted sheet/group UUIDs with their sections. Saved split by
    /// section into each store file. Session-persisted via save/load.
    pub(crate) tombstones: Vec<Tombstone>,
    /// Last seen content hash per store ("local", "icloud"). Detects
    /// external changes (another device) before each save so merges run
    /// instead of blind overwrites. Session-only.
    pub(crate) sync_hashes: std::collections::HashMap<String, u64>,
    /// `ctx.time()` of the last background sync check. Session-only.
    pub(crate) last_sync_check: f64,
    /// Whether the sync-conflict review popup is open. Session-only.
    pub(crate) show_conflicts: bool,
    /// Google Drive sync session. Session-only: tokens stay in the keychain.
    pub(crate) gdrive: GdriveSync,
    /// In-app update check state. Prefs persist in `update.json`; the
    /// check result itself is session-only.
    pub(crate) update_state: UpdateState,
    /// Grammar state: checker, per-sheet lint cache, ignores. The
    /// dictionary words themselves live here too (persisted + synced).
    pub(crate) grammar: GrammarState,
    /// Last persisted main-window geometry. Session-only: seeded from
    /// `window.json` at startup, updated as the window moves/resizes.
    pub(crate) last_window_state: Option<WindowState>,
    /// `ctx.time()` of the last window-geometry write. Throttles drags.
    pub(crate) last_window_save: f64,
    /// `ctx.time()` of the first window-geometry observation. Disk writes
    /// are skipped for ~1s after startup so transient first frames can
    /// never clobber a good `window.json`.
    pub(crate) window_t0: Option<f64>,
}

/// Owned inputs for a presenter PDF/PPTX render. Everything the worker
/// thread needs; all `Send`, no egui handles.
#[derive(Clone)]
pub(crate) struct PresentExportSnapshot {
    pub(crate) content: String,
    pub(crate) aspect: PresentAspect,
    pub(crate) header_family: Option<String>,
    pub(crate) body_family: Option<String>,
    pub(crate) present_colors: Vec<String>,
    pub(crate) theme_bg: Color32,
    pub(crate) theme_bright: Color32,
    pub(crate) theme_main: Color32,
    pub(crate) theme_dim: Color32,
    pub(crate) attached_images: Vec<AttachedImage>,
    pub(crate) attached_fonts: Vec<String>,
    pub(crate) icloud_dir: Option<String>,
}

/// Finished presenter bytes from the worker thread.
pub(crate) struct PresentExportResult {
    pub(crate) pptx: bool,
    pub(crate) bytes: Vec<u8>,
    pub(crate) warnings: Vec<String>,
    pub(crate) filename: String,
}

/// Finished document-export bytes from the worker thread.
pub(crate) struct ExportWorkerResult {
    pub(crate) bytes: Vec<u8>,
    pub(crate) warnings: Vec<String>,
}

/// What to do with a finished document export.
pub(crate) struct ExportPending {
    pub(crate) filename: String,
    pub(crate) fmt: ExportFormat,
    /// Open with the default app instead of asking where to save.
    pub(crate) open_with_app: bool,
}

/// Pending save metadata while the worker thread renders.
pub(crate) struct PresentExportPending {
    pub(crate) pptx: bool,
    pub(crate) filename: String,
    pub(crate) label: String,
}

/// One resolved export image.
pub(crate) struct ExportImage {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) mime: &'static str,
    pub(crate) data_uri: String,
}

/// Deduped image files collected during one export.
#[derive(Default)]
pub(crate) struct ImageStore {
    pub(crate) items: Vec<ExportImage>,
    pub(crate) by_src: std::collections::HashMap<String, usize>,
}

impl ImageStore {
    pub(crate) fn mime_for(ext: &str) -> &'static str {
        match ext {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            _ => "application/octet-stream",
        }
    }

    /// Add image bytes, returning the item index. The same `src` twice
    /// reuses one entry, so repeated images are stored once.
    pub(crate) fn add(&mut self, src: &str, bytes: Vec<u8>, ext: &str) -> usize {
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

pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) code: bool,
    pub(crate) href: Option<String>,
}

/// Open table-editing session: a grid of cell text, edited in a modal and
/// written back as Markdown. `replace` holds char offsets of the table
/// under the caret; `insert_at` is used for a new table.
pub(crate) struct TableEditorState {
    pub(crate) sheet: usize,
    pub(crate) replace: Option<(usize, usize)>,
    pub(crate) insert_at: usize,
    pub(crate) headers: Vec<String>,
    pub(crate) rows: Vec<Vec<String>>,
    pub(crate) aligns: Vec<ExportAlign>,
}

/// What a merge changed. Drives status notes, mirror refreshes, and
/// whether a fresh load must immediately save the converged state.
#[derive(Default)]
pub(crate) struct MergeReport {
    pub(crate) adopted_sheets: usize,
    pub(crate) adopted_groups: usize,
    pub(crate) conflict_copies: usize,
    pub(crate) updated_in_place: usize,
    pub(crate) dropped_tombstoned: usize,
}

impl MergeReport {
    pub(crate) fn changed(&self) -> bool {
        self.adopted_sheets > 0
            || self.adopted_groups > 0
            || self.conflict_copies > 0
            || self.updated_in_place > 0
            || self.dropped_tombstoned > 0
    }

    pub(crate) fn absorb(&mut self, other: MergeReport) {
        self.adopted_sheets += other.adopted_sheets;
        self.adopted_groups += other.adopted_groups;
        self.conflict_copies += other.conflict_copies;
        self.updated_in_place += other.updated_in_place;
        self.dropped_tombstoned += other.dropped_tombstoned;
    }
}

impl WritingApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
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
    pub(crate) const EXPORT_STYLE_GUIDE: &str = r#"# Export Style Guide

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
    pub(crate) const STYLE_GUIDE_VERSION: u32 = 15;

    /// The presentation demo talk. The Markdown file at the repository root
    /// is the single source of truth; it is baked in at compile time.
    pub(crate) const PRESENT_DEMO: &str = include_str!("../../../example-slideshow.md");

    /// Cross-device sync and per-section storage.
    ///
    /// The library is split across two stores sharing one schema. The local
    /// `library.json` holds the Documents/GoogleDrive sections plus all
    /// settings; the iCloud store file holds only the iCloud section. Both
    /// are union-merged on load and reconciled on save, so either side can
    /// advance independently without silent overwrites.

    /// Quiet period after the last local edit before a save is pushed to
    /// Google Drive (coalesces keystrokes into one upload).
    pub(crate) const GDRIVE_PUSH_QUIET_SECS: f64 = 5.0;
    /// Background Drive poll cadence, mirroring the iCloud check.
    pub(crate) const GDRIVE_POLL_SECS: f64 = 30.0;

    /// Quiet period after the last edit before the deferred save runs.
    pub(crate) const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
    /// Delay between automatic retries of a failed local save.
    pub(crate) const SAVE_RETRY: Duration = Duration::from_secs(5);

    /// Maximum snapshots kept per sheet, and minimum age between automatic
    /// ones. Manual snapshots always go through (unless identical).
    pub(crate) const MAX_SNAPSHOTS: usize = 10;
    pub(crate) const AUTOSNAPSHOT_SECS: u64 = 300;

    /// egui family name holding the user-picked editor font, if any.
    pub(crate) const EDITOR_FONT_FAMILY: &'static str = "Ariadne Editor";

    /// Ink for the preview paper. The HTML export defaults to near-black on
    /// a white page, and user styles target light backgrounds, so paper is
    /// always white and unset colors fall back to ink.
    pub(crate) const PREVIEW_INK: (u8, u8, u8) = (34, 34, 34);
    pub(crate) const PREVIEW_PAPER: Color32 = Color32::WHITE;
}

impl WritingApp {
    /// Prebuilt slide background palettes (from the author's Coolors
    /// page). Applying one copies all its colors into the rotating
    /// custom colors, so slides cycle through the full palette.
    pub(crate) const PRESENT_THEMES: [(&'static str, [&'static str; 5]); 10] = [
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

impl WritingApp {}
