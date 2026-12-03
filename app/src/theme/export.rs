//! The export style model: per-element styles, the page sheet, the PDF
//! layout vocabulary, and the resolved ExportTheme built from CSS.

use crate::{ExportAlign, WritingApp};

/// Resolved style for one export element. `line_height` and `space_after_pt`
/// are `None` when the CSS says nothing, letting each exporter keep its own
/// default spacing so unstyled exports are byte-identical to before.
#[derive(Clone, Debug)]
pub(crate) struct ElStyle {
    pub(crate) size_pt: f32,
    pub(crate) color: Option<(u8, u8, u8)>,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) align: ExportAlign,
    pub(crate) line_height: Option<f32>,
    pub(crate) space_after_pt: Option<f32>,
    /// First font in the CSS stack, if any. HTML/ePub use it verbatim; PDF
    /// maps it to the closest built-in font; Word and RTF name it directly.
    pub(crate) family: Option<String>,
    /// First-line indent, block side indents (all resolved to points), and
    /// page-break controls. Lengths accept `em`/`rem` against the element's
    /// own size; page-relative `%` is rejected.
    pub(crate) text_indent: Option<f32>,
    pub(crate) margin_left: Option<f32>,
    pub(crate) margin_right: Option<f32>,
    pub(crate) break_before: bool,
    pub(crate) break_after: bool,
}

/// Which built-in PDF font a family maps to. PDFs made here only use the
/// always-available base-14 fonts (embedding a real font file would need
/// font parsing the app deliberately avoids), so names are matched to the
/// closest of Helvetica, Times, or Courier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PdfFamily {
    Sans,
    Serif,
    Mono,
}

/// Map a CSS font name to the closest built-in PDF font.
pub(crate) fn pdf_family_for(name: &str) -> PdfFamily {
    let n = name.trim().to_lowercase();
    // `sans-serif` contains `serif`, so test sans first.
    if n.contains("mono")
        || n.contains("courier")
        || n.contains("consola")
        || n.contains("menlo")
        || n == "monospace"
    {
        PdfFamily::Mono
    } else if n.contains("sans")
        || n.contains("arial")
        || n.contains("helvetica")
        || n.contains("verdana")
        || n.contains("trebuchet")
        || n.contains("tahoma")
        || n.contains("system")
    {
        PdfFamily::Sans
    } else if n.contains("serif")
        || n.contains("georgia")
        || n.contains("times")
        || n.contains("garamond")
        || n.contains("palatino")
        || n.contains("cambria")
    {
        PdfFamily::Serif
    } else {
        // Unknown names (and cursive/fantasy) stay on the format default.
        PdfFamily::Sans
    }
}

impl ElStyle {
    pub(crate) fn plain(size_pt: f32) -> Self {
        Self {
            size_pt,
            color: None,
            bold: false,
            italic: false,
            align: ExportAlign::Left,
            line_height: None,
            space_after_pt: None,
            family: None,
            text_indent: None,
            margin_left: None,
            margin_right: None,
            break_before: false,
            break_after: false,
        }
    }

    /// Closest built-in PDF font for this style (Helvetica by default).
    pub(crate) fn pdf_family(&self) -> PdfFamily {
        self.family
            .as_deref()
            .map(pdf_family_for)
            .unwrap_or(PdfFamily::Sans)
    }
}

/// Page setup from an `@page` rule. Every field is optional: `None` keeps
/// the format's built-in default (A4/56pt for PDF, Letter/1in for Word,
/// viewer default for RTF). Margins are top, right, bottom, left.
#[derive(Clone, Debug, Default)]
pub(crate) struct PageStyle {
    pub(crate) size: Option<(f32, f32)>,
    pub(crate) margin: [Option<f32>; 4],
}

/// A stylesheet for exports: resolved element styles plus the raw CSS, which
/// is embedded verbatim into HTML and ePub (full fidelity there).
#[derive(Clone, Debug)]
pub(crate) struct ExportTheme {
    pub(crate) title: ElStyle,
    pub(crate) h1: ElStyle,
    pub(crate) h2: ElStyle,
    pub(crate) h3: ElStyle,
    pub(crate) body: ElStyle,
    pub(crate) quote: ElStyle,
    pub(crate) code: ElStyle,
    pub(crate) link_color: Option<(u8, u8, u8)>,
    pub(crate) page: Option<PageStyle>,
    pub(crate) raw_css: String,
}

