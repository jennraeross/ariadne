//! The block model the editor, exports and presentation all read: markdown
//! split into headings, lists, images, tables and equations.

use crate::WritingApp;

#[derive(Clone)]
pub(crate) enum Block {
    Heading(u8, String),
    Bullet(String),
    Numbered(usize, String),
    Task(bool, String),
    Quote(String),
    Code(String),
    Hr,
    Para(String),
    /// A standalone `![alt](src)` image line.
    Image {
        alt: String,
        src: String,
    },
    /// A GFM pipe table. Cells keep inline markup; `aligns` follows the
    /// separator row (`:--`, `--:`, `:-:`).
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        aligns: Vec<ExportAlign>,
    },
    /// A display equation (`$$ ... $$`). `text` is the readable linear form
    /// the PDF/Markdown exports and the preview draw; `latex` is the source
    /// the sheet wrote, so Word gets a real equation tree and HTML/EPUB can
    /// carry MathML.
    Math {
        text: String,
        latex: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExportAlign {
    Left,
    Center,
    Right,
    Justify,
}

impl WritingApp {
    /// Readable label for an image placeholder: the alt text, or a fallback.
    pub(crate) fn image_label(alt: &str) -> String {
        if alt.trim().is_empty() {
            "untitled".to_string()
        } else {
            alt.trim().to_string()
        }
    }

    /// Whether an unresolvable image src deserves a status warning (local
    /// files do; remote URLs and data URIs fail quietly by design).
    pub(crate) fn image_needs_warning(src: &str) -> bool {
        let s = src.trim();
        s.starts_with("attachment:")
            || s.starts_with("file://")
            || s.starts_with('/')
            || s.starts_with("./")
            || s.starts_with("../")
            || (!s.contains("://") && !s.starts_with("data:") && !s.is_empty())
    }

    /// Split markdown into plain blocks, keeping inline markup for later.
    pub(crate) fn parse_blocks(text: &str) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut in_code = false;
        let mut code_buf = String::new();
        let mut in_math = false;
        let mut math_buf = String::new();
        // `(toc)` expands into a heading list built from every heading in
        // the sheet. Computed once, only when the marker is present.
        let toc = text
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("(toc)"))
            .then(|| Self::toc_entries(text));
        for raw in text.lines() {
            if raw.trim_start().starts_with("```") {
                if in_code {
                    blocks.push(Block::Code(std::mem::take(&mut code_buf)));
                    in_code = false;
                } else {
                    in_code = true;
                    code_buf.clear();
                }
                continue;
            }
            if in_code {
                code_buf.push_str(raw);
                code_buf.push('\n');
                continue;
            }
            if in_math {
                if let Some(end) = raw.find("$$") {
                    math_buf.push_str(&raw[..end]);
                    blocks.push(Self::math_block(math_buf.trim()));
                    math_buf.clear();
                    in_math = false;
                } else {
                    math_buf.push_str(raw);
                    math_buf.push('\n');
                }
                continue;
            }
            if let Some(rest) = raw.trim_start().strip_prefix("$$") {
                let inner = rest.trim_end();
                if let Some(end) = inner.rfind("$$") {
                    blocks.push(Self::math_block(inner[..end].trim()));
                } else {
                    in_math = true;
                    math_buf.push_str(rest);
                    math_buf.push('\n');
                }
                continue;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.eq_ignore_ascii_case("(toc)") {
                blocks.push(Block::Heading(1, "Contents".to_string()));
                for (_, title) in toc.iter().flatten() {
                    blocks.push(Block::Bullet(format!(
                        "[{}](#{})",
                        title,
                        Self::toc_slug(title)
                    )));
                }
                continue;
            }
            let lst = raw.trim_start();
            let mut level = 0u8;
            for prefix in ["### ", "## ", "# "] {
                if lst.starts_with(prefix) {
                    level = prefix.trim().len() as u8;
                    break;
                }
            }
            if level > 0 {
                blocks.push(Block::Heading(level, lst[level as usize + 1..].to_string()));
                continue;
            }
            if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                blocks.push(Block::Hr);
                continue;
            }
            if let Some(rest) = lst.strip_prefix("- [ ] ") {
                blocks.push(Block::Task(false, rest.to_string()));
                continue;
            }
            if let Some(rest) = lst
                .strip_prefix("- [x] ")
                .or_else(|| lst.strip_prefix("- [X] "))
            {
                blocks.push(Block::Task(true, rest.to_string()));
                continue;
            }
            if let Some(rest) = lst.strip_prefix("- ").or_else(|| lst.strip_prefix("* ")) {
                blocks.push(Block::Bullet(rest.to_string()));
                continue;
            }
            let mut digits = 0;
            for c in lst.chars() {
                if c.is_ascii_digit() {
                    digits += c.len_utf8();
                } else {
                    break;
                }
            }
            if digits > 0 && lst[digits..].starts_with(". ") {
                let n: usize = lst[..digits].parse().unwrap_or(1);
                blocks.push(Block::Numbered(n, lst[digits + 2..].to_string()));
                continue;
            }
            if let Some(rest) = lst.strip_prefix("> ") {
                blocks.push(Block::Quote(rest.to_string()));
                continue;
            }
            if let Some(rest) = lst.strip_prefix('>') {
                blocks.push(Block::Quote(rest.trim_start().to_string()));
                continue;
            }
            if let Some((alt, src)) = Self::parse_image_ref(trimmed) {
                blocks.push(Block::Image { alt, src });
                continue;
            }
            blocks.push(Block::Para(trimmed.to_string()));
        }
        if in_code {
            blocks.push(Block::Code(code_buf));
        }
        if in_math {
            blocks.push(Self::math_block(math_buf.trim()));
        }
        Self::extract_tables(blocks)
    }

    /// Convert runs of pipe-table `Para` blocks into `Table` blocks.
    /// Requires a header row followed by a separator row, so ordinary prose
    /// containing a `|` stays prose.
    pub(crate) fn extract_tables(blocks: Vec<Block>) -> Vec<Block> {
        let mut out = Vec::with_capacity(blocks.len());
        let mut i = 0;
        while i < blocks.len() {
            let header = match &blocks[i] {
                Block::Para(t) if Self::table_row_cells(t).is_some() => {
                    Self::table_row_cells(t).unwrap()
                }
                _ => {
                    out.push(blocks[i].clone());
                    i += 1;
                    continue;
                }
            };
            let aligns = blocks.get(i + 1).and_then(|b| match b {
                Block::Para(t) => Self::table_aligns(t),
                _ => None,
            });
            let Some(aligns) = aligns else {
                out.push(blocks[i].clone());
                i += 1;
                continue;
            };
            i += 2;
            let mut rows: Vec<Vec<String>> = Vec::new();
            while let Some(Block::Para(t)) = blocks.get(i) {
                let Some(cells) = Self::table_row_cells(t) else {
                    break;
                };
                rows.push(cells);
                i += 1;
            }
            let mut aligns = aligns;
            aligns.resize(header.len(), ExportAlign::Left);
            out.push(Block::Table {
                headers: header,
                rows,
                aligns,
            });
        }
        out
    }
}
