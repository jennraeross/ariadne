//! Internal links, backlinks, the outline popup, and jumping to offsets.

use std::sync::Arc;

use crate::icons as icon;
use egui::{RichText, ScrollArea, Vec2};

use crate::WritingApp;

impl WritingApp {
    /// Move the editor caret to a character offset and focus it (the editor
    /// scrolls to follow). Creates editor state if needed and clamps the
    /// offset so stale jumps stay harmless.
    /// Char offset of the heading whose TOC slug matches `slug`.
    pub(crate) fn heading_offset_in(&self, idx: usize, slug: &str) -> Option<usize> {
        let content = &self.sheets.get(idx)?.content;
        Self::outline_entries(content)
            .into_iter()
            .find(|e| Self::toc_slug(&e.title).eq_ignore_ascii_case(slug))
            .map(|e| e.offset)
    }

    /// Follow an internal link and return true when it was one.
    /// Supported forms:
    /// - `#heading-slug` — a heading in the current sheet
    /// - `ariadne://<sheet-uuid>` or `ariadne://<sheet-uuid>#heading-slug`
    /// - `sheet:<sheet-uuid>` (same, short form)
    pub(crate) fn follow_internal_link(
        &mut self,
        ctx: &egui::Context,
        sel: usize,
        url: &str,
    ) -> bool {
        let url = url.trim();
        if let Some(slug) = url.strip_prefix('#') {
            if let Some(offset) = self.heading_offset_in(sel, slug) {
                self.jump_to_offset(ctx, sel, offset);
                self.status = format!("Jumped to {slug}");
            } else {
                self.status = format!("No heading matches #{slug}");
            }
            return true;
        }
        let rest = url
            .strip_prefix("ariadne://")
            .or_else(|| url.strip_prefix("sheet:"));
        let Some(rest) = rest else {
            return false;
        };
        let (target, fragment) = match rest.split_once('#') {
            Some((target, fragment)) => (target, Some(fragment)),
            None => (rest, None),
        };
        let target = target.trim_matches('/').trim_start_matches("sheet/");
        let Some(idx) = self.sheets.iter().position(|s| s.id == target) else {
            self.status = "Internal link target not found".to_string();
            return true;
        };
        if idx != sel {
            self.select_single_sheet(idx);
        }
        if let Some(slug) = fragment {
            if let Some(offset) = self.heading_offset_in(idx, slug) {
                self.jump_to_offset(ctx, idx, offset);
            }
        } else {
            self.jump_to_offset(ctx, idx, 0);
        }
        let title = Self::inferred_title(&self.sheets[idx].content);
        self.status = format!("Opened link to {title}");
        true
    }

    /// Markdown links in `content` as `(text, url)` pairs, for backlinks.
    pub(crate) fn internal_links_in(content: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut search = 0;
        while let Some(open_rel) = content[search..].find('[') {
            let open = search + open_rel;
            let Some(close_rel) = content[open..].find(']') else {
                break;
            };
            let close = open + close_rel;
            if let Some(rest) = content[close..].strip_prefix("](") {
                if let Some(end_rel) = rest.find(')') {
                    let url = rest[..end_rel].trim();
                    let text = content[open + 1..close].trim();
                    if url.starts_with("ariadne://") || url.starts_with("sheet:") {
                        out.push((text.to_string(), url.to_string()));
                    }
                    search = close + 2 + end_rel + 1;
                    continue;
                }
            }
            search = open + 1;
        }
        out
    }