impl ExportTheme {
    pub(crate) fn builtin() -> Self {
        let mut h1 = ElStyle::plain(16.0);
        h1.bold = true;
        let mut h2 = ElStyle::plain(14.0);
        h2.bold = true;
        let mut h3 = ElStyle::plain(12.5);
        h3.bold = true;
        let mut title = ElStyle::plain(18.0);
        title.bold = true;
        let mut quote = ElStyle::plain(11.0);
        quote.italic = true;
        let mut code = ElStyle::plain(10.0);
        code.family = Some("Courier New".to_string());
        Self {
            title,
            h1,
            h2,
            h3,
            body: ElStyle::plain(11.0),
            quote,
            code,
            link_color: None,
            page: None,
            raw_css: String::new(),
        }
    }

    /// Supported selectors: `body`, `p`, `li`, `ul`, `ol`, `h1`, `h2`, `h3`,
    /// `blockquote`, `pre`, `code`, `a` (comma-separated allowed).
    /// Supported properties: `color`, `font-size` (px/pt/em/rem/%),
    /// `font-weight`, `font-style`, `text-align`, `line-height`,
    /// `margin-bottom`, `font-family`. HTML and ePub embed the raw stylesheet
    /// verbatim, so the full language works there; the fixed formats use the
    /// properties above, with `font-family` mapped to the closest font they
    /// can render (built-in Helvetica/Times/Courier for PDF, the named font
    /// for Word and RTF).
    pub(crate) fn from_css(css: &str) -> Self {
        let mut theme = Self::builtin();
        theme.raw_css = css.to_string();
        for (selector, decls) in Self::parse_rules(css) {
            for part in selector.split(',') {
                let sel = part.trim();
                if sel == "h1" {
                    // h1 also styles the sheet titles.
                    let base = theme.body.size_pt;
                    Self::apply_decls(&mut theme.h1, &decls, base);
                    let base = theme.body.size_pt;
                    Self::apply_decls(&mut theme.title, &decls, base);
                    continue;
                }
                if sel == "a" {
                    for (prop, val) in &decls {
                        if prop == "color" {
                            if let Some(c) = Self::parse_color(val) {
                                theme.link_color = Some(c);
                            }
                        }
                    }
                    continue;
                }
                let base = theme.body.size_pt;
                let slot: &mut ElStyle = match sel {
                    "h2" => &mut theme.h2,
                    "h3" => &mut theme.h3,
                    "blockquote" => &mut theme.quote,
                    "pre" | "code" => &mut theme.code,
                    "body" | "p" | "li" | "ul" | "ol" => &mut theme.body,
                    _ => continue,
                };
                Self::apply_decls(slot, &decls, base);
            }
        }
        // Elements without their own color inherit the body color. Code keeps
        // its own font (monospace by default) instead of inheriting.
        for el in [
            &mut theme.title,
            &mut theme.h1,
            &mut theme.h2,
            &mut theme.h3,
            &mut theme.quote,
            &mut theme.code,
        ] {
            if el.color.is_none() {
                el.color = theme.body.color;
            }
            if el.text_indent.is_none() {
                el.text_indent = theme.body.text_indent;
            }
            if el.margin_left.is_none() {
                el.margin_left = theme.body.margin_left;
            }
            if el.margin_right.is_none() {
                el.margin_right = theme.body.margin_right;
            }
        }
        for el in [
            &mut theme.title,
            &mut theme.h1,
            &mut theme.h2,
            &mut theme.h3,
            &mut theme.quote,
        ] {
            if el.family.is_none() {
                el.family = theme.body.family.clone();
            }
        }
        // `@page` controls the paged formats (PDF, Word, RTF). Named pages
        // such as `@page :first` are not supported yet.
        for (selector, decls) in Self::parse_page_blocks(css) {
            if selector.is_empty() {
                let mut page = theme.page.unwrap_or_default();
                Self::apply_page_decls(&mut page, &decls);
                theme.page = Some(page);
            }
        }
        theme
    }

