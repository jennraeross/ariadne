//! Spelling and grammar: the worker, the per-sheet lint cache, underlines,
//! and applying a suggestion.

use crate::{
    grammar, CachedLint, GrammarState, GrammarWorker, Instant, LintJob, LintResult, PendingLint,
    Sheet, SpellDialect, SystemTime, WritingApp, GRAMMAR_IDLE,
};

impl WritingApp {
    /// Sheet the style sidebar and grammar popup work on: the focused
    /// export target, falling back to the first one.
    pub(crate) fn grammar_focused_sheet(&self) -> Option<usize> {
        let targets = self.editor_targets();
        if targets.is_empty() {
            return None;
        }
        if targets.contains(&self.selected_sheet) {
            Some(self.selected_sheet)
        } else {
            Some(targets[0])
        }
    }

    /// Queue a background re-lint of `sel` when its content changed.
    /// Never blocks: a sheet with no cached pass lints right away on the
    /// worker, while edited sheets wait one idle second so typing (and
    /// big pastes) stay smooth and squiggles lag words, not letters.
    /// Split out so it can borrow sheets and grammar state separately.
    pub(crate) fn refresh_grammar_for_sheets(
        sheets: &[Sheet],
        grammar: &mut GrammarState,
        sel: usize,
    ) {
        // Browser build: threads don't exist on wasm, so lint synchronously
        // in the frame instead of queueing to the background worker. The
        // debounce below still applies; Harper itself is fast enough that
        // one sheet per idle frame stays smooth.
        if cfg!(target_arch = "wasm32") {
            Self::lint_grammar_sync(sheets, grammar, sel);
            return;
        }
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            grammar.pending.remove(&sel);
            grammar.inflight.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            grammar.pending.remove(&sel);
            return;
        }
        // Collect finished background lints. Only results matching the
        // current content hash and generation land in the cache; older
        // ones are stale and drop.
        if let Some(worker) = grammar.worker.as_ref() {
            while let Ok(res) = worker.results.try_recv() {
                grammar.inflight.remove(&res.sheet);
                if res.generation != grammar.generation {
                    continue;
                }
                if let Some(current) = sheets.get(res.sheet) {
                    if Self::hash_bytes(current.content.as_bytes()) == res.hash {
                        grammar.cache.insert(
                            res.sheet,
                            CachedLint {
                                hash: res.hash,
                                issues: res.issues,
                            },
                        );
                        grammar.pending.remove(&res.sheet);
                    }
                }
            }
            if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
                grammar.pending.remove(&sel);
                return;
            }
        }
        // This exact content is already queued or running.
        if grammar.inflight.get(&sel) == Some(&hash) {
            return;
        }
        // Debounce: the pending clock resets on every change, so it
        // measures one full idle second since typing stopped.
        let now = Instant::now();
        let last_change = match grammar.pending.entry(sel) {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if o.get().hash != hash {
                    o.insert(PendingLint {
                        hash,
                        last_change: now,
                    });
                    now
                } else {
                    o.get().last_change
                }
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(PendingLint {
                    hash,
                    last_change: now,
                });
                now
            }
        };
        if grammar.cache.contains_key(&sel) && now.duration_since(last_change) < GRAMMAR_IDLE {
            return;
        }
        let worker = grammar.worker.get_or_insert_with(|| {
            let (job_tx, job_rx) = std::sync::mpsc::channel::<LintJob>();
            let (res_tx, res_rx) = std::sync::mpsc::channel::<LintResult>();
            std::thread::spawn(move || Self::grammar_worker_loop(job_rx, res_tx));
            GrammarWorker {
                jobs: job_tx,
                results: res_rx,
            }
        });
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let job = LintJob {
            sheet: sel,
            hash,
            generation: grammar.generation,
            dialect: grammar.dialect,
            language: grammar.language.clone(),
            text: sheet.content.clone(),
            words: grammar::effective_words(&adds, &removes),
            ignored: grammar.ignored.clone(),
        };
        if worker.jobs.send(job).is_ok() {
            grammar.inflight.insert(sel, hash);
        } else {
            // Worker died; drop it so the next frame rebuilds it.
            grammar.worker = None;
        }
    }

    /// The checker for a language. English keeps Harper (its curated grammar
    /// and the chosen spelling variety); any other tag goes to craft-proof,
    /// which checks with an installed Hunspell dictionary (or reports that
    /// there is none).
    pub(crate) fn grammar_checker(
        words: &std::collections::BTreeSet<String>,
        dialect: SpellDialect,
        language: &str,
    ) -> grammar::Checker {
        let tag = language.trim();
        if tag.is_empty() || tag.to_ascii_lowercase().starts_with("en") {
            grammar::Checker::new(words, dialect.harper())
        } else {
            grammar::Checker::new_proof(words, craft_proof::ProofLang::from_tag(Some(tag)))
        }
    }

    /// Background lint loop for [`GrammarState::worker`]: owns one checker,
    /// rebuilding it only when the dictionary, variety or language changes.
    /// Jobs run strictly in order so every send gets its result and the
    /// main thread's hash/generation checks stay decisive.
    pub(crate) fn grammar_worker_loop(
        jobs: std::sync::mpsc::Receiver<LintJob>,
        results: std::sync::mpsc::Sender<LintResult>,
    ) {
        let mut checker: Option<grammar::Checker> = None;
        let mut built_for: u64 = 0;
        let mut built_dialect = SpellDialect::American;
        let mut built_language = String::new();
        while let Ok(job) = jobs.recv() {
            let fingerprint = grammar::dictionary_fingerprint(&job.words);
            let active = match checker.as_mut() {
                Some(c)
                    if built_for == fingerprint
                        && built_dialect == job.dialect
                        && built_language == job.language =>
                {
                    c
                }
                _ => {
                    checker = Some(Self::grammar_checker(
                        &job.words,
                        job.dialect,
                        &job.language,
                    ));
                    built_for = fingerprint;
                    built_dialect = job.dialect;
                    built_language = job.language.clone();
                    checker.as_mut().expect("just built")
                }
            };
            let issues = active.lint(&job.text, &job.ignored);
            let res = LintResult {
                sheet: job.sheet,
                hash: job.hash,
                generation: job.generation,
                issues,
            };
            if results.send(res).is_err() {
                break;
            }
        }
    }

    /// Synchronous lint for tests: the same result as the worker path,
    /// but immediate and deterministic (no debounce, no threads).
    #[cfg(test)]
    pub(crate) fn lint_grammar_for_tests(sheets: &[Sheet], grammar: &mut GrammarState, sel: usize) {
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            return;
        }
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let words = grammar::effective_words(&adds, &removes);
        let mut checker = Self::grammar_checker(&words, grammar.dialect, &grammar.language);
        let issues = checker.lint(&sheet.content, &grammar.ignored);
        grammar.cache.insert(sel, CachedLint { hash, issues });
    }

    /// Synchronous lint for the browser build: same result as the worker
    /// path, but immediate (no threads on wasm). Debounced by the caller:
    /// sheets with a fresh cache hit return at once, and edited sheets wait
    /// one idle second like native.
    pub(crate) fn lint_grammar_sync(sheets: &[Sheet], grammar: &mut GrammarState, sel: usize) {
        let Some(sheet) = sheets.get(sel) else {
            return;
        };
        if !grammar.enabled || sheet.content.chars().count() > grammar::MAX_LINT_CHARS {
            grammar.cache.remove(&sel);
            grammar.pending.remove(&sel);
            grammar.inflight.remove(&sel);
            return;
        }
        let hash = Self::hash_bytes(sheet.content.as_bytes());
        if grammar.cache.get(&sel).map(|c| c.hash) == Some(hash) {
            grammar.pending.remove(&sel);
            return;
        }
        // Debounce: the pending clock resets on every change, so it
        // measures one full idle second since typing stopped.
        let now = Instant::now();
        let last_change = match grammar.pending.entry(sel) {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if o.get().hash != hash {
                    o.insert(PendingLint {
                        hash,
                        last_change: now,
                    });
                    now
                } else {
                    o.get().last_change
                }
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(PendingLint {
                    hash,
                    last_change: now,
                });
                now
            }
        };
        if grammar.cache.contains_key(&sel) && now.duration_since(last_change) < GRAMMAR_IDLE {
            return;
        }
        let adds: Vec<String> = grammar.dict_adds.iter().cloned().collect();
        let removes: Vec<String> = grammar.dict_removes.iter().cloned().collect();
        let words = grammar::effective_words(&adds, &removes);
        let mut checker = Self::grammar_checker(&words, grammar.dialect, &grammar.language);
        let issues = checker.lint(&sheet.content, &grammar.ignored);
        grammar.cache.insert(sel, CachedLint { hash, issues });
        grammar.pending.remove(&sel);
    }

    /// Cached lint issues for one sheet, split by surface.
    pub(crate) fn grammar_inline_issues(grammar: &GrammarState, sel: usize) -> Vec<grammar::Issue> {
        grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind != grammar::IssueKind::Style)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn grammar_style_issues(grammar: &GrammarState, sel: usize) -> Vec<grammar::Issue> {
        grammar
            .cache
            .get(&sel)
            .map(|c| {
                c.issues
                    .iter()
                    .filter(|i| i.kind == grammar::IssueKind::Style)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Wavy underline segments for one char range, in screen space.
    /// Multi-row spans underline each overlapped row; rows are clamped to
    /// the span's start/end carets so whitespace isn't painted.
    pub(crate) fn grammar_underline(
        galley: &egui::Galley,
        galley_pos: egui::Pos2,
        start: usize,
        end: usize,
    ) -> Vec<(egui::Pos2, egui::Pos2)> {
        use egui::text::CCursor;
        let end = end.max(start);
        let start_c = galley.layout_from_cursor(CCursor::new(start));
        let end_c = galley.layout_from_cursor(CCursor::new(end));
        let (r0, r1) = (start_c.row, end_c.row);
        let mut out = Vec::new();
        for (ri, r) in galley.rows.iter().enumerate() {
            if ri < r0 || ri > r1 {
                continue;
            }
            let mut xs: Vec<f32> = r
                .glyphs
                .iter()
                .flat_map(|g| [g.pos.x, g.pos.x + g.advance_width])
                .collect();
            if xs.is_empty() {
                continue;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let row_left = xs[0];
            let row_right = xs[xs.len() - 1];
            let x0 = if ri == r0 {
                galley.pos_from_cursor(CCursor::new(start)).center().x
            } else {
                row_left
            };
            let x1 = if ri == r1 {
                galley.pos_from_cursor(CCursor::new(end)).center().x
            } else {
                row_right
            };
            let (x0, mut x1) = (x0.min(x1), x0.max(x1));
            if x1 - x0 < 3.0 {
                x1 = x0 + 3.0;
            }
            let y = galley_pos.y + r.rect().max.y - 2.0;
            out.push((
                egui::pos2(galley_pos.x + x0, y),
                egui::pos2(galley_pos.x + x1, y),
            ));
        }
        out
    }

    /// Shorten a suggestion label for the fix popup.
    pub(crate) fn truncate_suggestion(text: &str) -> String {
        const MAX: usize = 40;
        if text.chars().count() <= MAX {
            return text.to_string();
        }
        let mut out: String = text.chars().take(MAX - 1).collect();
        out.push('…');
        out
    }

    /// Whether covered text is a single dictionary-able word.
    pub(crate) fn is_single_word(text: &str) -> bool {
        let t = text.trim();
        !t.is_empty() && t.chars().count() <= 60 && !t.contains(char::is_whitespace)
    }

    /// Apply one suggestion to a sheet, move the caret past the fix, and
    /// save. Returns false when the span no longer applies.
    pub(crate) fn apply_grammar_suggestion(
        &mut self,
        ctx: &egui::Context,
        sel: usize,
        start: usize,
        end: usize,
        suggestion: &grammar::AppliedSuggestion,
    ) -> bool {
        let edit_id = self.editor_widget_id(sel);
        let Some(sheet) = self.sheets.get_mut(sel) else {
            return false;
        };
        let Some(next) = grammar::apply_at(&sheet.content, start, end, suggestion) else {
            return false;
        };
        let advance = match suggestion {
            grammar::AppliedSuggestion::Replace(t) => start + t.chars().count(),
            grammar::AppliedSuggestion::InsertAfter(t) => end + t.chars().count(),
            grammar::AppliedSuggestion::Remove => start,
        };
        sheet.content = next;
        sheet.modified = SystemTime::now();
        if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(advance),
                )));
            egui::TextEdit::store_state(ctx, edit_id, state);
            ctx.memory_mut(|m| m.request_focus(edit_id));
        }
        self.save_library();
        self.status = "Applied suggestion".to_string();
        true
    }
}
