//! Markdown export: the sheets with their titles, as they are written.

use crate::WritingApp;

impl WritingApp {
    pub(crate) fn export_markdown(&self, idxs: &[usize]) -> String {
        idxs.iter()
            .filter_map(|i| self.sheets.get(*i))
            .map(|s| Self::expand_toc_markdown(&s.content))
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
    }
}
