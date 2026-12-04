//! State that belongs to a background worker or a modal picker: the Google
//! Drive link, settings navigation, updates, spelling/grammar.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{custom_theme, gdrive, grammar, update, Instant, SystemTime};

/// Google Drive connection state. Session-only.
#[derive(Default)]
pub(crate) struct GdriveSync {
    pub(crate) worker: Option<GdriveWorker>,
    pub(crate) mode: GdriveMode,
    /// Account email from userinfo, once known.
    pub(crate) email: String,
    /// Last successful push or pull.
    pub(crate) last_synced: Option<SystemTime>,
    /// Whether the remote folder is known to exist (seen via pull/push).
    /// Stays false until first contact so an empty section never summons
    /// the Drive folder.
    pub(crate) remote_exists: bool,
    /// A job is in flight; saves coalesce into one pending push.
    pub(crate) busy: bool,
    pub(crate) pending_push: bool,
    /// Time of the last local save (push quiet period).
    pub(crate) last_edit: Option<SystemTime>,
    /// `ctx.time()` of the last Drive poll.
    pub(crate) last_poll: f64,
}

impl GdriveSync {
    /// Seconds since the last local save; unknown counts as long ago.
    pub(crate) fn quiet_since_save(&self) -> f64 {
        self.last_edit
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(f64::MAX)
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum SettingsTab {
    #[default]
    Appearance,
    Editor,
    Checking,
    Sync,
    Updates,
}

impl SettingsTab {
    pub(crate) fn title(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Editor => "Editor",
            SettingsTab::Checking => "Checking",
            SettingsTab::Sync => "Sync",
            SettingsTab::Updates => "Updates",
        }
    }
}

/// One undoable find-bar replacement.
#[derive(Clone)]
pub(crate) struct FindUndo {
    pub(crate) sel: usize,
    pub(crate) before: String,
    pub(crate) after: String,
}

/// One runnable entry in the command palette.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteCommand {
    NewSheet,
    NewFromTemplate,
    InsertTable,
    InsertEquation,
    ToggleSidebars,
    History,
    Export,
    Present,
    Goals,
    Style,
    ToggleTypewriter,
    ToggleFocus,
    ToggleZen,
    RevisionMode,
    SplitEditor,
    Keywords,
    Settings,
    SettingsTab(SettingsTab),
    ToggleTheme,
    CheckUpdates,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    RecoverLibrary,
    ImportArchive,
    ImportManuscript,
    StripHardBreaks,
    CleanAttachments,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum GdriveMode {
    #[default]
    SignedOut,
    /// No client ID baked into this build.
    Disabled,
    /// Browser flow running.
    SigningIn,
    SignedIn,
}

pub(crate) struct GdriveWorker {
    pub(crate) tx: std::sync::mpsc::Sender<gdrive::DriveJob>,
    pub(crate) rx: std::sync::mpsc::Receiver<gdrive::DriveEvent>,
    #[allow(dead_code)]
    pub(crate) handle: std::thread::JoinHandle<()>,
}

/// In-app update state: the last check result plus the in-flight check's
/// result channel. Preferences (auto-check, last check time) live in
/// `update.json` next to the library and are per-machine, never synced.
#[derive(Default)]
pub(crate) enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        info: update::ReleaseInfo,
    },
    Failed(String),
}

#[derive(Default)]
pub(crate) struct UpdateState {
    pub(crate) prefs: update::UpdatePrefs,
    pub(crate) status: UpdateStatus,
    pub(crate) rx: Option<std::sync::mpsc::Receiver<Result<update::ReleaseInfo, String>>>,
    /// Whether the automatic startup check has run this process.
    pub(crate) auto_attempted: bool,
}

/// English spelling variety the checker uses. Stored by name so the save
/// file stays readable and adding one never renumbers the rest.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub(crate) enum SpellDialect {
    #[default]
    American,
    British,
    Canadian,
    Australian,
    Indian,
}

impl SpellDialect {
    pub(crate) const ALL: [SpellDialect; 5] = [
        SpellDialect::American,
        SpellDialect::British,
        SpellDialect::Canadian,
        SpellDialect::Australian,
        SpellDialect::Indian,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            SpellDialect::American => "American",
            SpellDialect::British => "British",
            SpellDialect::Canadian => "Canadian",
            SpellDialect::Australian => "Australian",
            SpellDialect::Indian => "Indian",
        }
    }

    pub(crate) fn harper(self) -> harper_core::Dialect {
        match self {
            SpellDialect::American => harper_core::Dialect::American,
            SpellDialect::British => harper_core::Dialect::British,
            SpellDialect::Canadian => harper_core::Dialect::Canadian,
            SpellDialect::Australian => harper_core::Dialect::Australian,
            SpellDialect::Indian => harper_core::Dialect::Indian,
        }
    }
}

/// Languages the proofing picker offers: English runs on Harper, the rest
/// on craft-proof with an installed Hunspell dictionary.
pub(crate) const PROOF_LANGUAGES: [(&str, &str); 10] = [
    ("en", "English"),
    ("es", "Spanish"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("it", "Italian"),
    ("hr", "Croatian"),
    ("tr", "Turkish"),
    ("ru", "Russian"),
    ("cs", "Czech"),
    ("id", "Indonesian"),
];

/// The picker tag for a stored language: English variants are English (the
/// variety setting covers them), an empty value is English.
pub(crate) fn proof_language_tag(language: &str) -> &str {
    let tag = language.trim();
    if tag.is_empty() || tag.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        tag
    }
}

