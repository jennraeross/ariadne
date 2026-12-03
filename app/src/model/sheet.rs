//! Sheets, groups, sections, and the small pickers and filters the library
//! UI shares.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::icons as icon;

#[cfg(feature = "dialogs")]
use crate::ExportFormat;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Sheet {
    /// Stable identity across devices and file splits. Absent in older
    /// saves; a fresh one is generated on load (see `new_sheet_id`).
    #[serde(default = "new_sheet_id")]
    pub(crate) id: String,
    pub(crate) content: String,
    pub(crate) group: Option<usize>,
    /// Owning section for sync splitting. Mirrors the group's section;
    /// group-less sheets keep their last section (they render under
    /// Ungrouped/ in the mirror). Absent in older saves: fixed up on load
    /// from the group, defaulting to Documents.
    #[serde(default = "default_sheet_section")]
    pub(crate) section: Section,
    #[serde(default)]
    pub(crate) trashed: bool,
    /// Research/background material: edited and searched normally, but
    /// excluded from export, statistics, goals, and presentation.
    #[serde(default)]
    pub(crate) material: bool,
    /// Pinned to the Favorites smart filter.
    #[serde(default)]
    pub(crate) favorite: bool,
    /// Free-form tags shown in the dashboard and matched by search.
    #[serde(default)]
    pub(crate) keywords: Vec<String>,
    #[serde(default = "SystemTime::now")]
    pub(crate) modified: SystemTime,
    /// UUID of the sheet this is a sync-conflict copy of, if any. Cleared
    /// when the user resolves the conflict.
    #[serde(default)]
    pub(crate) conflict_of: Option<String>,
}

/// Fresh random sheet identity.
pub(crate) fn new_sheet_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Section for sheets that predate section tracking (or lost their group):
/// the local default. Load fixup overrides this from the group.
pub(crate) fn default_sheet_section() -> Section {
    Section::Documents
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Section {
    Documents,
    ICloud,
    GoogleDrive,
}

impl Section {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Section::Documents => "Documents",
            Section::ICloud => "iCloud",
            Section::GoogleDrive => "Google Drive",
        }
    }

    /// Sidebar heading, following the design's uppercase section labels.
    pub(crate) fn sidebar_title(self) -> &'static str {
        match self {
            Section::Documents => "Projects",
            Section::ICloud => "iCloud",
            Section::GoogleDrive => "Google Drive",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Group {
    /// Stable identity across devices and file splits. Absent in older
    /// saves; a fresh one is generated on load (see `new_group_id`).
    #[serde(default = "new_group_id")]
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) section: Section,
    pub(crate) expanded: bool,
    /// Parent group for nesting. `None` = top level of its section.
    /// Absent in older saves, which were always flat.
    #[serde(default)]
    pub(crate) parent: Option<usize>,
    /// Last structural change. Absent in older saves (treated as now on
    /// load only where a merge needs it). Drives group conflict merging.
    #[serde(default = "SystemTime::now")]
    pub(crate) modified: SystemTime,
}

/// Fresh random group identity.
pub(crate) fn new_group_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// How sheets inside one group are ordered. Manual keeps the stored order
/// (drag-and-drop); the rest sort a copy for display.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub(crate) enum GroupSort {
    #[default]
    Manual,
    Title,
    Modified,
    Created,
}

impl GroupSort {
    pub(crate) fn title(self) -> &'static str {
        match self {
            GroupSort::Manual => "Manual",
            GroupSort::Title => "Title",
            GroupSort::Modified => "Last edited",
            GroupSort::Created => "Date created",
        }
    }
}

/// Presentation attached to a group: a Phosphor icon key, a hex color,
/// and its sheet ordering. Stored by group UUID so reorders and merges
/// keep it attached.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GroupStyle {
    #[serde(default)]
    pub(crate) icon: Option<String>,
    /// `#rrggbb` tint for the group row's icon and name.
    #[serde(default)]
    pub(crate) color: Option<String>,
    #[serde(default)]
    pub(crate) sort: GroupSort,
    /// When this presentation last changed, for newest-wins sync. Older
    /// save files have no timestamp and read as the Unix epoch, so the
    /// first real edit wins.
    #[serde(default = "epoch_time")]
    pub(crate) modified: SystemTime,
}

impl Default for GroupStyle {
    fn default() -> Self {
        Self {
            icon: None,
            color: None,
            sort: GroupSort::default(),
            modified: UNIX_EPOCH,
        }
    }
}

