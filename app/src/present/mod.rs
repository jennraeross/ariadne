//! Presentation: the slide model, the per-frame cache, the transport clock,
//! and the show's colour and font choices.

pub(crate) mod console;
pub(crate) mod render;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::{screenshot_deterministic, AttachedImage, Block, EmbeddedFont, WritingApp};

/// One presentation slide (iA Presenter model): the heading becomes the
/// slide title, visual blocks (bullets, quotes, code, images) render on
/// the slide, and plain paragraphs are speaker notes shown only to the
/// presenter. `title` is empty for untitled (`---`-split) slides.
#[derive(Clone, Default)]
pub(crate) struct Slide {
    pub(crate) title: String,
    pub(crate) visual: Vec<Block>,
    pub(crate) notes: Vec<Block>,
}

impl Slide {
    pub(crate) fn is_empty(&self) -> bool {
        self.title.is_empty() && self.visual.is_empty() && self.notes.is_empty()
    }

    /// Plain-text speaker notes, one paragraph per line.
    pub(crate) fn notes_text(&self) -> String {
        self.notes
            .iter()
            .map(|b| match b {
                Block::Para(t) => WritingApp::heading_plain_text(t),
                _ => String::new(),
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// How one slide uses its rectangle on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SlideLayout {
    /// Title plus visuals stacked in document order.
    Stacked,
    /// A lone image covers the whole slide.
    FullBleed,
    /// Text on one side, the slide's images covering the other half as a
    /// grid (one image fills the half, two stack, three-four form a 2x2
    /// with the third spanning the bottom row when alone). Only the first
    /// four images render. `true` puts the images on the left.
    Split { image_left: bool },
    /// Two to four images with no text: a full-slide 2x2 cover grid.
    /// Only the first four images render.
    Grid,
}

/// Presenter console tab: the slide deck or the theme styler.
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum PresentTab {
    #[default]
    Style,
    Slides,
}

impl PresentTab {
    pub(crate) fn title(self) -> &'static str {
        match self {
            PresentTab::Slides => "Slides",
            PresentTab::Style => "Style",
        }
    }
}

/// Slide aspect ratio for presenter exports. 16:9 is the default
/// widescreen size; 4:3 is the classic projector size. Both use the same
/// 7.5in height so text sizes transfer directly.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum PresentAspect {
    #[default]
    SixteenNine,
    FourThree,
}

impl PresentAspect {
    pub(crate) fn title(self) -> &'static str {
        match self {
            PresentAspect::SixteenNine => "16:9",
            PresentAspect::FourThree => "4:3",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            PresentAspect::SixteenNine => "16:9 Widescreen",
            PresentAspect::FourThree => "4:3 Classic",
        }
    }

    /// PDF page size in points (same 7.5in height either way).
    pub(crate) fn pdf_dims(self) -> (f32, f32) {
        match self {
            PresentAspect::SixteenNine => (960.0, 540.0),
            PresentAspect::FourThree => (720.0, 540.0),
        }
    }

    /// OOXML slide size in EMU.
    pub(crate) fn pptx_size(self) -> (i64, i64) {
        match self {
            PresentAspect::SixteenNine => (12_192_000, 6_858_000),
            PresentAspect::FourThree => (9_144_000, 6_858_000),
        }
    }
}

/// Resolved slide paint: an optional custom background plus the text
/// colors to use on it. `bg` is `None` when the app theme applies.
#[derive(Clone, Copy)]
pub(crate) struct SlideScheme {
    pub(crate) bg: Option<Color32>,
    pub(crate) bright: Color32,
    pub(crate) main: Color32,
    pub(crate) dim: Color32,
}

/// Cached presenter deck: parsed slides plus layouts for one sheet +
/// content hash. Rebuilt only when the sheet or its content changes, so
/// per-frame UI work clones instead of re-parsing markdown.
#[derive(Clone, Default)]
pub(crate) struct PresentSlidesCache {
    pub(crate) sheet: Option<usize>,
    pub(crate) content_hash: u64,
    pub(crate) slides: std::sync::Arc<Vec<Slide>>,
    pub(crate) layouts: std::sync::Arc<Vec<SlideLayout>>,
}