    /// Page dimensions in points, defaulting to A4.
    pub(crate) fn page_dims(&self) -> (f32, f32) {
        self.page
            .as_ref()
            .and_then(|p| p.size)
            .unwrap_or((595.0, 842.0))
    }

    /// One page margin in points (0 = top, 1 = right, 2 = bottom, 3 = left),
    /// or None when the stylesheet leaves that side alone.
    pub(crate) fn page_margin(&self, side: usize) -> Option<f32> {
        self.page
            .as_ref()
            .and_then(|p| p.margin.get(side).copied().flatten())
    }

    pub(crate) fn apply_page_decls(style: &mut PageStyle, decls: &[(String, String)]) {
        for (prop, val) in decls {
            match prop.as_str() {
                "size" => {
                    if let Some(size) = Self::parse_page_size(val) {
                        style.size = Some(size);
                    }
                }
                "margin" => {
                    if let Some(m) = Self::parse_margin_shorthand(val) {
                        style.margin = m.map(Some);
                    }
                }
                "margin-top" => {
                    if let Some(pt) = Self::parse_page_length(val) {
                        style.margin[0] = Some(pt);
                    }
                }
                "margin-right" => {
                    if let Some(pt) = Self::parse_page_length(val) {
                        style.margin[1] = Some(pt);
                    }
                }
                "margin-bottom" => {
                    if let Some(pt) = Self::parse_page_length(val) {
                        style.margin[2] = Some(pt);
                    }
                }
                "margin-left" => {
                    if let Some(pt) = Self::parse_page_length(val) {
                        style.margin[3] = Some(pt);
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn apply_decls(el: &mut ElStyle, decls: &[(String, String)], base_pt: f32) {
        for (prop, val) in decls {
            match prop.as_str() {
                "color" => {
                    if let Some(c) = Self::parse_color(val) {
                        el.color = Some(c);
                    }
                }
                "font-size" => {
                    if let Some(pt) = Self::parse_size_pt(val, base_pt.max(el.size_pt)) {
                        el.size_pt = pt;
                    }
                }
                "font-weight" => {
                    let lowered = val.to_lowercase();
                    let v: &str = &lowered;
                    el.bold = matches!(v, "bold" | "bolder" | "700" | "800" | "900")
                        || v.parse::<u32>().map(|n| n >= 700).unwrap_or(false);
                    if v == "normal" {
                        el.bold = false;
                    }
                }
                "font-style" => {
                    let v = val.to_lowercase();
                    el.italic = v == "italic" || v == "oblique";
                }
                "text-align" => {
                    el.align = match val.to_lowercase().as_str() {
                        "center" => ExportAlign::Center,
                        "right" => ExportAlign::Right,
                        "justify" => ExportAlign::Justify,
                        _ => ExportAlign::Left,
                    };
                }
                "line-height" => {
                    if let Some(m) = Self::parse_line_height(val, el.size_pt) {
                        el.line_height = Some(m);
                    }
                }
                "margin-bottom" => {
                    if let Some(pt) = Self::parse_size_pt(val, el.size_pt) {
                        el.space_after_pt = Some(pt);
                    }
                }
                "text-indent" => {
                    if let Some(pt) = Self::parse_element_length(val, el.size_pt) {
                        el.text_indent = Some(pt);
                    }
                }
                "margin-left" => {
                    if let Some(pt) = Self::parse_element_length(val, el.size_pt) {
                        el.margin_left = Some(pt);
                    }
                }
                "margin-right" => {
                    if let Some(pt) = Self::parse_element_length(val, el.size_pt) {
                        el.margin_right = Some(pt);
                    }
                }
                "break-before" | "page-break-before" => {
                    el.break_before =
                        matches!(val.trim().to_lowercase().as_str(), "always" | "page");
                }
                "break-after" | "page-break-after" => {
                    el.break_after =
                        matches!(val.trim().to_lowercase().as_str(), "always" | "page");
                }
                "font-family" => {
                    // First family in the stack; `inherit` etc. mean "no opinion".
                    let first = val.split(',').next().unwrap_or("").trim();
                    let name = first
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .or_else(|| first.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                        .unwrap_or(first)
                        .trim();
                    el.family = match name.to_lowercase().as_str() {
                        "" | "inherit" | "initial" | "unset" => None,
                        _ => Some(name.to_string()),
                    };
                }
                _ => {}
            }
        }
    }

    /// Split a stylesheet into `(selector, declarations)` pairs, dropping
    /// `/* comments */`. At-rules (`@media` etc.) are skipped.
    pub(crate) fn parse_rules(css: &str) -> Vec<(String, Vec<(String, String)>)> {
        // Strip comments.
        let mut clean = String::with_capacity(css.len());
        let mut chars = css.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'*') {
                chars.next();
                let mut prev_star = false;
                while let Some(c2) = chars.next() {
                    if prev_star && c2 == '/' {
                        break;
                    }
                    prev_star = c2 == '*';
                }
            } else {
                clean.push(c);
            }
        }
        let mut rules = Vec::new();
        for chunk in clean.split('}') {
            let Some((sel, decls)) = chunk.split_once('{') else {
                continue;
            };
            let selector = sel.trim().to_lowercase();
            if selector.is_empty() || selector.starts_with('@') {
                continue;
            }
            let parsed = Self::parse_decls(decls);
            if !parsed.is_empty() {
                rules.push((selector, parsed));
            }
        }
        rules
    }

    /// Split one declaration block (`prop: value; …`) into pairs. Property
    /// names are lowercased; values keep their case.
    pub(crate) fn parse_decls(block: &str) -> Vec<(String, String)> {
        let mut parsed = Vec::new();
        for decl in block.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                continue;
            };
            let prop = prop.trim().to_lowercase();
            // Values keep their case (font names are case-sensitive);
            // each property lowercases what it needs.
            let val = val.trim().to_string();
            if !prop.is_empty() && !val.is_empty() {
                parsed.push((prop, val));
            }
        }
        parsed
    }

    /// Find `@page` blocks: `(selector after @page, declarations)`. Nested
    /// margin boxes (`@top-center` etc.) are stripped; only the plain
    /// `@page` rule is applied by the caller.
    pub(crate) fn parse_page_blocks(css: &str) -> Vec<(String, Vec<(String, String)>)> {
        let b = css.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let is_at = b[i] == b'@'
                && css
                    .get(i..i + 5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("@page"))
                && b.get(i + 5)
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_'));
            if !is_at {
                i += 1;
                continue;
            }
            let mut j = i + 5;
            while j < b.len() && (b[j] as char).is_whitespace() {
                j += 1;
            }
            let sel_start = j;
            while j < b.len() && b[j] != b'{' {
                j += 1;
            }
            if j >= b.len() {
                break;
            }
            let selector = css.get(sel_start..j).unwrap_or("").trim().to_lowercase();
            let mut depth = 0usize;
            let mut k = j;
            while k < b.len() {
                if b[k] == b'{' {
                    depth += 1;
                } else if b[k] == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                k += 1;
            }
            if k >= b.len() {
                break;
            }
            let body = css.get(j + 1..k).unwrap_or("");
            let decls = Self::parse_decls(&Self::strip_nested_at_blocks(body));
            out.push((selector, decls));
            i = k + 1;
        }
        out
    }

    /// Remove nested `@name { … }` blocks (margin boxes) from an @page body.
    pub(crate) fn strip_nested_at_blocks(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'@' {
                let mut j = i;
                while j < b.len() && b[j] != b'{' && b[j] != b';' {
                    j += 1;
                }
                if j < b.len() && b[j] == b'{' {
                    let mut depth = 0usize;
                    let mut k = j;
                    while k < b.len() {
                        if b[k] == b'{' {
                            depth += 1;
                        } else if b[k] == b'}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        k += 1;
                    }
                    i = (k + 1).min(b.len());
                } else {
                    while j < b.len() && b[j] != b';' {
                        j += 1;
                    }
                    i = (j + 1).min(b.len());
                }
            } else {
                // `i` always sits on a char boundary: it starts at 0 and only
                // ever advances past ASCII bytes or whole chars.
                let ch = s[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    /// A page length in points. Only absolute units make sense here;
    /// relative ones (`em`, `%`, …) are rejected.
    pub(crate) fn parse_page_length(val: &str) -> Option<f32> {
        let v = val.trim().to_lowercase();
        if let Some(px) = v.strip_suffix("px") {
            // CSS px -> print points (96px = 72pt).
            return px.trim().parse::<f32>().ok().map(|n| n * 0.75);
        }
        if let Some(pt) = v.strip_suffix("pt") {
            return pt.trim().parse::<f32>().ok();
        }
        if let Some(n) = v.strip_suffix("in") {
            return n.trim().parse::<f32>().ok().map(|n| n * 72.0);
        }
        if let Some(n) = v.strip_suffix("cm") {
            return n.trim().parse::<f32>().ok().map(|n| n * 28.3465);
        }
        if let Some(n) = v.strip_suffix("mm") {
            return n.trim().parse::<f32>().ok().map(|n| n * 2.83465);
        }
        if let Some(n) = v.strip_suffix('q') {
            return n.trim().parse::<f32>().ok().map(|n| n * 0.70866);
        }
        // Bare number = points.
        v.parse::<f32>().ok()
    }

    /// CSS 1–4 value margin shorthand, returned as top/right/bottom/left.
    pub(crate) fn parse_margin_shorthand(val: &str) -> Option<[f32; 4]> {
        let parts: Vec<f32> = val
            .split_whitespace()
            .map(Self::parse_page_length)
            .collect::<Option<Vec<_>>>()?;
        match parts.as_slice() {
            [a] => Some([*a, *a, *a, *a]),
            [v, h] => Some([*v, *h, *v, *h]),
            [t, h, b] => Some([*t, *h, *b, *h]),
            [t, r, b, l] => Some([*t, *r, *b, *l]),
            _ => None,
        }
    }

    /// An `@page` `size` value in points: named sizes, lengths, and an
    /// optional `portrait`/`landscape` orientation (landscape swaps width
    /// and height). A lone length makes a square page.
    pub(crate) fn parse_page_size(val: &str) -> Option<(f32, f32)> {
        fn named(name: &str) -> Option<(f32, f32)> {
            Some(match name {
                "a5" => (419.53, 595.28),
                "a4" => (595.28, 841.89),
                "a3" => (841.89, 1190.55),
                "b5" => (498.90, 708.66),
                "b4" => (708.66, 1000.63),
                "letter" => (612.0, 792.0),
                "legal" => (612.0, 1008.0),
                "ledger" => (1224.0, 792.0),
                _ => return None,
            })
        }
        let mut lengths = Vec::new();
        let mut size = None;
        let mut landscape = false;
        for token in val.trim().to_lowercase().split_whitespace() {
            match token {
                "portrait" => {}
                "landscape" => landscape = true,
                "auto" => return None,
                t => {
                    if let Some(dim) = named(t) {
                        size = Some(dim);
                    } else if let Some(pt) = Self::parse_page_length(t) {
                        lengths.push(pt);
                    } else {
                        return None;
                    }
                }
            }
        }
        let mut dims = match (size, lengths.as_slice()) {
            (_, [w, h]) => (*w, *h),
            (_, [s]) => (*s, *s),
            (Some(d), []) => d,
            _ => return None,
        };
        if landscape {
            std::mem::swap(&mut dims.0, &mut dims.1);
        }
        Some(dims)
    }

    pub(crate) fn parse_color(val: &str) -> Option<(u8, u8, u8)> {
        let lowered = val.trim().to_lowercase();
        let v = lowered.as_str();
        if let Some(hex) = v.strip_prefix('#') {
            let digits: Vec<char> = hex.chars().collect();
            let expand = |c: char| c.to_digit(16).map(|d| (d * 17) as u8);
            return match digits.as_slice() {
                [r, g, b] => Some((expand(*r)?, expand(*g)?, expand(*b)?)),
                [r, g, b, _] => Some((expand(*r)?, expand(*g)?, expand(*b)?)),
                [r1, r2, g1, g2, b1, b2] => {
                    let n = |a: char, b: char| Some((a.to_digit(16)? * 16 + b.to_digit(16)?) as u8);
                    Some((n(*r1, *r2)?, n(*g1, *g2)?, n(*b1, *b2)?))
                }
                [r1, r2, g1, g2, b1, b2, _, _] => {
                    let n = |a: char, b: char| Some((a.to_digit(16)? * 16 + b.to_digit(16)?) as u8);
                    Some((n(*r1, *r2)?, n(*g1, *g2)?, n(*b1, *b2)?))
                }
                _ => None,
            };
        }
        if let Some(inner) = v
            .strip_prefix("rgba(")
            .or_else(|| v.strip_prefix("rgb("))
            .and_then(|s| s.strip_suffix(')'))
        {
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() >= 3 {
                let num = |s: &str| {
                    let s = s.trim();
                    if let Some(pct) = s.strip_suffix('%') {
                        pct.trim().parse::<f32>().ok().map(|n| (n * 2.55) as u8)
                    } else {
                        s.parse::<u8>().ok()
                    }
                };
                return Some((num(parts[0])?, num(parts[1])?, num(parts[2])?));
            }
            return None;
        }
        Some(match v {
            "black" => (0, 0, 0),
            "white" => (255, 255, 255),
            "red" => (255, 0, 0),
            "green" => (0, 128, 0),
            "blue" => (0, 0, 255),
            "yellow" => (255, 255, 0),
            "cyan" | "aqua" => (0, 255, 255),
            "magenta" | "fuchsia" => (255, 0, 255),
            "gray" | "grey" => (128, 128, 128),
            "darkgray" | "darkgrey" => (169, 169, 169),
            "lightgray" | "lightgrey" => (211, 211, 211),
            "orange" => (255, 165, 0),
            "purple" => (128, 0, 128),
            "brown" => (165, 42, 42),
            "navy" => (0, 0, 128),
            "teal" => (0, 128, 128),
            "olive" => (128, 128, 0),
            "maroon" => (128, 0, 0),
            _ => return None,
        })
    }

    /// An element length in points: absolute units, or `em`/`rem` against
    /// the element's own size. Page-relative `%` is rejected.
    pub(crate) fn parse_element_length(val: &str, base_pt: f32) -> Option<f32> {
        if let Some(pt) = Self::parse_page_length(val) {
            return Some(pt);
        }
        let v = val.trim().to_lowercase();
        if let Some(em) = v.strip_suffix("rem") {
            return em.trim().parse::<f32>().ok().map(|n| n * base_pt);
        }
        if let Some(em) = v.strip_suffix("em") {
            return em.trim().parse::<f32>().ok().map(|n| n * base_pt);
        }
        None
    }

    pub(crate) fn parse_size_pt(val: &str, base_pt: f32) -> Option<f32> {
        let lowered = val.trim().to_lowercase();
        let v = lowered.as_str();
        if let Some(px) = v.strip_suffix("px") {
            // CSS px -> print points (96px = 72pt).
            return px.trim().parse::<f32>().ok().map(|n| n * 0.75);
        }
        if let Some(pt) = v.strip_suffix("pt") {
            return pt.trim().parse::<f32>().ok();
        }
        if let Some(em) = v.strip_suffix("rem") {
            return em.trim().parse::<f32>().ok().map(|n| n * base_pt);
        }
        if let Some(em) = v.strip_suffix("em") {
            return em.trim().parse::<f32>().ok().map(|n| n * base_pt);
        }
        if let Some(pct) = v.strip_suffix('%') {
            return pct.trim().parse::<f32>().ok().map(|n| base_pt * n / 100.0);
        }
        // Bare number = points.
        v.parse::<f32>().ok()
    }

    pub(crate) fn parse_line_height(val: &str, size_pt: f32) -> Option<f32> {
        let lowered = val.trim().to_lowercase();
        let v = lowered.as_str();
        if v == "normal" {
            return None;
        }
        if let Some(px) = v.strip_suffix("px") {
            return px
                .trim()
                .parse::<f32>()
                .ok()
                .map(|n| n * 0.75 / size_pt.max(0.1));
        }
        if let Some(pt) = v.strip_suffix("pt") {
            return pt.trim().parse::<f32>().ok().map(|n| n / size_pt.max(0.1));
        }
        v.parse::<f32>().ok()
    }
}

/// A font resolved for PDF embedding: raw bytes plus the face index
/// (collections like `.ttc` hold several faces).
#[derive(Clone, Debug)]
pub(crate) struct EmbeddedFont {
    pub(crate) family: String,
    pub(crate) weight: fontdb::Weight,
    pub(crate) bytes: Vec<u8>,
    pub(crate) index: u32,
}

/// Fonts chosen for one export: per-line slots into a deduped list,
/// plus deduped embedded images with their own per-line slots.
pub(crate) struct PdfFontPlan {
    pub(crate) slots: Vec<Vec<usize>>,
    pub(crate) fonts: Vec<EmbeddedFont>,
    pub(crate) img_slots: Vec<Vec<usize>>,
    pub(crate) images: Vec<(Vec<u8>, &'static str)>,
}

/// Glyph advances for the fonts an export actually uses, in em units, so
/// line breaking and justification measure real text instead of guessing
/// from a character count. Characters a font lacks fall back to its space.
#[derive(Default)]
pub(crate) struct PdfMetrics {
    pub(crate) fonts: std::collections::HashMap<(String, bool, bool), PdfFontWidths>,
}

pub(crate) struct PdfFontWidths {
    pub(crate) widths: std::collections::HashMap<char, f32>,
    pub(crate) missing: f32,
}

impl PdfMetrics {
    pub(crate) fn key(family: Option<&str>, bold: bool, mono: bool) -> (String, bool, bool) {
        (WritingApp::font_key(family.unwrap_or_default()), bold, mono)
    }

    /// Width of `text` at `size` points, or None when that face was not
    /// resolved (the caller keeps its estimate).
    pub(crate) fn width(
        &self,
        text: &str,
        size: f32,
        family: Option<&str>,
        bold: bool,
        mono: bool,
    ) -> Option<f32> {
        let font = self.fonts.get(&Self::key(family, bold, mono))?;
        let em: f32 = text
            .chars()
            .map(|c| font.widths.get(&c).copied().unwrap_or(font.missing))
            .sum();
        Some(em * size)
    }
}

/// One laid-out PDF line: text, size, bold, color, alignment, leading,
/// baseline y (PDF points, bottom-up), CSS family if any, the base-14 font
/// used when no embeddable font applies, block left indent, extra first-line
/// indent (0 except on the first line of its block), and block right indent.
pub(crate) type PdfLine = (
    String,
    f32,
    bool,
    Option<(u8, u8, u8)>,
    ExportAlign,
    f32,
    f32,
    Option<String>,
    PdfFamily,
    f32,
    f32,
    f32,
);

/// One PDF item before pagination: like a line, but with a leading
/// multiplier and paragraph gap instead of a baseline — plus block indents
/// and page-break controls consumed by layout.
pub(crate) type PdfItem = (
    String,
    f32,
    bool,
    Option<(u8, u8, u8)>,
    ExportAlign,
    f32,
    f32,
    Option<String>,
    PdfFamily,
    f32,
    f32,
    f32,
    bool,
    bool,
);

/// A standalone image with decoded pixel size. Bytes are always present:
/// blocks whose source cannot be resolved become placeholder text instead.
#[derive(Clone)]
pub(crate) struct PdfImage {
    pub(crate) alt: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) kind: &'static str,
    pub(crate) w_px: u32,
    pub(crate) h_px: u32,
}

/// One laid-out PDF item: text or an image.
pub(crate) enum PdfBlock {
    Text(PdfItem),
    Image(PdfImage),
}

/// One laid-out PDF line: text with its baseline, or a placed image.
pub(crate) enum PdfPlaced {
    Text(PdfLine),
    Image(PdfPlacedImage),
}

/// An image with its page position and display size, all in points.
/// `top` is the top edge in bottom-up PDF coordinates.
pub(crate) struct PdfPlacedImage {
    pub(crate) alt: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) kind: &'static str,
    pub(crate) x: f32,
    pub(crate) top: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}
