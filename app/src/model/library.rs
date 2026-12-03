//! The on-disk form of the library.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

use super::sheet::{epoch_time, Group, Sheet, SidebarSelection};
use crate::{
    default_editor_font_size, default_export_language, default_style_name, default_true, AppTheme,
    ExportFormat, FocusScope, GroupStyle, PresentAspect, SpellDialect, Tombstone,
};
use std::time::UNIX_EPOCH;

/// On-disk form of the library. `version` lets future builds migrate.
#[derive(Serialize, Deserialize)]
pub(crate) struct SavedLibrary {
    pub(crate) version: u32,
    pub(crate) groups: Vec<Group>,
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) selection: SidebarSelection,
    pub(crate) selected_sheet: usize,
    #[serde(default)]
    pub(crate) selected_sheets: Vec<usize>,
    /// Whether material sheets are grouped in the sheets list. Absent: on.
    #[serde(default = "default_true")]
    pub(crate) group_material: bool,
    /// Raw user-supplied CSS restyling exports. Empty = built-in style.
    #[serde(default)]
    pub(crate) export_css: String,
    /// Display name of the loaded style (file name or "Built-in").
    #[serde(default = "default_style_name")]
    pub(crate) export_css_name: String,
    /// Author written into exported metadata. Empty: no creator.
    #[serde(default)]
    pub(crate) export_author: String,
    /// BCP 47 language tag for exported metadata. Absent: English.
    #[serde(default = "default_export_language")]
    pub(crate) export_language: String,
    /// Attachment id used as the EPUB cover. None: no cover page.
    #[serde(default)]
    pub(crate) export_cover: Option<String>,
    /// Render straight quotes as typographic ones in exports. The sheets
    /// keep straight quotes. Off unless chosen.
    #[serde(default)]
    pub(crate) smart_quotes: bool,
    /// Whether the style guide sheet has been added, so existing libraries
    /// get it exactly once and deleting it is respected.
    #[serde(default)]
    pub(crate) style_guide_added: bool,
    /// Whether the presentation demo sheet has been added, so existing
    /// libraries get it exactly once and deleting it is respected.
    #[serde(default)]
    pub(crate) present_demo_added: bool,
    /// Guide content revision (2 documents `font-family`). Bumped on load so
    /// the surgical refresh below runs once per library.
    #[serde(default)]
    pub(crate) style_guide_version: u32,
    /// User-attached font files (absolute paths). Missing files are skipped
    /// at export time with a status note.
    #[serde(default)]
    pub(crate) attached_fonts: Vec<String>,
    /// Images attached to the library. Files live in the `ariadne-assets`
    /// folder next to the save file; sheets reference them as
    /// `![alt](attachment:<id>)`.
    #[serde(default)]
    pub(crate) attached_images: Vec<AttachedImage>,
    /// The format preselected in the export popover. Remembered across runs.
    #[serde(default)]
    pub(crate) export_format: ExportFormat,
    /// Editor text size in points. Older saves default to the classic 17.
    #[serde(default = "default_editor_font_size")]
    pub(crate) editor_font_size: f32,
    /// Whether the library and sheets sidebars are shown. Predates the
    /// per-sidebar split; applies to both when the fields below are
    /// absent. Still written so the file stays self-describing.
    #[serde(default = "default_true")]
    pub(crate) sidebars_visible: bool,
    /// Per-sidebar visibility. `None` (older saves) falls back to the
    /// legacy flag above.
    #[serde(default)]
    pub(crate) library_visible: Option<bool>,
    /// Per-sidebar visibility. `None` (older saves) falls back to the
    /// legacy flag above.
    #[serde(default)]
    pub(crate) sheets_visible: Option<bool>,
    /// Writing-goal target in words. `0` (and absent in older saves) means
    /// no goal is set yet.
    #[serde(default)]
    pub(crate) word_goal: u32,
    /// App chrome color scheme. Absent in older saves: they stay dark.
    #[serde(default)]
    pub(crate) app_theme: AppTheme,
    /// Editor font family (a system font name). `None` (and absent in
    /// older saves) means the built-in proportional font.
    #[serde(default)]
    pub(crate) editor_font_family: Option<String>,
    /// Deleted sheet/group UUIDs with their sections. Sync never resurrects
    /// these. Each store file tracks its own sections. Absent in older saves.
    #[serde(default)]
    pub(crate) tombstones: Vec<Tombstone>,
    /// Global sheet order as UUIDs, preserving the merged order across the
    /// per-section file split. Unknown UUIDs append in file order on load.
    /// Absent in older saves (falls back to file order).
    #[serde(default)]
    pub(crate) sheet_order: Vec<String>,
    /// UUID of the selected group or sheet, if any. Remaps the index-based
    /// `selection` after a merge shifts positions. Absent in older saves.
    #[serde(default)]
    pub(crate) selection_id: Option<String>,
    /// UUID of the focused sheet. Remaps `selected_sheet`. Absent in older
    /// saves.
    #[serde(default)]
    pub(crate) selected_sheet_id: Option<String>,
    /// UUIDs of the multi-selected sheets, in order. Remaps
    /// `selected_sheets`. Absent in older saves.
    #[serde(default)]
    pub(crate) selected_sheets_ids: Vec<String>,
    /// Explicit iCloud store directory (synced `library.json` + mirror tree
    /// live here). `None` means automatic: the iCloud Drive folder when
    /// available, else a local fallback next to the library. Absent in
    /// older saves.
    #[serde(default)]
    pub(crate) icloud_dir: Option<String>,
    /// Check spelling and grammar as you type. Absent in older saves: on.
    #[serde(default = "default_true")]
    pub(crate) grammar_enabled: bool,
    /// Custom slide background colors as `#rrggbb`. Slides rotate through
    /// them (`slide i` uses `colors[i % len]`); empty means the app theme.
    #[serde(default)]
    pub(crate) present_colors: Vec<String>,
    /// Legacy single slide font (replaced by header/body below). Kept so
    /// older saves still load; migrated to both fonts when they are unset.
    #[serde(default)]
    pub(crate) present_font_family: Option<String>,
    /// Custom slide header font family (a system font name). `None` = built-in.
    #[serde(default)]
    pub(crate) present_header_font: Option<String>,
    /// Custom slide body font family (a system font name). `None` = built-in.
    #[serde(default)]
    pub(crate) present_body_font: Option<String>,
    /// Slide aspect ratio for presenter exports. Absent in older saves:
    /// widescreen 16:9.
    #[serde(default)]
    pub(crate) present_aspect: PresentAspect,
    /// Typewriter scrolling: keep the caret line centered. Absent in
    /// older saves: off.
    #[serde(default)]
    pub(crate) typewriter: bool,
    /// Focus mode: dim paragraphs outside the caret's. Absent in older
    /// saves: off.
    #[serde(default)]
    pub(crate) focus_mode: bool,
    /// What focus mode keeps bright: paragraph, line, or sentence.
    #[serde(default)]
    pub(crate) focus_scope: FocusScope,
    /// Whether the style sidebar is shown. Remembered across runs.
    #[serde(default)]
    pub(crate) style_visible: bool,
    /// Creation timestamps keyed by sheet UUID. Kept outside `Sheet` so
    /// older saves and sync merges need no migration; a missing entry
    /// falls back to the sheet's `modified` time.
    #[serde(default)]
    pub(crate) created_dates: std::collections::HashMap<String, SystemTime>,
    /// Per-group presentation (icon, color, sorting) keyed by group UUID.
    #[serde(default)]
    pub(crate) group_styles: std::collections::HashMap<String, GroupStyle>,
    /// Library-wide keyword presentation (color, favorite) keyed by the
    /// lowercased keyword text.
    #[serde(default)]
    pub(crate) keyword_styles: std::collections::HashMap<String, KeywordStyle>,
    /// English spelling variety the checker uses. Absent: American.
    #[serde(default)]
    pub(crate) spell_dialect: SpellDialect,
    /// BCP 47 tag of the proofing language. Absent: English.
    #[serde(default)]
    pub(crate) proof_language: String,
    /// Custom dictionary additions, synced across devices via the union
    /// merge below (either side may add words independently).
    #[serde(default)]
    pub(crate) dictionary_adds: Vec<String>,
    /// Daily word target. `0` = no daily goal.
    #[serde(default)]
    pub(crate) daily_goal: u32,
    /// Optional project deadline for required-daily-output calculations.
    #[serde(default)]
    pub(crate) deadline: Option<SystemTime>,
    /// Total word target for the deadline (e.g. 80,000 for a novel).
    #[serde(default)]
    pub(crate) deadline_target: u32,
    /// Positive words added per day (`YYYY-MM-DD` UTC), for the history
    /// chart and the daily-session metric store.
    #[serde(default)]
    pub(crate) daily_words: std::collections::HashMap<String, u64>,
    /// Words removed from the custom dictionary. A word in both lists
    /// counts as removed, so un-learning propagates too.
    #[serde(default)]
    pub(crate) dictionary_removes: Vec<String>,
    /// Set when loading merged in remote changes: the app saves immediately
    /// to converge the stores. Session-only, never persisted.
    #[serde(skip)]
    pub(crate) dirty: bool,
}

/// One image attached to the library.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct AttachedImage {
    /// Stable, filename-safe reference used as `attachment:<id>`.
    pub(crate) id: String,
    /// Original file name, for menus and export file names.
    pub(crate) name: String,
    /// Lowercase extension without the dot, e.g. `png`.
    pub(crate) ext: String,
}

/// Presentation for one library-wide keyword (by lowercased text).
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct KeywordStyle {
    #[serde(default)]
    pub(crate) color: Option<String>,
    #[serde(default)]
    pub(crate) favorite: bool,
    /// When this style last changed, for newest-wins sync.
    #[serde(default = "epoch_time")]
    pub(crate) modified: SystemTime,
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