/// Serde default for absent timestamps: the Unix epoch, so any real edit
/// compares as newer.
pub(crate) fn epoch_time() -> SystemTime {
    UNIX_EPOCH
}

/// Pickable group icons: stable key, glyph, and menu label.
pub(crate) const GROUP_ICONS: [(&str, &str, &str); 12] = [
    ("folder", icon::FOLDER, "Folder"),
    ("notebook", icon::NOTEBOOK, "Notebook"),
    ("book", icon::BOOK_OPEN, "Book"),
    ("note", icon::NOTE, "Note"),
    ("pen", icon::PENCIL_SIMPLE, "Draft"),
    ("star", icon::STAR, "Star"),
    ("bulb", icon::LIGHTBULB, "Idea"),
    ("flask", icon::FLASK, "Research"),
    ("tree", icon::TREE, "Outline"),
    ("archive", icon::ARCHIVE, "Archive"),
    ("globe", icon::GLOBE, "World"),
    ("heart", icon::HEART, "Favorite"),
];

/// Pickable group colors, chosen to read on both dark and light chrome.
pub(crate) const GROUP_COLORS: [(&str, &str); 9] = [
    ("#e06c75", "Red"),
    ("#d19a66", "Orange"),
    ("#e5c07b", "Gold"),
    ("#98c379", "Green"),
    ("#56b6c2", "Teal"),
    ("#61afef", "Blue"),
    ("#c678dd", "Purple"),
    ("#e06c9f", "Pink"),
    ("#8a93a6", "Gray"),
];

/// Glyph for a stored icon key, falling back to the classic folder.
pub(crate) fn group_icon_glyph(key: Option<&str>) -> &'static str {
    key.and_then(|k| {
        GROUP_ICONS
            .iter()
            .find(|(name, _, _)| *name == k)
            .map(|(_, glyph, _)| *glyph)
    })
    .unwrap_or(icon::FOLDER)
}

/// One deleted sheet or group, by stable UUID. Sync never resurrects these:
/// a tombstone on either side drops the item during merges. Tombstones
/// accumulate (they are tiny); each file tracks its own sections'.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Tombstone {
    pub(crate) id: String,
    pub(crate) section: Section,
}

/// Drag payload for group rows. A distinct type (rather than a bare
/// `usize` like sheet drags) so the two never cross-talk.
#[derive(Clone, Copy)]
pub(crate) struct GroupPayload(pub(crate) usize);

/// Where in a row the pointer is: edge zones insert before/after,
/// the middle zone nests into the row (groups) — sheets have no
/// middle zone and split in halves instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropZone {
    Before,
    Onto,
    After,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum SmartFilter {
    All,
    Last7Days,
    Favorites,
    OpenFiles,
    Trash,
}

impl SmartFilter {
    pub(crate) fn title(self) -> &'static str {
        match self {
            SmartFilter::All => "All",
            SmartFilter::Last7Days => "Last 7 Days",
            SmartFilter::Favorites => "Favorites",
            SmartFilter::OpenFiles => "Open Files",
            SmartFilter::Trash => "Trash",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            SmartFilter::All => icon::STACK,
            SmartFilter::Last7Days => icon::CLOCK_COUNTER_CLOCKWISE,
            SmartFilter::Favorites => icon::STAR,
            SmartFilter::OpenFiles => icon::FOLDER_OPEN,
            SmartFilter::Trash => icon::TRASH,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum SidebarSelection {
    Filter(SmartFilter),
    Group(usize),
    Sheet(usize),
}

/// A picker whose answer comes back on a later frame.
#[cfg(feature = "dialogs")]
pub(crate) enum PendingDialog {
    ImportManuscript,
    AttachFont,
    ImportArchive,
    ImportTheme,
    ImportStyle,
    SavePresentation {
        bytes: Vec<u8>,
        label: String,
        warnings: Vec<String>,
    },
    SaveArchive {
        bytes: Vec<u8>,
    },
    SaveExport {
        bytes: Vec<u8>,
        fmt: ExportFormat,
        count: usize,
        noun: String,
        warnings: Vec<String>,
    },
    SaveTheme {
        json: String,
        name: String,
    },
}

/// What one dropped file turned out to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DroppedKind {
    Image,
    Sheet,
    Archive,
    Skipped,
}