/// One background presenter-image decode job. Carries its own attachment
/// snapshot so the worker never touches the UI thread: it resolves,
/// decodes, and downscales off-thread, and the UI only uploads.
#[derive(Clone)]
pub(crate) struct PresentImageJob {
    pub(crate) src: String,
    pub(crate) attached: Vec<AttachedImage>,
    pub(crate) icloud_dir: Option<String>,
}

/// Finished background decode: `pixels` is `None` for missing/undecodable
/// images (permanent placeholder, never requeued).
pub(crate) struct PresentDecodedImage {
    pub(crate) src: String,
    pub(crate) image: Option<(u32, u32, Vec<u8>)>,
}

impl WritingApp {
    /// Viewport id of the presentation audience window.
    pub(crate) fn present_viewport_id() -> egui::ViewportId {
        egui::ViewportId::from_hash_of("ariadne-present-audience")
    }

    /// Live slides for the sheet under presentation, rebuilt every frame so
    /// edits apply immediately.
    pub(crate) fn present_slides(&self) -> Vec<Slide> {
        match self.present_sheet.and_then(|i| self.sheets.get(i)) {
            Some(sheet) => Self::slides_from_content(&Self::present_source(&sheet.content)),
            None => Vec::new(),
        }
    }

    /// The presentation body without the metadata lines the console reads,
    /// so a `talk: 5:00` line never shows up as prose, notes or a slide.
    /// Only the first lines are checked; the sheet itself keeps the line.
    pub(crate) fn present_source(content: &str) -> String {
        let has_meta = content
            .lines()
            .take(60)
            .any(|line| line.trim().to_ascii_lowercase().starts_with("talk:"));
        if !has_meta {
            return content.to_string();
        }
        let mut out = String::with_capacity(content.len());
        for line in content.lines() {
            if line.trim().to_ascii_lowercase().starts_with("talk:") {
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// Cheap hash of the presented sheet content for cache invalidation.
    pub(crate) fn present_content_hash(content: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut h);
        h.finish()
    }

    /// Refresh the cached deck when the sheet or its content changed.
    /// Hashing is O(n) but parsing + allocation is far heavier; no content
    /// clone is kept.
    pub(crate) fn refresh_present_cache(&mut self) {
        let (sheet, hash) = match self.present_sheet.and_then(|i| self.sheets.get(i)) {
            Some(sheet) => (
                self.present_sheet,
                Self::present_content_hash(&sheet.content),
            ),
            None => (None, 0),
        };
        let stale = match &self.present_slides_cache {
            Some(c) => c.sheet != sheet || c.content_hash != hash,
            None => true,
        };
        if stale {
            let slides: Vec<Slide> = match self.present_sheet.and_then(|i| self.sheets.get(i)) {
                Some(sheet) => Self::slides_from_content(&Self::present_source(&sheet.content)),
                None => Vec::new(),
            };
            let layouts = Self::slide_layouts(&slides);
            self.present_slides_cache = Some(PresentSlidesCache {
                sheet,
                content_hash: hash,
                slides: std::sync::Arc::new(slides),
                layouts: std::sync::Arc::new(layouts),
            });
        }
    }

    /// Cached slides (cheap `Arc` clone; single parse per content change).
    pub(crate) fn present_slides_cached(&mut self) -> std::sync::Arc<Vec<Slide>> {
        self.refresh_present_cache();
        self.present_slides_cache
            .as_ref()
            .map(|c| c.slides.clone())
            .unwrap_or_default()
    }

    /// Cached layouts (cheap `Arc` clone; single compute per content change).
    pub(crate) fn present_layouts_cached(&mut self) -> std::sync::Arc<Vec<SlideLayout>> {
        self.refresh_present_cache();
        self.present_slides_cache
            .as_ref()
            .map(|c| c.layouts.clone())
            .unwrap_or_default()
    }

    /// Cached slide count without cloning the deck.
    pub(crate) fn present_count_cached(&mut self) -> usize {
        self.refresh_present_cache();
        self.present_slides_cache
            .as_ref()
            .map(|c| c.slides.len())
            .unwrap_or(0)
    }

    /// Open or close presentation mode. Opening presents the primary export
    /// target (the focused sheet, or the first of a multi-selection).
    pub(crate) fn toggle_present(&mut self) {
        if self.present_window_open {
            self.close_present();
            return;
        }
        let targets = self.export_targets();
        let Some(&sheet) = targets.first() else {
            self.status = "Nothing to present".to_string();
            return;
        };
        self.present_sheet = Some(sheet);
        self.present_index = 0;
        self.present_notes_visible = true;
        self.present_started_at = None;
        self.present_window_open = true;
        self.present_window_placed = false;
        self.present_tab = PresentTab::Style;
        // Shell-first: paint text before queuing any image decodes.
        self.present_open_ticks = 0;
        self.present_image_pending.clear();
        self.present_image_failed.clear();
    }

    pub(crate) fn close_present(&mut self) {
        self.present_window_open = false;
        self.present_window_placed = false;
        self.present_sheet = None;
        self.present_index = 0;
        self.present_started_at = None;
        self.present_tab = PresentTab::Style;
        self.present_open_ticks = 0;
    }

    pub(crate) fn present_step(&mut self, delta: isize, total: usize) {
        if total == 0 {
            return;
        }
        let next = self.present_index as isize + delta;
        self.present_index = next.clamp(0, total as isize - 1) as usize;
    }

    /// Elapsed presentation seconds, excluding paused spans.
    pub(crate) fn present_elapsed_secs(&self, now: f64) -> f64 {
        if screenshot_deterministic() {
            return 0.0;
        }
        let Some(started) = self.present_started_at else {
            return 0.0;
        };
        let end = self.present_paused_at.unwrap_or(now);
        (end - started - self.present_paused_total).max(0.0)
    }

    /// Elapsed presentation time as `mm:ss` (or `h:mm:ss` past an hour).
    pub(crate) fn present_elapsed(&self, now: f64) -> String {
        if screenshot_deterministic() {
            return "00:00".to_string();
        }
        Self::clock_text(self.present_elapsed_secs(now))
    }

    /// `mm:ss`, or `h:mm:ss` past an hour.
    pub(crate) fn clock_text(secs: f64) -> String {
        let secs = secs.max(0.0) as u64;
        let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }

    /// The presentation's talk target, from a `talk: 5:00` line near the top
    /// of the presented sheet. None hides the target clause.
    pub(crate) fn present_talk_target(&self) -> Option<f64> {
        let sheet = self.present_sheet.and_then(|i| self.sheets.get(i))?;
        for line in sheet.content.lines().take(60) {
            let trimmed = line.trim();
            let lower = trimmed.to_ascii_lowercase();
            let Some(rest) = lower.strip_prefix("talk:") else {
                continue;
            };
            return Self::parse_clock(rest.trim());
        }
        None
    }

    /// `M:SS`, `MM:SS` or `H:MM:SS` as seconds.
    pub(crate) fn parse_clock(text: &str) -> Option<f64> {
        let mut secs = 0.0;
        let mut parts = 0;
        for piece in text.split(':') {
            let value: f64 = piece.trim().parse().ok()?;
            secs = secs * 60.0 + value;
            parts += 1;
            if parts > 3 {
                return None;
            }
        }
        (parts >= 2).then_some(secs)
    }

    /// Pause or resume the elapsed clock.
    pub(crate) fn present_toggle_pause(&mut self, now: f64) {
        if self.present_paused {
            if let Some(at) = self.present_paused_at {
                self.present_paused_total += (now - at).max(0.0);
            }
            self.present_paused_at = None;
            self.present_paused = false;
        } else {
            self.present_paused_at = Some(now);
            self.present_paused = true;
        }
    }

    /// Render one slide's title plus visuals (never the speaker notes).
    /// `scale` grows fonts and spacing for the big audience window.
    /// One layout per slide: a lone image goes full-bleed, one or more
    /// images alongside text split the slide (images grid the image half),
    /// text-free multi-image slides grid the whole slide, alternating the
    /// image side across split slides so consecutive ones mirror each other.
    /// Only the first four images render on split/grid slides; the handout
    /// still shows them all. Speaker notes never affect layout: the audience
    /// never sees them.
    pub(crate) fn slide_layouts(slides: &[Slide]) -> Vec<SlideLayout> {
        let mut splits = 0usize;
        slides
            .iter()
            .map(|s| {
                let images = s
                    .visual
                    .iter()
                    .filter(|b| matches!(b, Block::Image { .. }))
                    .count();
                let has_text = !s.title.is_empty()
                    || s.visual
                        .iter()
                        .any(|b| !matches!(b, Block::Image { .. } | Block::Para(_) | Block::Hr));
                if images == 1 && !has_text {
                    SlideLayout::FullBleed
                } else if images >= 1 && has_text {
                    splits += 1;
                    SlideLayout::Split {
                        image_left: splits % 2 == 0,
                    }
                } else if images >= 2 {
                    SlideLayout::Grid
                } else {
                    SlideLayout::Stacked
                }
            })
            .collect()
    }

    /// Hex string (`#rrggbb`) for a color, for the persisted style.
    pub(crate) fn present_color_hex(c: Color32) -> String {
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    }

    /// Parse a `#rrggbb` hex string (leading `#` optional, case-insensitive).
    pub(crate) fn present_color_from_hex(s: &str) -> Option<Color32> {
        let t = s.strip_prefix('#').unwrap_or(s);
        if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(t, 16).ok()?;
        Some(Color32::from_rgb(
            ((v >> 16) & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            (v & 0xff) as u8,
        ))
    }

    /// Parse a Coolors palette link such as
    /// `https://coolors.co/palette/ccd5ae-e9edc9-fefae0-faedcd-d4a373`
    /// into normalized `#rrggbb` colors (lowercase, capped at 8). Returns
    /// `None` when no valid codes are found. Pure string parsing: no
    /// network involved, so it works offline.
    pub(crate) fn present_colors_from_coolors_link(s: &str) -> Option<Vec<String>> {
        let t = s.trim();
        if !t.to_lowercase().contains("coolors.co") {
            return None;
        }
        let lower = t.to_lowercase();
        let marker = "palette/";
        let start = lower.find(marker)? + marker.len();
        // Cut at whitespace, query, fragment, or trailing slash content.
        let mut end = t.len();
        for (i, b) in t.bytes().enumerate().skip(start) {
            if b.is_ascii_whitespace() || b == b'?' || b == b'#' || b == b'/' {
                end = i;
                break;
            }
        }
        if end <= start {
            return None;
        }
        let mut out = Vec::new();
        for seg in t[start..end].split('-') {
            let hex = seg.strip_prefix('#').unwrap_or(seg);
            if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                out.push(format!("#{}", hex.to_lowercase()));
                if out.len() >= 8 {
                    break;
                }
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// Custom slide background for one slide index, rotating through the
    /// style colors (`slide i` uses `colors[i % len]`). `None` when no
    /// custom colors are set, or when none of them parse.
    pub(crate) fn slide_bg(&self, index: usize) -> Option<Color32> {
        let colors: Vec<Color32> = self
            .present_colors
            .iter()
            .filter_map(|s| Self::present_color_from_hex(s))
            .collect();
        if colors.is_empty() {
            return None;
        }
        Some(colors[index % colors.len()])
    }

    /// Paint scheme for one slide: the rotating background (if any) with
    /// black or white text picked for contrast, else the app theme colors.
    pub(crate) fn slide_scheme(&self, index: usize) -> SlideScheme {
        match self.slide_bg(index) {
            None => {
                let theme = self.theme;
                SlideScheme {
                    bg: None,
                    bright: theme.text_bright(),
                    main: theme.text_main(),
                    dim: theme.text_dim(),
                }
            }
            Some(bg) => {
                let lum =
                    (0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32) / 255.0;
                // `dim` (quotes, placeholders, counters) is `main` at reduced
                // alpha instead of a fixed gray: fixed grays vanish on
                // mid-tone backgrounds (e.g. 1.3:1 on Rainbow `#bd5d5d`),
                // while blending toward `main` keeps >=3:1 everywhere since
                // `main` itself is max-contrast. Italics still set quotes
                // apart from body text.
                if lum > 0.45 {
                    SlideScheme {
                        bg: Some(bg),
                        bright: Color32::BLACK,
                        main: Color32::from_rgb(24, 24, 24),
                        dim: Color32::from_rgba_unmultiplied(24, 24, 24, 225),
                    }
                } else {
                    SlideScheme {
                        bg: Some(bg),
                        bright: Color32::WHITE,
                        main: Color32::WHITE,
                        dim: Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                    }
                }
            }
        }
    }

    /// Static slide scheme for the export worker (no `&self`).
    pub(crate) fn present_scheme_for(
        present_colors: &[String],
        _theme_bg: Color32,
        theme_bright: Color32,
        theme_main: Color32,
        theme_dim: Color32,
        index: usize,
    ) -> SlideScheme {
        let colors: Vec<Color32> = present_colors
            .iter()
            .filter_map(|s| Self::present_color_from_hex(s))
            .collect();
        let bg = if colors.is_empty() {
            None
        } else {
            Some(colors[index % colors.len()])
        };
        match bg {
            None => SlideScheme {
                bg: None,
                bright: theme_bright,
                main: theme_main,
                dim: theme_dim,
            },
            Some(bg) => {
                let lum =
                    (0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32) / 255.0;
                if lum > 0.45 {
                    SlideScheme {
                        bg: Some(bg),
                        bright: Color32::BLACK,
                        main: Color32::from_rgb(24, 24, 24),
                        dim: Color32::from_rgba_unmultiplied(24, 24, 24, 225),
                    }
                } else {
                    SlideScheme {
                        bg: Some(bg),
                        bright: Color32::WHITE,
                        main: Color32::WHITE,
                        dim: Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                    }
                }
            }
        }
    }

    /// Static font queries for the export worker (takes an explicit db).
    pub(crate) fn query_system_font_static(
        db: &fontdb::Database,
        family: &str,
        bold: bool,
    ) -> Option<EmbeddedFont> {
        let id = db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: if bold {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            },
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        })?;
        let (bytes, index) = Self::face_bytes(db, id)?;
        let info = db.face(id)?;
        Some(EmbeddedFont {
            family: info
                .families
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| family.to_string()),
            weight: info.weight,
            bytes,
            index,
        })
    }

    /// Static generic font query for the export worker.
    pub(crate) fn query_generic_font_static(
        db: &fontdb::Database,
        mono: bool,
        bold: bool,
    ) -> Option<EmbeddedFont> {
        let fam = if mono {
            fontdb::Family::Monospace
        } else {
            fontdb::Family::SansSerif
        };
        let id = db.query(&fontdb::Query {
            families: &[fam],
            weight: if bold {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            },
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        })?;
        let (bytes, index) = Self::face_bytes(db, id)?;
        let info = db.face(id)?;
        Some(EmbeddedFont {
            family: info
                .families
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_default(),
            weight: info.weight,
            bytes,
            index,
        })
    }

    /// Static attached-font map for the export worker.
    pub(crate) fn attached_font_map_static(
        attached_fonts: &[String],
    ) -> (
        std::collections::HashMap<String, Vec<EmbeddedFont>>,
        Vec<String>,
    ) {
        let mut map: std::collections::HashMap<String, Vec<EmbeddedFont>> =
            std::collections::HashMap::new();
        let mut problems = Vec::new();
        for path in attached_fonts {
            match Self::probe_font_file(path) {
                Some((_, faces)) => {
                    for face in faces {
                        map.entry(Self::font_key(&face.family))
                            .or_default()
                            .push(face);
                    }
                }
                None => problems.push(format!("Font file not found or unreadable: {path}")),
            }
        }
        (map, problems)
    }

    /// Colors for a prebuilt theme by name. Slides rotate through these
    /// exactly like custom colors.
    pub(crate) fn present_preset_colors(name: &str) -> Vec<String> {
        Self::PRESENT_THEMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, cols)| cols.iter().map(|c| c.to_string()).collect())
            .unwrap_or_default()
    }

