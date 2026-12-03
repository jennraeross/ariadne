//! Sheet history: snapshots on disk, automatic snapshots, restore, and the
//! history sidebar.

use egui::{Color32, RichText, ScrollArea, Vec2};
use std::path::PathBuf;

use crate::icons as icon;
use crate::{format_created_date, Snapshot, SystemTime, WritingApp, UNIX_EPOCH};

impl WritingApp {
    /// Current Unix time in seconds; 0 when the clock is unavailable.
    pub(crate) fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Creation time for a sheet: the recorded date, or its last-modified
    /// time for saves that predate creation tracking.
    pub(crate) fn sheet_created(&self, idx: usize) -> SystemTime {
        self.sheets
            .get(idx)
            .map(|s| self.created_dates.get(&s.id).copied().unwrap_or(s.modified))
            .unwrap_or(UNIX_EPOCH)
    }

    /// Record a corrected creation date for a sheet and persist it.
    pub(crate) fn set_sheet_created(&mut self, idx: usize, at: SystemTime) {
        let Some(id) = self.sheets.get(idx).map(|s| s.id.clone()) else {
            return;
        };
        self.created_dates.insert(id, at);
        self.status = format!("Created date set to {}", format_created_date(at));
        self.save_library();
    }

    /// Sidecar file next to the library holding snapshots. History is
    /// best-effort data: a missing or corrupt file just means no history.
    pub(crate) fn history_path() -> Option<PathBuf> {
        Self::library_path()?
            .parent()
            .map(|d| d.join("history.json"))
    }

