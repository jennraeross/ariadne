//! Word counts, reading time, the daily goal and the progress ring.

use std::sync::Arc;

use egui::{Color32, FontId, Vec2};

use crate::{days_from_civil, WritingApp, UNIX_EPOCH};

impl WritingApp {
    pub(crate) fn counts(text: &str) -> (usize, usize) {
        let chars = text.chars().count();
        let words = text.lines().map(Self::count_line_words).sum();
        (words, chars)
    }

    /// Word count for one Markdown line: strip the structural marker(s)
    /// (`#`, `>`, list/task bullets, ordered numbers, fences) and ignore
    /// punctuation-only tokens. Characters stay raw source characters;
    /// this only keeps `-`, `---`, `|` and `#` from inflating word goals.
    pub(crate) fn count_line_words(line: &str) -> usize {
        let mut t = line.trim();
        if t.is_empty() || t.starts_with("```") || Self::is_image_line(t) {
            return 0;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes > 0 {
            let rest = &t[hashes..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                t = rest.trim_start();
            }
        }
        while let Some(rest) = t.strip_prefix('>') {
            t = rest.trim_start();
        }
        for prefix in [
            "- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "* [X] ", "+ [ ] ", "- ", "* ", "+ ",
        ] {
            if let Some(rest) = t.strip_prefix(prefix) {
                t = rest.trim_start();
                break;
            }
        }
        if let Some(pos) = t.find(['.', ')']) {
            if pos <= 3
                && t[..pos].chars().all(|c| c.is_ascii_digit())
                && t[pos + 1..].starts_with(' ')
            {
                t = t[pos + 2..].trim_start();
            }
        }
        t.split_whitespace()
            .filter(|word| word.chars().any(|c| c.is_alphanumeric()))
            .count()
    }

    /// Cached (words, chars) for a sheet. Invalidated by `modified`, so
    /// typing recomputes one sheet instead of every visible card.
    pub(crate) fn sheet_metrics(&self, idx: usize) -> (usize, usize) {
        let Some(sheet) = self.sheets.get(idx) else {
            return (0, 0);
        };
        if let Some((modified, words, chars)) = self.metrics_cache.borrow().get(&sheet.id).copied()
        {
            if modified == sheet.modified {
                return (words, chars);
            }
        }
        let (words, chars) = Self::counts(&sheet.content);
        self.metrics_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, words, chars));
        (words, chars)
    }

    /// Cached title + preview for a sheet card.
    pub(crate) fn sheet_title_preview(&self, idx: usize) -> Arc<(String, String)> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(("Untitled".to_string(), "Empty sheet".to_string()));
        };
        if let Some((modified, value)) = self.card_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let title = Self::inferred_title(&sheet.content);
        let preview = Self::sheet_preview(&title, &sheet.content);
        let value = Arc::new((title, preview));
        self.card_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    pub(crate) fn sheet_title(&self, idx: usize) -> String {
        self.sheet_title_preview(idx).0.clone()
    }

    /// Cached lowercased body, for sheet search.
    pub(crate) fn sheet_lower(&self, idx: usize) -> Arc<String> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(String::new());
        };
        if let Some((modified, value)) = self.lower_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let value = Arc::new(sheet.content.to_lowercase());
        self.lower_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    /// Search predicate using the cached title/body, so a search box open
    /// over a large library does not re-lowercase every sheet each frame.
    pub(crate) fn sheet_matches_cached(&self, idx: usize, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let Some(sheet) = self.sheets.get(idx) else {
            return false;
        };
        if self.sheet_lower(idx).as_str().contains(&q) {
            return true;
        }
        if self.sheet_title(idx).to_lowercase().contains(&q) {
            return true;
        }
        sheet.keywords.iter().any(|k| k.to_lowercase().contains(&q))
    }

    /// Cached Markdown links for a sheet, reused by backlinks.
    pub(crate) fn sheet_links(&self, idx: usize) -> Arc<Vec<(String, String)>> {
        let Some(sheet) = self.sheets.get(idx) else {
            return Arc::new(Vec::new());
        };
        if let Some((modified, value)) = self.links_cache.borrow().get(&sheet.id) {
            if *modified == sheet.modified {
                return value.clone();
            }
        }
        let value = Arc::new(Self::internal_links_in(&sheet.content));
        self.links_cache
            .borrow_mut()
            .insert(sheet.id.clone(), (sheet.modified, value.clone()));
        value
    }

    /// Cheap fingerprint of sheet ids+modified times, used to cache the
    /// dashboard's backlink scan.
    pub(crate) fn library_stamp(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for sheet in &self.sheets {
            for b in sheet.id.as_bytes() {
                h ^= *b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            let t = sheet
                .modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            h ^= t;
            h = h.wrapping_mul(0x100000001b3);
            h ^= sheet.content.len() as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    /// Reading time at a relaxed 220 words/minute; 0 words reads as 0 min.
    pub(crate) fn reading_minutes(words: usize) -> usize {
        if words == 0 {
            0
        } else {
            ((words as f32) / 220.0).ceil() as usize
        }
    }

    /// Group digits for the dashboard facts (1,208 rather than 1208).
    pub(crate) fn thousands(n: usize) -> String {
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    /// A circular goal gauge: track, progress arc, and a centred label
    /// plus optional caption. Sized by `diameter` and painted with the
    /// caller's theme colours.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn progress_ring(
        ui: &mut egui::Ui,
        diameter: f32,
        fraction: f32,
        label: &str,
        caption: &str,
        accent: Color32,
        track: Color32,
        text: Color32,
        dim: Color32,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), egui::Sense::hover());
        let stroke = (diameter * 0.09).clamp(3.0, 7.0);
        let radius = (diameter - stroke) * 0.5;
        let center = rect.center();
        let painter = ui.painter();
        painter.circle_stroke(center, radius, egui::Stroke::new(stroke, track));
        let sweep = (fraction.clamp(0.0, 1.0) * std::f32::consts::TAU).max(0.0);
        if sweep > 0.001 {
            let steps = (sweep * 18.0).ceil().max(8.0) as usize;
            let mut points = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let angle = -std::f32::consts::FRAC_PI_2 + sweep * (i as f32 / steps as f32);
                points.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
            }
            painter.add(egui::Shape::line(points, egui::Stroke::new(stroke, accent)));
        }
        if caption.is_empty() {
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional((diameter * 0.24).clamp(10.0, 17.0)),
                text,
            );
        } else {
            painter.text(
                center + egui::vec2(0.0, -diameter * 0.06),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional((diameter * 0.22).clamp(10.0, 16.0)),
                text,
            );
            painter.text(
                center + egui::vec2(0.0, diameter * 0.18),
                egui::Align2::CENTER_CENTER,
                caption,
                FontId::proportional((diameter * 0.12).clamp(8.0, 10.0)),
                dim,
            );
        }
        response
    }

    /// Words in the current selection: the same sheets the editor and the
    /// status bar count.
    pub(crate) fn selection_words(&self) -> usize {
        self.export_targets()
            .iter()
            .map(|i| self.sheet_metrics(*i).0)
            .sum()
    }

    /// Fraction of the word goal reached, or `None` when no goal is set.
    /// Over-goal progress reports above 1.0 so the caller can celebrate.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn goal_progress(&self) -> Option<f32> {
        if self.word_goal == 0 {
            None
        } else {
            Some(self.selection_words() as f32 / self.word_goal as f32)
        }
    }

    /// Commit the sidebar's goal draft as the new word target. Returns
    /// true when the draft parsed to 1 or more words; anything else
    /// leaves the goal alone and explains why in the status line.
    pub(crate) fn commit_goal_draft(&mut self) -> bool {
        match self.goal_draft.trim().parse::<u32>() {
            Ok(n) if n >= 1 => {
                self.word_goal = n;
                self.goal_draft = n.to_string();
                self.save_library();
                self.status = format!("Writing goal set: {n} words");
                true
            }
            _ => {
                self.status = "Enter a word count of 1 or more".to_string();
                false
            }
        }
    }

    /// Total editable words in the library, excluding trash and material.
    pub(crate) fn total_library_words(&self) -> u64 {
        let indices: Vec<usize> = self
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.trashed && !s.material)
            .map(|(i, _)| i)
            .collect();
        indices
            .into_iter()
            .map(|i| self.sheet_metrics(i).0 as u64)
            .sum()
    }

    /// Re-baseline the daily word counter after a change that adds or
    /// removes text without typing (trash/restore, material toggles, sync
    /// merges, imports), so those words are not recorded as "written today".
    pub(crate) fn reset_word_baseline(&mut self) {
        self.last_counted_words = Some(self.total_library_words());
    }

    /// UTC date key (`YYYY-MM-DD`) used by the daily metric store.
    pub(crate) fn today_key() -> String {
        let (year, month, day) = Self::local_today_parts();
        format!("{year:04}-{month:02}-{day:02}")
    }

    /// Today's calendar date in the user's local timezone. Daily goals and
    /// streaks must roll over at local midnight, not UTC (a UTC key moved
    /// the writing day at 17:00 for US-Pacific users).
    pub(crate) fn local_today_parts() -> (i64, u32, u32) {
        #[cfg(target_arch = "wasm32")]
        {
            let date = js_sys::Date::new_0();
            (
                date.get_full_year() as i64,
                date.get_month() as u32 + 1,
                date.get_date() as u32,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // jiff reads the operating system's local timezone.
            let today = jiff::Zoned::now().date();
            (
                today.year() as i64,
                today.month() as u32,
                today.day() as u32,
            )
        }
    }

    /// Local day index (days since 1970-01-01), for the 14-day chart and
    /// deadline countdown.
    pub(crate) fn local_today_day() -> i64 {
        let (year, month, day) = Self::local_today_parts();
        days_from_civil(year, month, day)
    }

    /// Words written today (positive deltas only).
    pub(crate) fn today_daily_words(&self) -> u64 {
        self.daily_words
            .get(&Self::today_key())
            .copied()
            .unwrap_or(0)
    }

    /// Turn library-word growth into a daily words-written delta. Runs at
    /// most once a second; deletions lower the baseline without erasing
    /// earlier progress. Saves the store periodically while writing.
    pub(crate) fn maybe_track_daily_words(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now - self.last_metrics_tick < 1.0 {
            return;
        }
        self.last_metrics_tick = now;
        let current = self.total_library_words();
        if let Some(previous) = self.last_counted_words {
            if current > previous {
                let delta = current - previous;
                let key = Self::today_key();
                *self.daily_words.entry(key).or_insert(0) += delta;
                if now - self.last_metrics_save >= 30.0 {
                    self.last_metrics_save = now;
                    self.save_library();
                }
            }
        }
        self.last_counted_words = Some(current);
        if self.last_metrics_save == 0.0 {
            self.last_metrics_save = now;
        }
    }

    /// Whole days from today to the deadline (negative = past).
    pub(crate) fn deadline_days_left(&self) -> Option<i64> {
        let deadline = self.deadline?;
        let secs = deadline.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        let deadline_day = secs.div_euclid(86_400);
        Some(deadline_day - Self::local_today_day())
    }

    /// Words per day needed to hit the deadline target.
    pub(crate) fn required_daily_words(&self) -> Option<u64> {
        let target = self.deadline_target as u64;
        if target == 0 {
            return None;
        }
        let remaining = target.saturating_sub(self.total_library_words());
        let days = self.deadline_days_left().unwrap_or(0).max(1) as u64;
        Some(remaining.div_ceil(days))
    }
}