    /// Which prebuilt theme the current custom colors match, if any.
    /// Empty colors mean "follow the app theme" (`None` here too); callers
    /// distinguish via `present_colors.is_empty()`.
    pub(crate) fn present_preset_match(&self) -> Option<&'static str> {
        if self.present_colors.is_empty() {
            return None;
        }
        Self::PRESENT_THEMES
            .iter()
            .find(|(_, cols)| {
                self.present_colors == cols.iter().map(|c| c.to_string()).collect::<Vec<_>>()
            })
            .map(|(name, _)| *name)
    }

    /// Effective header font family: the split field, falling back to the
    /// legacy single font for older saves. `None` = built-in.
    pub(crate) fn present_header_family(&self) -> Option<String> {
        self.present_header_font
            .clone()
            .or_else(|| self.present_font_family.clone())
    }

    /// Effective body font family: the split field, falling back to the
    /// legacy single font for older saves. `None` = built-in.
    pub(crate) fn present_body_family(&self) -> Option<String> {
        self.present_body_font
            .clone()
            .or_else(|| self.present_font_family.clone())
    }

    /// egui family for one slide font choice: the chosen system font once
    /// bound, else the built-in proportional font. Mirrors the export
    /// preview's queued font loading so a fresh choice can never panic
    /// the layout.
    pub(crate) fn present_font_for(
        &mut self,
        ctx: &egui::Context,
        family: Option<String>,
        slot_prefix: &str,
    ) -> egui::FontFamily {
        let Some(family) = family else {
            return egui::FontFamily::Proportional;
        };
        let slot = format!("{slot_prefix} {family}");
        let named = egui::FontFamily::Name(slot.clone().into());
        if Self::preview_family_bound(ctx, &named) {
            return named;
        }
        if self.preview_fonts_queued.insert(slot.clone()) {
            let loaded = self
                .system_font_db()
                .and_then(|db| Self::query_regular_face(db, &family));
            if let Some((bytes, index)) = loaded {
                Self::merge_font_into_egui(ctx, &slot, bytes, index);
            }
        }
        egui::FontFamily::Proportional
    }

    /// egui family for slide headers (titles + subheadings).
    pub(crate) fn present_header_font(&mut self, ctx: &egui::Context) -> egui::FontFamily {
        let family = self.present_header_family();
        self.present_font_for(ctx, family, "Present header")
    }

    /// egui family for slide body text (bullets, quotes, placeholders).
    pub(crate) fn present_body_font(&mut self, ctx: &egui::Context) -> egui::FontFamily {
        let family = self.present_body_family();
        self.present_font_for(ctx, family, "Present body")
    }
}

