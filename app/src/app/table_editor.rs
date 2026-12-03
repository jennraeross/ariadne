//! The table editor modal: opening at the caret, applying edits back to the
//! sheet, deleting the table, and drawing the grid.

use egui::{RichText, ScrollArea, Vec2};

use crate::{ExportAlign, SystemTime, WritingApp};

impl WritingApp {
    /// Open the table editor at the caret: the table under it, or a blank
    /// starter table when the caret is not inside one.
    pub(crate) fn open_table_editor(&mut self, ctx: &egui::Context) {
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
    pub(crate) fn apply_table_editor(&mut self) {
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
    pub(crate) fn delete_table_editor(&mut self) {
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
    pub(crate) fn show_table_editor(&mut self, ctx: &egui::Context) {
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