    /// Sheets in the library that link to `idx`, as
    /// `(source sheet index, link text)`. Self-links are excluded.
    pub(crate) fn backlinks_for(&self, idx: usize) -> Vec<(usize, String)> {
        let Some(target) = self.sheets.get(idx).map(|s| s.id.clone()) else {
            return Vec::new();
        };
        let stamp = self.library_stamp();
        if let Some((cached_stamp, cached_target, cached)) = self.backlinks_cache.borrow().as_ref()
        {
            if *cached_stamp == stamp && cached_target == &target {
                return Self::backlink_indices(self, cached);
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for (si, sheet) in self.sheets.iter().enumerate() {
            if si == idx || sheet.trashed {
                continue;
            }
            for (text, url) in self.sheet_links(si).iter() {
                let rest = url
                    .strip_prefix("ariadne://")
                    .or_else(|| url.strip_prefix("sheet:"))
                    .unwrap_or(url);
                let link_target = rest
                    .split_once('#')
                    .map(|(t, _)| t)
                    .unwrap_or(rest)
                    .trim_matches('/')
                    .trim_start_matches("sheet/");
                if link_target == target {
                    out.push((
                        sheet.id.clone(),
                        if text.trim().is_empty() {
                            self.sheet_title(si)
                        } else {
                            text.clone()
                        },
                    ));
                }
            }
        }
        let cached = Arc::new(out);
        *self.backlinks_cache.borrow_mut() = Some((stamp, target, cached.clone()));
        Self::backlink_indices(self, &cached)
    }

    /// Map cached `(source UUID, link text)` pairs to current indices.
    pub(crate) fn backlink_indices(
        app: &WritingApp,
        links: &[(String, String)],
    ) -> Vec<(usize, String)> {
        links
            .iter()
            .filter_map(|(uuid, text)| {
                app.sheets
                    .iter()
                    .position(|s| &s.id == uuid)
                    .map(|i| (i, text.clone()))
            })
            .collect()
    }

    pub(crate) fn jump_to_offset(&mut self, ctx: &egui::Context, sel: usize, char_offset: usize) {
        let max = self
            .sheets
            .get(sel)
            .map(|s| s.content.chars().count())
            .unwrap_or(0);
        let edit_id = self.editor_widget_id(sel);
        let mut state = egui::TextEdit::load_state(ctx, edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(char_offset.min(max)),
            )));
        egui::TextEdit::store_state(ctx, edit_id, state);
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    /// Outline popup: the current sheet's headings; clicking one moves the
    /// editor caret there (the editor scrolls to follow it).
    pub(crate) fn show_outline_popup(&mut self, ctx: &egui::Context) {
        if !self.outline_open {
            return;
        }
        let mut open = true;
        let mut jump: Option<(usize, usize)> = None;
        let mut copy_link: Option<String> = None;
        let sel = self.selected_sheet;
        let sheet_id = self
            .sheets
            .get(sel)
            .map(|s| s.id.clone())
            .unwrap_or_default();
        let title = self
            .sheets
            .get(sel)
            .map(|s| Self::inferred_title(&s.content))
            .unwrap_or_else(|| "Untitled".to_string());
        let entries = self
            .sheets
            .get(sel)
            .map(|s| Self::outline_entries(&s.content))
            .unwrap_or_default();
        egui::Window::new(format!("Outline — {title}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(300.0, 140.0))
            .show(ctx, |ui| {
                if entries.is_empty() {
                    ui.label(
                        RichText::new("No headings in this sheet yet.")
                            .small()
                            .color(self.theme.text_dim()),
                    );
                    return;
                }
                ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in &entries {
                            ui.horizontal(|ui| {
                                ui.add_space((entry.level.saturating_sub(1)) as f32 * 14.0);
                                let label = if entry.level == 1 {
                                    RichText::new(&entry.title).strong()
                                } else {
                                    RichText::new(&entry.title)
                                };
                                if ui.selectable_label(false, label).clicked() {
                                    jump = Some((sel, entry.offset));
                                }
                                let slug = Self::toc_slug(&entry.title);
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(icon::LINK)
                                            .size(10.0)
                                            .color(self.theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Copy an internal link to this heading")
                                .clicked()
                                .then(|| {
                                    copy_link = Some(format!("ariadne://{sheet_id}#{slug}"));
                                });
                            });
                        }
                    });
            });
        if let Some((sel, offset)) = jump {
            self.jump_to_offset(ctx, sel, offset);
            self.outline_open = false;
        }
        if let Some(link) = copy_link {
            ctx.copy_text(link.clone());
            self.status = format!("Copied internal link {link}");
        }
        if !open {
            self.outline_open = false;
        }
    }
}