    /// Load previously saved snapshots, silently ignoring anything unreadable.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn load_history(&mut self) {
        // Browser build: snapshots persist in their own localStorage slot.
        #[cfg(target_arch = "wasm32")]
        {
            let Some(text) = crate::web::load_text(crate::web::HISTORY_KEY) else {
                return;
            };
            let Ok(raw): Result<std::collections::HashMap<String, Vec<Snapshot>>, _> =
                serde_json::from_str(&text)
            else {
                return;
            };
            let mut history = std::collections::HashMap::new();
            for (k, mut snaps) in raw {
                let Ok(idx) = k.parse::<usize>() else {
                    continue;
                };
                snaps.truncate(Self::MAX_SNAPSHOTS);
                if !snaps.is_empty() {
                    history.insert(idx, snaps);
                }
            }
            self.history = history;
            return;
        }
        let Some(path) = Self::history_path() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(raw): Result<std::collections::HashMap<String, Vec<Snapshot>>, _> =
            serde_json::from_str(&text)
        else {
            return;
        };
        let mut history = std::collections::HashMap::new();
        for (k, mut snaps) in raw {
            let Ok(idx) = k.parse::<usize>() else {
                continue;
            };
            snaps.truncate(Self::MAX_SNAPSHOTS);
            if !snaps.is_empty() {
                history.insert(idx, snaps);
            }
        }
        self.history = history;
    }

    /// Persist snapshots; failures are swallowed like the library save.
    /// Browser build: a localStorage slot instead of the sidecar file.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn save_history(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let raw: std::collections::HashMap<String, &Vec<Snapshot>> = self
                .history
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            if let Ok(text) = serde_json::to_string(&raw) {
                crate::web::store_text(crate::web::HISTORY_KEY, &text);
            }
            return;
        }
        let Some(path) = Self::history_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        let raw: std::collections::HashMap<String, &Vec<Snapshot>> = self
            .history
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        if let Ok(text) = serde_json::to_string(&raw) {
            let _ = std::fs::write(path, text);
        }
    }

    /// Record the current content of a sheet unless it matches the newest
    /// snapshot. Keeps the list bounded; returns whether anything changed.
    pub(crate) fn snapshot_sheet(&mut self, idx: usize) -> bool {
        let Some(content) = self.sheets.get(idx).map(|s| s.content.clone()) else {
            return false;
        };
        let now = Self::now_secs();
        let list = self.history.entry(idx).or_default();
        if list.last().is_some_and(|s| s.content == content) {
            return false;
        }
        list.push(Snapshot {
            content,
            at: now,
            manual: false,
        });
        while list.len() > Self::MAX_SNAPSHOTS {
            list.remove(0);
        }
        self.save_history();
        true
    }

    /// Restore a snapshot's content into its sheet. Records the current
    /// content first so a mistaken restore is itself undoable, then saves.
    pub(crate) fn restore_snapshot(&mut self, idx: usize, snap: usize) -> bool {
        let content = match self.history.get(&idx).and_then(|l| l.get(snap)) {
            Some(s) => s.content.clone(),
            None => return false,
        };
        // Snapshot the about-to-be-replaced content first.
        self.snapshot_sheet(idx);
        let Some(sheet) = self.sheets.get_mut(idx) else {
            return false;
        };
        sheet.content = content;
        sheet.modified = SystemTime::now();
        self.status = format!("Restored {}", Self::inferred_title(&sheet.content));
        self.save_library();
        self.save_history();
        true
    }

    /// Drop a sheet's history and shift higher indices down after a
    /// permanent deletion. Trash/restore keep indices stable and need this.
    /// Keys shift in ascending order so no entry overwrites another.
    pub(crate) fn forget_history_above(&mut self, removed: usize) {
        if !self.history.keys().any(|&k| k >= removed) {
            return;
        }
        self.history.remove(&removed);
        let mut keys: Vec<usize> = self
            .history
            .keys()
            .copied()
            .filter(|&k| k > removed)
            .collect();
        keys.sort_unstable();
        for k in keys {
            if let Some(list) = self.history.remove(&k) {
                self.history.insert(k - 1, list);
            }
        }
        self.save_history();
    }

    /// Snapshot any export target whose content changed since its newest
    /// snapshot, at most once per [`Self::AUTOSNAPSHOT_SECS`]. Runs every
    /// frame; the comparisons are cheap string equality checks.
    pub(crate) fn maybe_autosnapshot(&mut self) {
        let now = Self::now_secs();
        let mut changed = false;
        let targets = self.editor_targets();
        for i in targets {
            let Some(sheet) = self.sheets.get(i) else {
                continue;
            };
            if sheet.trashed {
                continue;
            }
            let stale = match self.history.get(&i).and_then(|l| l.last()) {
                Some(snap) => {
                    now.saturating_sub(snap.at) >= Self::AUTOSNAPSHOT_SECS
                        && snap.content != sheet.content
                }
                None => !sheet.content.is_empty(),
            };
            if !stale {
                continue;
            }
            let content = sheet.content.clone();
            let list = self.history.entry(i).or_default();
            // Recheck after cloning: identical content needs no snapshot.
            if list.last().is_some_and(|s| s.content == content) {
                continue;
            }
            list.push(Snapshot {
                content,
                at: now,
                manual: false,
            });
            while list.len() > Self::MAX_SNAPSHOTS {
                list.remove(0);
            }
            changed = true;
        }
        if changed {
            self.save_history();
        }
    }

    /// Human age of a snapshot for the history list.
    pub(crate) fn snapshot_age(now: u64, at: u64) -> String {
        let age = now.saturating_sub(at);
        if age < 60 {
            "just now".to_string()
        } else if age < 3600 {
            let n = age / 60;
            if n == 1 {
                "1 min ago".to_string()
            } else {
                format!("{n} min ago")
            }
        } else if age < 86400 {
            let n = age / 3600;
            if n == 1 {
                "1 hr ago".to_string()
            } else {
                format!("{n} hr ago")
            }
        } else {
            let n = age / 86400;
            if n == 1 {
                "1 day ago".to_string()
            } else {
                format!("{n} days ago")
            }
        }
    }

    // ---------------- export ----------------

    /// Where the transient "Saved" confirmation for the history tab lives.
    pub(crate) fn snapshot_flash_id(sheet: usize) -> egui::Id {
        egui::Id::new(("snapshot-flash", sheet))
    }

    /// True for a few seconds after a manual snapshot, so the sidebar can
    /// confirm the click instead of leaving the button looking inert.
    pub(crate) fn snapshot_flashed(ui: &egui::Ui, sheet: usize) -> bool {
        let now = Self::now_secs();
        ui.data(|d| d.get_temp::<u64>(Self::snapshot_flash_id(sheet)))
            .is_some_and(|at| now.saturating_sub(at) < 3)
    }

    /// History popup: automatic plus manual snapshots of the current sheet,
    /// newest first, with one-click restore. Restoring keeps the replaced
    /// text as a fresh snapshot so a misclick is itself undoable.
    /// History sidebar: snapshots for the selected sheet, newest first.
    /// Follows the goals/style right-panel pattern; restoring a snapshot
    /// leaves the panel open so versions can be compared.
    pub(crate) fn show_history_sidebar(&mut self, ui: &mut egui::Ui, sel: usize) {
        let theme = self.theme;
        let now = Self::now_secs();
        let mut restore: Option<(usize, usize)> = None;
        let mut snapshot_now = false;
        let mut clear = false;
        let list = self.history.get(&sel).cloned().unwrap_or_default();
        let count = list.len();
        let current_content = self.sheets.get(sel).map(|s| s.content.clone());
        let newest = list.last().map(|s| Self::snapshot_age(now, s.at));
        let newest_manual = list.last().is_some_and(|s| s.manual);
        let flashed = Self::snapshot_flashed(ui, sel);
        if flashed {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
        egui::Frame::new()
            .fill(theme.card_selected())
            .stroke(egui::Stroke::new(1.0, theme.bg_sheets_header()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if count == 0 {
                                "No snapshots yet".to_string()
                            } else if count == 1 {
                                "1 snapshot".to_string()
                            } else {
                                format!("{count} snapshots")
                            })
                            .size(13.0)
                            .strong()
                            .color(theme.text_bright()),
                        );
                        let sub = if flashed {
                            "Saved just now".to_string()
                        } else if newest_manual {
                            match newest {
                                Some(age) => format!("Newest {age}  ·  manual"),
                                None => "Saved as you edit".to_string(),
                            }
                        } else {
                            match newest {
                                Some(age) => format!("Newest {age}  ·  automatic"),
                                None => "Saved as you edit".to_string(),
                            }
                        };
                        ui.label(RichText::new(sub).size(9.5).color(if flashed {
                            Color32::from_rgb(0x4f, 0x8b, 0x57)
                        } else {
                            theme.text_faint()
                        }));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if flashed {
                                        format!("{}  Saved", icon::CHECK)
                                    } else {
                                        "Snapshot now".to_string()
                                    })
                                    .size(9.5)
                                    .strong()
                                    .color(Color32::WHITE),
                                )
                                .fill(if flashed {
                                    Color32::from_rgb(0x4f, 0x8b, 0x57)
                                } else {
                                    theme.accent()
                                })
                                .min_size(Vec2::new(124.0, 32.0)),
                            )
                            .clicked()
                        {
                            snapshot_now = true;
                        }
                    });
                });
                if count > 0 {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Clear history")
                                            .size(9.0)
                                            .color(theme.text_faint()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                clear = true;
                            }
                        });
                    });
                }
            });
        ui.add_space(6.0);
        if list.is_empty() {
            egui::Frame::new()
                .fill(theme.bg_sheets_header())
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Snapshots appear as you edit, about every five minutes.")
                            .size(10.0)
                            .color(theme.text_dim()),
                    );
                });
        } else {
            let scroll_h = (ui.available_height() - 30.0).max(160.0);
            ScrollArea::vertical()
                .id_salt("history-snapshots")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut last_bucket: Option<&'static str> = None;
                    for (n, snap) in list.iter().enumerate().rev() {
                        let bucket = {
                            let day = now / 86_400;
                            let snap_day = snap.at / 86_400;
                            match day.saturating_sub(snap_day) {
                                0 => "TODAY",
                                1 => "YESTERDAY",
                                _ => "OLDER",
                            }
                        };
                        if last_bucket != Some(bucket) {
                            if last_bucket.is_some() {
                                ui.add_space(4.0);
                            }
                            ui.label(
                                RichText::new(bucket)
                                    .size(9.0)
                                    .strong()
                                    .color(theme.text_faint()),
                            );
                            ui.add_space(4.0);
                            last_bucket = Some(bucket);
                        }
                        let is_current = current_content
                            .as_deref()
                            .is_some_and(|content| content == snap.content);
                        let (words, _) = Self::counts(&snap.content);
                        ui.horizontal(|ui| {
                            // Timeline dot.
                            ui.vertical(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(16.0, 72.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    egui::pos2(rect.center().x, rect.top() + 20.0),
                                    4.5,
                                    if is_current {
                                        theme.accent()
                                    } else {
                                        theme.text_faint()
                                    },
                                );
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(rect.center().x, rect.top() + 18.0),
                                        egui::pos2(rect.center().x, rect.top() + 22.0),
                                    ],
                                    egui::Stroke::new(1.0, theme.bg_sheets_header()),
                                );
                            });
                            egui::Frame::new()
                                .fill(if is_current {
                                    theme.accent_soft()
                                } else {
                                    theme.card_selected()
                                })
                                .stroke(egui::Stroke::new(
                                    if is_current { 2.0 } else { 1.0 },
                                    if is_current {
                                        theme.accent()
                                    } else {
                                        theme.bg_sheets_header()
                                    },
                                ))
                                .corner_radius(9.0)
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            let secs = snap.at;
                                            let time = format!(
                                                "{:02}:{:02}",
                                                (secs % 86_400) / 3_600,
                                                (secs % 3_600) / 60
                                            );
                                            ui.label(
                                                RichText::new(time)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(theme.text_bright()),
                                            );
                                            ui.label(
                                                RichText::new(format!("{words} words"))
                                                    .size(9.5)
                                                    .color(theme.text_main()),
                                            );
                                            let label = if is_current && snap.manual {
                                                "Current version · manual".to_string()
                                            } else if is_current {
                                                "Current version".to_string()
                                            } else if snap.manual {
                                                format!(
                                                    "Manual · {}",
                                                    Self::snapshot_age(now, snap.at)
                                                )
                                            } else {
                                                Self::snapshot_age(now, snap.at)
                                            };
                                            ui.label(RichText::new(label).size(9.0).color(
                                                if is_current {
                                                    theme.accent()
                                                } else {
                                                    theme.text_faint()
                                                },
                                            ));
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Restore")
                                                                .size(8.5)
                                                                .color(theme.text_main()),
                                                        )
                                                        .fill(theme.card_selected())
                                                        .stroke(egui::Stroke::new(
                                                            1.0,
                                                            theme.bg_sheets_header(),
                                                        ))
                                                        .min_size(Vec2::new(72.0, 26.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    restore = Some((sel, n));
                                                }
                                            },
                                        );
                                    });
                                });
                        });
                        ui.add_space(6.0);
                    }
                });
        }
        ui.add_space(2.0);
        ui.separator();
        ui.label(
            RichText::new("Snapshots are stored locally next to the library.")
                .size(9.0)
                .color(theme.text_faint()),
        );
        if snapshot_now {
            let added = self.snapshot_sheet_now(sel);
            ui.data_mut(|d| d.insert_temp(Self::snapshot_flash_id(sel), Self::now_secs()));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
            self.status = if added {
                "Snapshot saved".to_string()
            } else {
                "No changes since the last snapshot; timestamp refreshed".to_string()
            };
        }
        if clear {
            self.history.remove(&sel);
            self.save_history();
            self.status = "Cleared history for this sheet".to_string();
        }
        if let Some((idx, n)) = restore {
            if self.restore_snapshot(idx, n) {
                self.status = "Restored snapshot".to_string();
            }
        }
    }
}

impl WritingApp {
    /// Manual "Snapshot now": always makes the click take effect. When the
    /// content already matches the newest snapshot, that snapshot's time is
    /// refreshed and marked manual instead of piling up a duplicate; a real
    /// change adds a new version. Returns true when a new entry was added.
    pub(crate) fn snapshot_sheet_now(&mut self, idx: usize) -> bool {
        let Some(content) = self.sheets.get(idx).map(|s| s.content.clone()) else {
            return false;
        };
        let now = Self::now_secs();
        let list = self.history.entry(idx).or_default();
        if let Some(last) = list.last_mut() {
            if last.content == content {
                last.at = now;
                last.manual = true;
                self.save_history();
                return false;
            }
        }
        list.push(Snapshot {
            content,
            at: now,
            manual: true,
        });
        while list.len() > Self::MAX_SNAPSHOTS {
            list.remove(0);
        }
        self.save_history();
        true
    }
}