impl WritingApp {
    /// Whether the presenter shell has painted and images may be queued.
    /// True outside presenter mode so the editor/export preview keeps its
    /// old immediate-queue behavior.
    pub(crate) fn present_shell_ready(&self) -> bool {
        if !self.present_window_open {
            return true;
        }
        self.present_open_ticks >= 2
    }

    /// Start the background presenter-image worker once per run.
    /// Browser build: never started (decodes run inline in `queue_present_image`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn kick_present_image_worker(&mut self) {
        if self.present_image_tx.is_some() {
            return;
        }
        let (job_tx, job_rx) = std::sync::mpsc::channel::<PresentImageJob>();
        let (res_tx, res_rx) = std::sync::mpsc::channel::<PresentDecodedImage>();
        self.present_image_tx = Some(job_tx);
        self.present_image_rx = Some(res_rx);
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let bytes = Self::resolve_image_bytes_uncached(
                    &job.attached,
                    job.icloud_dir.as_deref(),
                    &job.src,
                )
                .map(|(b, _)| b);
                let image = bytes
                    .and_then(|b| image::load_from_memory(&b).ok())
                    .map(|img| {
                        let img = if img.width().max(img.height()) > 1600 {
                            img.thumbnail(1600, 1600)
                        } else {
                            img
                        };
                        let rgba = img.to_rgba8();
                        let (w, h) = (rgba.width(), rgba.height());
                        (w, h, rgba.into_raw())
                    });
                if res_tx
                    .send(PresentDecodedImage {
                        src: job.src,
                        image,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    /// Queue one `src` for background decode (deduplicated). No-ops when
    /// already cached, pending, or failed.
    /// Browser build: threads don't exist on wasm, so decode inline and
    /// upload the texture immediately (each `src` still decodes only once).
    pub(crate) fn queue_present_image(&mut self, _ctx: &egui::Context, src: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let key = format!("ariadne-export-src:{src}");
            if self.image_textures.contains_key(&key) || self.present_image_failed.contains(src) {
                return;
            }
            let bytes = Self::resolve_image_bytes_uncached(
                &self.attached_images,
                self.icloud_dir.as_deref(),
                src,
            )
            .map(|(b, _)| b);
            let image = bytes
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|img| {
                    let img = if img.width().max(img.height()) > 1600 {
                        img.thumbnail(1600, 1600)
                    } else {
                        img
                    };
                    let rgba = img.to_rgba8();
                    let (w, h) = (rgba.width(), rgba.height());
                    (w, h, rgba.into_raw())
                });
            match image {
                Some((w, h, pixels)) if w > 0 && h > 0 => {
                    let handle = _ctx.load_texture(
                        key.clone(),
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        egui::TextureOptions::LINEAR,
                    );
                    self.image_textures.insert(key, handle);
                }
                _ => {
                    self.present_image_failed.insert(src.to_string());
                }
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self
                .image_textures
                .contains_key(&format!("ariadne-export-src:{src}"))
                || self.present_image_pending.contains(src)
                || self.present_image_failed.contains(src)
            {
                return;
            }
            self.kick_present_image_worker();
            let Some(tx) = &self.present_image_tx else {
                return;
            };
            let job = PresentImageJob {
                src: src.to_string(),
                attached: self.attached_images.clone(),
                icloud_dir: self.icloud_dir.clone(),
            };
            if tx.send(job).is_ok() {
                self.present_image_pending.insert(src.to_string());
            }
        }
    }

    /// Upload finished background decodes (a few per frame so big uploads
    /// never jank one frame). Call once per `update`.
    pub(crate) fn poll_present_images(&mut self, ctx: &egui::Context) {
        // Drain completed decodes without blocking; cap uploads per frame.
        let mut uploads = 0;
        loop {
            if uploads >= 4 {
                ctx.request_repaint();
                break;
            }
            let done = match &self.present_image_rx {
                Some(rx) => rx.try_recv().ok(),
                None => None,
            };
            let Some(res) = done else { break };
            self.present_image_pending.remove(&res.src);
            match res.image {
                Some((w, h, pixels)) if w > 0 && h > 0 => {
                    let key = format!("ariadne-export-src:{}", res.src);
                    let handle = ctx.load_texture(
                        key.clone(),
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        egui::TextureOptions::LINEAR,
                    );
                    self.image_textures.insert(key, handle);
                    uploads += 1;
                }
                _ => {
                    self.present_image_failed.insert(res.src);
                }
            }
        }
        if !self.present_image_pending.is_empty() {
            ctx.request_repaint();
        }
        // Keep the now-unused per-frame counter moving for any external
        // readers; uploads are capped above instead of decodes.
        self.image_decodes_this_frame = uploads;
    }

    /// Image sources for one slide, capped like the renderers (first 4).
    pub(crate) fn present_slide_image_srcs(slide: &Slide) -> Vec<String> {
        slide
            .visual
            .iter()
            .filter_map(|b| match b {
                Block::Image { src, .. } => Some(src.clone()),
                _ => None,
            })
            .take(4)
            .collect()
    }

    /// Whether the current slide's images are already uploaded (or proven
    /// missing, which renders as an instant placeholder). Used to keep the
    /// filmstrip on cheap summary cards until the audience slide is ready,
    /// so minis never queue ahead of the first audience paint. Never blocks:
    /// unqueued `src`s simply read as not-ready.
    pub(crate) fn present_current_images_ready(&self, slides: &[Slide], index: usize) -> bool {
        let Some(slide) = slides.get(index.min(slides.len().saturating_sub(1))) else {
            return true;
        };
        Self::present_slide_image_srcs(slide).iter().all(|src| {
            self.image_textures
                .contains_key(&format!("ariadne-export-src:{src}"))
                || self.present_image_failed.contains(src)
        })
    }

    /// Queue the current audience slide first, before the console filmstrip
    /// gets to queue. Call at the top of the presenter console so
    /// `show_present_windows` (which runs later in the same frame) wins the
    /// worker queue. Never decodes: just orders the background jobs.
    pub(crate) fn warm_present_current_images(&mut self, ctx: &egui::Context) {
        if !self.present_window_open {
            return;
        }
        if !self.present_shell_ready() {
            ctx.request_repaint();
            return;
        }
        let slides = self.present_slides_cached();
        if slides.is_empty() {
            return;
        }
        let idx = self.present_index.min(slides.len() - 1);
        for src in Self::present_slide_image_srcs(&slides[idx]) {
            self.queue_present_image(ctx, &src);
        }
        if !self.present_image_pending.is_empty() {
            ctx.request_repaint();
        }
    }
}
pub(crate) mod style;
