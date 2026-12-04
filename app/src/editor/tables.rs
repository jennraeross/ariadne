//! GFM pipe tables: parsing cells and alignment, finding the table under the
//! caret, and writing one back to markdown.

use crate::{ExportAlign, WritingApp};

/// A parsed table: char range, header cells, body rows, and alignments.
type TableAt = (
    usize,
    usize,
    Vec<String>,
    Vec<Vec<String>>,
    Vec<ExportAlign>,
);

impl WritingApp {
    /// Cells of a GFM table row (`| a | b |`), or `None` when the line is
    /// not a pipe row. Escaped pipes (`\|`) are left in the cell text.
    pub(crate) fn table_row_cells(line: &str) -> Option<Vec<String>> {
        let t = line.trim();
        if !t.starts_with('|') || !t.ends_with('|') || t.matches('|').count() < 2 {
            return None;
        }
        let inner = &t[1..t.len() - 1];
        let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
        if cells.is_empty() {
            None
        } else {
            Some(cells)
        }
    }

    /// Alignment row (`| --- | :-: |`) as per-column alignments, or `None`
    /// when the line is not a valid separator.
    pub(crate) fn table_aligns(line: &str) -> Option<Vec<ExportAlign>> {
        let cells = Self::table_row_cells(line)?;
        let mut aligns = Vec::with_capacity(cells.len());
        for cell in cells {
            let c = cell.trim();
            let left = c.starts_with(':');
            let right = c.ends_with(':');
            let dashes = c.trim_matches(':');
            if dashes.len() < 3 || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            aligns.push(match (left, right) {
                (true, true) => ExportAlign::Center,
                (false, true) => ExportAlign::Right,
                _ => ExportAlign::Left,
            });
        }
        Some(aligns)
    }

    /// Rows of an ASCII table used by the preview and the paged exporters
    /// (PDF/RTF/DOCX text paths) that do not build native table objects.
    pub(crate) fn table_text_rows(
        headers: &[String],
        rows: &[Vec<String>],
        aligns: &[ExportAlign],
    ) -> Vec<String> {
        let cols = headers.len().max(1);
        let mut widths = vec![3usize; cols];
        let cells_of = |row: &[String]| -> Vec<String> {
            (0..cols)
                .map(|c| {
                    row.get(c)
                        .map(|s| Self::spans_plain(&Self::parse_spans(s)))
                        .unwrap_or_default()
                })
                .collect()
        };
        let header_cells = cells_of(headers);
        let row_cells: Vec<Vec<String>> = rows.iter().map(|r| cells_of(r)).collect();
        for row in std::iter::once(&header_cells).chain(row_cells.iter()) {
            for (w, text) in widths.iter_mut().zip(row) {
                *w = (*w).max(text.chars().count());
            }
        }
        let render = |row: &[String]| -> String {
            let mut out = String::from("|");
            for (c, w) in widths.iter().enumerate() {
                let text = row.get(c).cloned().unwrap_or_default();
                let pad = w.saturating_sub(text.chars().count());
                let (l, r) = match aligns.get(c).copied().unwrap_or(ExportAlign::Left) {
                    ExportAlign::Right => (pad, 0),
                    ExportAlign::Center => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                out.push(' ');
                out.push_str(&" ".repeat(l));
                out.push_str(&text);
                out.push_str(&" ".repeat(r));
                out.push_str(" |");
            }
            out
        };
        let mut out = vec![render(&header_cells)];
        let sep: String = {
            let mut s = String::from("|");
            for w in &widths {
                s.push_str(&"-".repeat(w + 2));
                s.push('|');
            }
            s
        };
        out.push(sep);
        for row in &row_cells {
            out.push(render(row));
        }
        out
    }

    /// Byte offset for a char index (content is edited by char offsets from
    /// the text editor).
    pub(crate) fn char_to_byte(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(byte, _)| byte)
            .unwrap_or(s.len())
    }

    /// Find the Markdown table containing `caret` (char offset), with the
    /// table's char range and parsed cells.
    pub(crate) fn table_at(content: &str, caret: usize) -> Option<TableAt> {
        let lines: Vec<&str> = content.split_inclusive('\n').collect();
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut chars = 0usize;
        for line in &lines {
            starts.push(chars);
            chars += line.chars().count();
        }
        starts.push(chars);
        let caret = caret.min(chars);
        let caret_line = starts[..lines.len()]
            .iter()
            .rposition(|s| *s <= caret)
            .unwrap_or(0);
        let mut i = 0;
        while i + 1 < lines.len() {
            let header_line = lines[i].trim_end_matches('\n');
            let sep_line = lines[i + 1].trim_end_matches('\n');
            let Some(headers) = Self::table_row_cells(header_line) else {
                i += 1;
                continue;
            };
            let Some(aligns) = Self::table_aligns(sep_line) else {
                i += 1;
                continue;
            };
            let mut end = i + 2;
            while end < lines.len()
                && Self::table_row_cells(lines[end].trim_end_matches('\n')).is_some()
            {
                end += 1;
            }
            if caret_line >= i && caret_line < end {
                let rows: Vec<Vec<String>> = (i + 2..end)
                    .filter_map(|j| Self::table_row_cells(lines[j].trim_end_matches('\n')))
                    .collect();
                return Some((starts[i], starts[end], headers, rows, aligns));
            }
            i = end.max(i + 1);
        }
        None
    }

    /// Serialize a table back to GFM Markdown, escaping cell pipes.
    pub(crate) fn table_markdown(
        headers: &[String],
        rows: &[Vec<String>],
        aligns: &[ExportAlign],
    ) -> String {
        let cell = |s: &str| s.trim().replace('|', "\\|");
        let cols = headers.len().max(1);
        let mut out = String::from("|");
        for c in 0..cols {
            out.push_str(&format!(
                " {} |",
                cell(headers.get(c).map(|s| s.as_str()).unwrap_or(""))
            ));
        }
        out.push('\n');
        out.push('|');
        for c in 0..cols {
            let sep = match aligns.get(c).copied().unwrap_or(ExportAlign::Left) {
                ExportAlign::Center => ":---:",
                ExportAlign::Right => "---:",
                ExportAlign::Justify => ":---:",
                ExportAlign::Left => "---",
            };
            out.push_str(&format!(" {sep} |"));
        }
        out.push('\n');
        for row in rows {
            out.push('|');
            for c in 0..cols {
                out.push_str(&format!(
                    " {} |",
                    cell(row.get(c).map(|s| s.as_str()).unwrap_or(""))
                ));
            }
            out.push('\n');
        }
        out
    }
}
