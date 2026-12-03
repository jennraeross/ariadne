//! Export formats and the editor-facing view types: focus scopes, outlines,
//! preview documents and snapshots.

use crate::icons as icon;
use crate::Block;
use serde::{Deserialize, Serialize};

/// Which region stays bright while focus mode dims the rest of the text.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub(crate) enum FocusScope {
    #[default]
    Paragraph,
    Line,
    Sentence,
}

impl FocusScope {
    pub(crate) fn title(self) -> &'static str {
        match self {
            FocusScope::Paragraph => "Paragraph",
            FocusScope::Line => "Line",
            FocusScope::Sentence => "Sentence",
        }
    }
}

/// Which pane owns the keyboard for arrow-key navigation. Session-only:
/// clicking a pane or drilling in with Return updates it. The text editor
/// always wins while it has real keyboard focus, so typing never moves
/// the library or sheet cursor.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum PaneFocus {
    #[default]
    Library,
    Sheets,
    Editor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub(crate) enum ExportFormat {
    Md,
    Rtf,
    Pdf,
    Html,
    Docx,
    Epub,
    Odt,
    Latex,
}

impl Default for ExportFormat {
    fn default() -> Self {
        ExportFormat::Pdf
    }
}

/// One sheet's worth of export content for the live preview.
#[derive(Clone)]
pub(crate) struct PreviewDoc {
    pub(crate) title: String,
    pub(crate) blocks: Vec<Block>,
}

/// One heading for the outline popup: level (1-3), display text, and the
/// character offset of its line, for jumping the editor caret.
#[derive(Debug, PartialEq)]
pub(crate) struct OutlineEntry {
    pub(crate) level: u8,
    pub(crate) title: String,
    pub(crate) offset: usize,
}

/// One action in the floating selection markup bar.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MarkupKind {
    Bold,
    Italic,
    Heading,
    Link,
    Quote,
    Code,
}

/// Filter chips for the Review sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ReviewFilter {
    #[default]
    All,
    Style,
    Spelling,
    Grammar,
}

/// One saved version of a sheet's content for the history popup.
/// Serialized to a sidecar file next to the library.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub(crate) content: String,
    /// Unix seconds, for display and staleness checks.
    pub(crate) at: u64,
    /// True when the person pressed "Snapshot now" rather than the
    /// five-minute automatic capture. Defaults to false so sidecars
    /// written before the field existed still load.
    #[serde(default)]
    pub(crate) manual: bool,
}

/// Cached laid-out preview, rebuilt when the inputs change. Galleys are
/// shared (`Arc`) so re-rendering a clean cache is cheap.
#[derive(Default)]
pub(crate) struct PreviewCache {
    pub(crate) key: Option<u64>,
    pub(crate) items: Vec<PreviewItem>,
    pub(crate) galleys: Vec<Option<std::sync::Arc<egui::Galley>>>,
    pub(crate) img_sizes: Vec<Option<(f32, f32)>>,
    pub(crate) heights: Vec<f32>,
    pub(crate) gaps: Vec<f32>,
    pub(crate) forced: Vec<bool>,
    /// Rendered text for the plain-text formats (Md, Rtf).
    pub(crate) text: Option<String>,
    /// Content key the text/summary were built from (width-independent).
    pub(crate) text_key: Option<u64>,
    /// One-line summary for binary formats (size, pages, fonts, images).
    pub(crate) summary: Option<String>,
}

/// One laid-out block of the rendered export preview.
pub(crate) enum PreviewItem {
    Text {
        job: egui::text::LayoutJob,
        /// Left offset in px (block margin plus quote gutter, if any).
        indent_left: f32,
        gap_after: f32,
        break_before: bool,
        /// Draw the HTML-like left border for quotes.
        quote: bool,
        /// Padding around the job for `pre` backgrounds.
        code_pad: f32,
        /// The stylesheet's `break-after` for this block: the next item
        /// inherits it as a `break_before`.
        break_after: bool,
    },
    Rule {
        gap_after: f32,
        break_before: bool,
    },
    Image {
        src: String,
        alt: String,
        gap_after: f32,
        break_before: bool,
        /// Space above the image (the PDF export pads images by 6pt).
        pad_top: f32,
    },
}

impl ExportFormat {
    pub(crate) fn all() -> [ExportFormat; 8] {
        use ExportFormat::*;
        [Md, Html, Rtf, Pdf, Docx, Odt, Epub, Latex]
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            ExportFormat::Md => "Markdown (.md)",
            ExportFormat::Rtf => "Rich Text (.rtf)",
            ExportFormat::Pdf => "PDF (.pdf)",
            ExportFormat::Html => "Web page (.html)",
            ExportFormat::Docx => "Word (.docx)",
            ExportFormat::Epub => "ePub (.epub)",
            ExportFormat::Odt => "OpenDocument (.odt)",
            ExportFormat::Latex => "LaTeX (.tex)",
        }
    }

    pub(crate) fn extension(self) -> &'static str {
        match self {
            ExportFormat::Md => "md",
            ExportFormat::Rtf => "rtf",
            ExportFormat::Pdf => "pdf",
            ExportFormat::Html => "html",
            ExportFormat::Docx => "docx",
            ExportFormat::Epub => "epub",
            ExportFormat::Odt => "odt",
            ExportFormat::Latex => "tex",
        }
    }

    /// Short tile label for the export grid (matches the design mock).
    pub(crate) fn short_label(self) -> &'static str {
        match self {
            ExportFormat::Pdf => "PDF",
            ExportFormat::Docx => "DOCX",
            ExportFormat::Epub => "Epub",
            ExportFormat::Html => "HTML",
            ExportFormat::Rtf => "RTF",
            ExportFormat::Md => "Markdown",
            ExportFormat::Odt => "ODT",
            ExportFormat::Latex => "LaTeX",
        }
    }

    /// File-type glyph for the export grid.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            ExportFormat::Md => icon::FILE_MD,
            ExportFormat::Rtf => icon::FILE_TEXT,
            ExportFormat::Pdf => icon::FILE_PDF,
            ExportFormat::Html => icon::FILE_HTML,
            ExportFormat::Docx => icon::FILE_DOC,
            ExportFormat::Epub => icon::BOOK_OPEN,
            ExportFormat::Odt => icon::FILE_TEXT,
            ExportFormat::Latex => icon::FILE_TEXT,
        }
    }

    /// Grid order from the design mock: PDF/DOCX, Epub/HTML, RTF/Markdown.
    pub(crate) fn grid_order() -> [ExportFormat; 8] {
        use ExportFormat::*;
        [Pdf, Docx, Epub, Html, Rtf, Odt, Latex, Md]
    }
}
