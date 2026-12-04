//! The command palette, its shortcut labels, and the zen/revision modes it
//! toggles.

use crate::{AppTheme, PaletteCommand, PaneFocus, SettingsTab, WritingApp};

/// One palette row: title, optional shortcut, and the action it runs.
type PaletteEntry = (
    &'static str,
    Option<(egui::Modifiers, egui::Key)>,
    PaletteCommand,
);

impl WritingApp {
    /// Close the search popup and clear the filter.
    pub(crate) fn close_search(&mut self) {
        self.search_open = false;
        self.search_query.clear();
        self.search_cursor = 0;
    }

    /// Shortcut label with friendlier key names than egui's defaults
    /// ("⌘," instead of "⌘Comma").
    pub(crate) fn shortcut_label(
        ctx: &egui::Context,
        mods: egui::Modifiers,
        key: egui::Key,
    ) -> String {
        ctx.format_shortcut(&egui::KeyboardShortcut::new(mods, key))
            .replace("Comma", ",")
            .replace("Slash", "/")
    }

    /// (Title, optional shortcut, action) for every palette command.
    /// Shortcuts mirror the headerbar buttons.
    pub(crate) fn palette_commands() -> Vec<PaletteEntry> {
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
    pub(crate) fn run_palette_command(&mut self, ctx: &egui::Context, cmd: PaletteCommand) {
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
    pub(crate) fn set_zen_mode(&mut self, zen: bool) {
        self.zen_mode = zen;
    }

    /// Enter or leave revision mode: a focused review state that dims the
    /// text outside the caret's paragraph, hides the library pane, and shows
    /// the Review tab's grammar/style suggestions beside the editor. The
    /// previous pane and mode settings are restored on exit.
    pub(crate) fn set_revision_mode(&mut self, on: bool) {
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
}