pub(crate) fn proof_language_label(language: &str) -> &str {
    let tag = proof_language_tag(language);
    PROOF_LANGUAGES
        .iter()
        .find(|(t, _)| *t == tag)
        .map(|(_, label)| *label)
        .unwrap_or(tag)
}

/// Grammar checking session: a background Harper worker over the
/// effective custom dictionary, plus a per-sheet lint cache keyed by
/// content hash so idle frames cost nothing.
#[derive(Default)]
pub(crate) struct GrammarState {
    /// Sheet index -> last lint result.
    pub(crate) cache: std::collections::HashMap<usize, CachedLint>,
    /// Session-only ignores, keyed by (message, covered text).
    pub(crate) ignored: std::collections::HashSet<(String, String)>,
    /// Master toggle (persisted).
    pub(crate) enabled: bool,
    /// English variety the checker accepts (persisted).
    pub(crate) dialect: SpellDialect,
    /// BCP 47 tag of the language being proofed (persisted). Empty or `en*`
    /// means English, which keeps Harper.
    pub(crate) language: String,
    /// Custom dictionary additions (persisted + synced).
    pub(crate) dict_adds: std::collections::BTreeSet<String>,
    /// Custom dictionary removals; beats additions on both sides.
    pub(crate) dict_removes: std::collections::BTreeSet<String>,
    /// Style sidebar visibility (persisted).
    pub(crate) style_visible: bool,
    /// Lazy background lint worker; never blocks the UI thread.
    pub(crate) worker: Option<GrammarWorker>,
    /// Sheet index -> latest un-linted content, with last-change time.
    pub(crate) pending: std::collections::HashMap<usize, PendingLint>,
    /// Sheet index -> content hash currently queued or running.
    pub(crate) inflight: std::collections::HashMap<usize, u64>,
    /// Bumped whenever the ignore set or dictionary changes so stale
    /// in-flight results are discarded instead of cached.
    pub(crate) generation: u64,
}

#[derive(Clone)]
pub(crate) struct CachedLint {
    pub(crate) hash: u64,
    pub(crate) issues: Vec<grammar::Issue>,
}

/// Most matches the find bar shows for one sheet; a one-letter search on a
/// huge sheet must not build a list per frame.
pub(crate) const FIND_MATCH_LIMIT: usize = 10_000;

/// How long after the last keystroke a re-lint waits: squiggles lag
/// typing instead of flickering mid-word, and big pastes settle before
/// the checker runs.
pub(crate) const GRAMMAR_IDLE: Duration = Duration::from_secs(1);

/// Most recent un-linted content for one sheet, with last-change time.
pub(crate) struct PendingLint {
    pub(crate) hash: u64,
    pub(crate) last_change: Instant,
}

/// One background lint request (all owned: crosses threads).
pub(crate) struct LintJob {
    pub(crate) sheet: usize,
    pub(crate) hash: u64,
    pub(crate) generation: u64,
    pub(crate) dialect: SpellDialect,
    pub(crate) language: String,
    pub(crate) text: String,
    pub(crate) words: std::collections::BTreeSet<String>,
    pub(crate) ignored: std::collections::HashSet<(String, String)>,
}

/// A finished background lint, matched to content by hash and to the
/// ignore/dictionary state by generation.
pub(crate) struct LintResult {
    pub(crate) sheet: usize,
    pub(crate) hash: u64,
    pub(crate) generation: u64,
    pub(crate) issues: Vec<grammar::Issue>,
}

/// Lone background lint thread: owns the Harper checker (rebuilt only
/// when the custom dictionary changes) so the UI thread never blocks,
/// however large the paste.
pub(crate) struct GrammarWorker {
    pub(crate) jobs: std::sync::mpsc::Sender<LintJob>,
    pub(crate) results: std::sync::mpsc::Receiver<LintResult>,
}

/// A grammar fix to apply after the overlay pass (the overlay only reads).
pub(crate) enum GrammarAction {
    Apply {
        sheet: usize,
        start: usize,
        end: usize,
        suggestion: grammar::AppliedSuggestion,
    },
    Ignore {
        message: String,
        covered: String,
    },
    LearnWord(String),
}

/// An in-app style editing session (not persisted).
pub(crate) struct StyleEditState {
    /// File name without extension. Empty for a brand-new style.
    pub(crate) name: String,
    /// Full CSS text being edited.
    pub(crate) content: String,
    /// True when saving must pick an unused file name.
    pub(crate) is_new: bool,
}

/// An in-app theme editing session. The draft keys live here and are
/// mirrored into `theme_draft` for live preview; saving persists.
pub(crate) struct ThemeEditorState {
    /// Edited theme id, or `None` for a brand-new theme.
    pub(crate) id: Option<String>,
    /// Draft display name.
    pub(crate) name: String,
    /// Draft key colors (live-previewed).
    pub(crate) keys: custom_theme::CustomKeys,
}

/// Irreversible action waiting for the confirmation modal.
pub(crate) enum ConfirmDelete {
    /// Permanently delete one sheet, identified by UUID so list shifts
    /// while the modal is open cannot target the wrong sheet.
    SheetForever(String),
    EmptyTrash,
}

/// Which sheets-panel control the pointer is over (last frame's hover).
/// Cards and header buttons read it for their hover styling; it resets
/// every frame before the panel paints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SheetHover {
    NewSheet,
    EmptyTrash,
    Card(usize),
}
