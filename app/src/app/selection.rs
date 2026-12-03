//! Which sheet is selected: single and multi-selection, keyboard navigation,
//! back/forward history, the split editor, and the order sheets display in.

use egui::{RichText, Vec2};

use crate::icons as icon;
use crate::{
    new_sheet_id, PaneFocus, Section, Sheet, SidebarSelection, SmartFilter, SystemTime, WritingApp,
};

impl WritingApp {
    /// Keep the editor on the first sheet the current context shows without
    /// changing the library selection (filters and groups stay selected).
    pub(crate) fn focus_first_visible_sheet(&mut self) {
        let visible = self.visible_sheets();
        if let Some(first) = visible.first().copied() {
            self.selected_sheet = first;
            self.selected_sheets = vec![first];
        }
    }

    /// Arrow Up/Down in the library: move the highlighted filter or group.
    pub(crate) fn move_library_selection(&mut self, delta: isize) {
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
    pub(crate) fn move_sheet_selection(&mut self, delta: isize) {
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
    pub(crate) fn handle_pane_navigation(&mut self, ctx: &egui::Context) {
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

    /// Sheets the editor works on: the multi-selection when it names valid
    /// sheets, else the focused sheet. Material sheets are included, so they
    /// can still be opened, edited, searched, and snapshotted.
    pub(crate) fn editor_targets(&self) -> Vec<usize> {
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
    pub(crate) fn toggle_split(&mut self) {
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
    pub(crate) fn split_editor_pane(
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
    pub(crate) fn show_split_editors(&mut self, ui: &mut egui::Ui) {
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
    pub(crate) fn export_targets(&self) -> Vec<usize> {
        self.editor_targets()
            .into_iter()
            .filter(|i| self.sheets.get(*i).map(|s| !s.material).unwrap_or(false))
            .collect()
    }

    pub(crate) fn is_selected(&self, idx: usize) -> bool {
        if self.selected_sheets.is_empty() {
            idx == self.selected_sheet
        } else {
            self.selected_sheets.contains(&idx)
        }
    }

    /// Plain click: focus exactly one sheet.
    pub(crate) fn select_single_sheet(&mut self, idx: usize) {
        self.note_navigation(idx);
        self.select_single_sheet_raw(idx);
    }

    /// Record the sheet being left so Back can return to it. UUIDs keep
    /// history valid when sheets are reordered or merged.
    pub(crate) fn note_navigation(&mut self, idx: usize) {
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

    pub(crate) fn select_single_sheet_raw(&mut self, idx: usize) {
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

    pub(crate) fn navigate_back(&mut self) {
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

    pub(crate) fn navigate_forward(&mut self) {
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
    pub(crate) fn toggle_sheet_selection(&mut self, idx: usize) {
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
    pub(crate) fn extend_sheet_selection(&mut self, idx: usize) {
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
    pub(crate) fn move_block(&self, visible: &[usize], dragged: usize) -> Vec<usize> {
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
    pub(crate) fn reordered_visible(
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
    pub(crate) fn apply_sheet_order(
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

    pub(crate) fn selection_status(sheets: &[Sheet], selected: &[usize]) -> String {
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

    pub(crate) fn group_has_selection(&self, gi: usize) -> bool {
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
    pub(crate) fn remap_after_remove(&mut self, idx: usize, fallback_group: Option<usize>) {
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
}
