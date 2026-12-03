//! Sync conflicts: partitioning the library per store, detecting duplicate
//! groups, conflict copies and how the user resolves them.

use crate::{new_sheet_id, Group, SavedLibrary, Section, Sheet, Tombstone, WritingApp};

impl WritingApp {
    /// Split merged groups into a file-local subset. Returns the subset plus
    /// a map from merged index to file-local index (`None` = other store).
    pub(crate) fn partition_groups(
        groups: &[Group],
        section: Section,
    ) -> (Vec<Group>, Vec<Option<usize>>) {
        let mut out = Vec::new();
        let mut map = vec![None; groups.len()];
        for (i, g) in groups.iter().enumerate() {
            if g.section == section {
                map[i] = Some(out.len());
                out.push(g.clone());
            }
        }
        // Remap parent links into file-local indices; parents living in the
        // other store (shouldn't happen) become top-level.
        for g in out.iter_mut() {
            g.parent = g.parent.and_then(|p| map.get(p).copied().flatten());
        }
        (out, map)
    }

    /// Split merged sheets into a file-local subset, remapping group links
    /// through the matching groups partition map. Stale links ungroup.
    pub(crate) fn partition_sheets(
        sheets: &[Sheet],
        group_map: &[Option<usize>],
        section: Section,
    ) -> Vec<Sheet> {
        sheets
            .iter()
            .filter(|s| s.section == section)
            .map(|s| {
                let mut c = s.clone();
                c.group = c.group.and_then(|g| group_map.get(g).copied().flatten());
                c
            })
            .collect()
    }

    /// Collapse groups that are indistinguishable by value: same section,
    /// same parent (by UUID), same name. Keeps the group most sheets point
    /// to (ties: oldest `modified`, then first), remaps sheet and child
    /// links onto the keeper, and tombstones the losers so sync drops them
    /// everywhere. Repairs libraries where a legacy import or a corrupt
    /// fallback minted fresh random UUIDs for the same folder on each side
    /// (e.g. six empty "Inbox" copies): without this, UUID-only merges keep
    /// every copy forever.
    pub(crate) fn dedupe_duplicate_groups(
        groups: &mut Vec<Group>,
        sheets: &mut Vec<Sheet>,
        tombs: &mut Vec<Tombstone>,
    ) -> bool {
        let mut changed = false;
        loop {
            // Parent UUID per group (indices may be stale; missing => None).
            let parent_uuid: Vec<Option<String>> = groups
                .iter()
                .map(|g| g.parent.and_then(|p| groups.get(p)).map(|pg| pg.id.clone()))
                .collect();
            // Find one key with >1 member.
            let mut by_key: std::collections::HashMap<(u8, Option<String>, String), Vec<usize>> =
                std::collections::HashMap::new();
            for (i, g) in groups.iter().enumerate() {
                let disc = match g.section {
                    Section::Documents => 0u8,
                    Section::ICloud => 1u8,
                    Section::GoogleDrive => 2u8,
                };
                by_key
                    .entry((disc, parent_uuid[i].clone(), g.name.clone()))
                    .or_default()
                    .push(i);
            }
            let dup: Option<Vec<usize>> = by_key.into_values().find(|v| v.len() > 1);
            let Some(members) = dup else {
                break;
            };
            // Keeper: most sheet references, then oldest modified, then first.
            let mut refs = vec![0usize; groups.len()];
            for s in sheets.iter() {
                if let Some(g) = s.group {
                    if g < refs.len() {
                        refs[g] += 1;
                    }
                }
            }
            let mut keeper = members[0];
            for &m in &members[1..] {
                let better = refs[m] > refs[keeper]
                    || (refs[m] == refs[keeper] && groups[m].modified < groups[keeper].modified);
                if better {
                    keeper = m;
                }
            }
            // Remap every loser onto the keeper, one removal at a time
            // (descending so earlier indices stay valid).
            let mut losers: Vec<usize> = members.into_iter().filter(|&m| m != keeper).collect();
            losers.sort_unstable_by(|a, b| b.cmp(a));
            for loser in losers {
                // Sheets pointing at the loser move to the keeper. The
                // keeper index shifts when a higher loser is removed first,
                // so resolve it by UUID at each step.
                let keeper_uuid = groups[keeper].id.clone();
                let keeper_now = groups
                    .iter()
                    .position(|g| g.id == keeper_uuid)
                    .unwrap_or(keeper);
                for s in sheets.iter_mut() {
                    if s.group == Some(loser) {
                        s.group = Some(keeper_now);
                    } else if let Some(g) = s.group {
                        if g > loser {
                            s.group = Some(g - 1);
                        }
                    }
                }
                for (idx, g) in groups.iter_mut().enumerate() {
                    if idx == loser {
                        continue;
                    }
                    match g.parent {
                        Some(p) if p == loser => {
                            g.parent = Some(keeper_now).filter(|&k| k != idx);
                        }
                        Some(p) if p > loser => g.parent = Some(p - 1),
                        _ => {}
                    }
                }
                let removed = groups.remove(loser);
                if !tombs
                    .iter()
                    .any(|t| t.id == removed.id && t.section == removed.section)
                {
                    tombs.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                // Keeper may have shifted down by the removal.
                if loser < keeper {
                    keeper -= 1;
                }
                changed = true;
            }
        }
        changed
    }

    /// Whether either side tombstoned this UUID.
    pub(crate) fn is_tombstoned(id: &str, a: &[Tombstone], b: &[Tombstone]) -> bool {
        a.iter().chain(b.iter()).any(|t| t.id == id)
    }

    /// Tag a conflict copy's title line so it stays findable. Body and
    /// exports otherwise identical to the loser.
    pub(crate) fn with_conflict_suffix(content: &str) -> String {
        match content.find('\n') {
            Some(end) => format!("{} (conflict copy){}", &content[..end], &content[end..]),
            None => format!("{content} (conflict copy)"),
        }
    }

    /// Remove the "(conflict copy)" tag, restoring the loser's original
    /// text for "keep the copy" resolutions.
    pub(crate) fn strip_conflict_suffix(content: &str) -> String {
        const TAG: &str = " (conflict copy)";
        match content.find('\n') {
            Some(end) => {
                let (first, rest) = content.split_at(end);
                match first.strip_suffix(TAG) {
                    Some(stripped) => format!("{stripped}{rest}"),
                    None => content.to_string(),
                }
            }
            None => content.strip_suffix(TAG).unwrap_or(content).to_string(),
        }
    }

    /// Unresolved sync conflicts as (winner index, copy index) pairs,
    /// derived from `conflict_of` links. Order follows the sheet list.
    pub(crate) fn conflict_pairs(&self) -> Vec<(usize, usize)> {
        let mut by_id: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (i, s) in self.sheets.iter().enumerate() {
            by_id.entry(s.id.as_str()).or_insert(i);
        }
        let mut out = Vec::new();
        for (ci, s) in self.sheets.iter().enumerate() {
            if let Some(wid) = s.conflict_of.as_deref() {
                // Winner may itself have been deleted since; only pair it
                // when both sides are still present.
                if let Some(&wi) = by_id.get(wid) {
                    if wi != ci {
                        out.push((wi, ci));
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Resolve one conflict pair. `keep_winner`: `Some(true)` keeps the
    /// winner and drops the copy; `Some(false)` restores the copy's text
    /// over the winner, then drops the copy; `None` keeps both as
    /// independent sheets by clearing the conflict link. Drops are
    /// tombstoned so they stay dropped on the next sync.
    pub(crate) fn resolve_conflict(
        &mut self,
        winner_idx: usize,
        copy_idx: usize,
        keep_winner: Option<bool>,
    ) {
        if winner_idx >= self.sheets.len()
            || copy_idx >= self.sheets.len()
            || winner_idx == copy_idx
        {
            return;
        }
        match keep_winner {
            Some(true) => {
                // Keep the winner: drop the copy.
                let removed = self.sheets.remove(copy_idx);
                if !self.tombstones.iter().any(|t| t.id == removed.id) {
                    self.tombstones.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                let fallback = self
                    .sheets
                    .get(copy_idx)
                    .and_then(|s| s.group)
                    .or_else(|| self.sheets.iter().find_map(|s| s.group));
                self.remap_after_remove(copy_idx, fallback);
                self.forget_history_above(copy_idx);
                self.status = "Conflict resolved: kept current version".to_string();
            }
            Some(false) => {
                // Keep the copy: its text (suffix stripped) wins, in place.
                let restored = Self::strip_conflict_suffix(&self.sheets[copy_idx].content);
                let trashed = self.sheets[copy_idx].trashed;
                let modified = self.sheets[copy_idx].modified;
                self.sheets[winner_idx].content = restored;
                self.sheets[winner_idx].trashed = trashed;
                self.sheets[winner_idx].modified = modified;
                let removed = self.sheets.remove(copy_idx);
                if !self.tombstones.iter().any(|t| t.id == removed.id) {
                    self.tombstones.push(Tombstone {
                        id: removed.id,
                        section: removed.section,
                    });
                }
                let fallback = self
                    .sheets
                    .get(copy_idx)
                    .and_then(|s| s.group)
                    .or_else(|| self.sheets.iter().find_map(|s| s.group));
                self.remap_after_remove(copy_idx, fallback);
                self.forget_history_above(copy_idx);
                self.status = "Conflict resolved: kept synced version".to_string();
            }
            None => {
                // Keep both: unlink so they become independent sheets.
                if let Some(s) = self.sheets.get_mut(copy_idx) {
                    s.conflict_of = None;
                }
                self.status = "Conflict kept as two sheets".to_string();
            }
        }
        self.ensure_visible_selection();
        self.save_library();
    }

    /// Merge one store file's groups/sheets into the merged working set.
    /// Order-preserving, never auto-deletes except via tombstones, and
    /// creates at most one conflict copy per diverging sheet (tracked via
    /// `conflict_of`).
    pub(crate) fn merge_store_content(
        cur_groups: &mut Vec<Group>,
        cur_sheets: &mut Vec<Sheet>,
        cur_tombs: &mut Vec<Tombstone>,
        inc: &SavedLibrary,
    ) -> MergeReport {
        let mut rep = MergeReport::default();
        for t in &inc.tombstones {
            if !cur_tombs
                .iter()
                .any(|e| e.id == t.id && e.section == t.section)
            {
                cur_tombs.push(t.clone());
            }
        }
        let tombstoned = |id: &str| Self::is_tombstoned(id, cur_tombs, &inc.tombstones);

        // Groups first so sheet group-links resolve against the merged set.
        let mut gindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, g) in cur_groups.iter().enumerate() {
            gindex.entry(g.id.clone()).or_insert(i);
        }
        // Adopt unknown groups (parents fixed up below).
        let mut adopted: Vec<(usize, Option<String>)> = Vec::new();
        for g in &inc.groups {
            if tombstoned(&g.id) || gindex.contains_key(&g.id) {
                continue;
            }
            let parent_uuid = g
                .parent
                .and_then(|p| inc.groups.get(p).map(|pg| pg.id.clone()));
            let mut c = g.clone();
            c.parent = None;
            cur_groups.push(c);
            let idx = cur_groups.len() - 1;
            gindex.insert(cur_groups[idx].id.clone(), idx);
            adopted.push((idx, parent_uuid));
        }
        for (idx, puuid) in &adopted {
            cur_groups[*idx].parent = puuid.as_deref().and_then(|u| gindex.get(u).copied());
        }
        rep.adopted_groups = adopted.len();
        // Reconcile shared groups: newer `modified` wins wholesale. Parent
        // links compare by UUID (indices differ across stores). Ties keep
        // the current side for determinism.
        for g in &inc.groups {
            let Some(&ci) = gindex.get(&g.id) else {
                continue;
            };
            if tombstoned(&g.id) {
                continue;
            }
            let cur_parent = cur_groups[ci]
                .parent
                .and_then(|p| cur_groups.get(p).map(|pg| pg.id.clone()));
            let inc_parent = g
                .parent
                .and_then(|p| inc.groups.get(p).map(|pg| pg.id.clone()));
            let differs = cur_groups[ci].name != g.name
                || cur_parent != inc_parent
                || cur_groups[ci].section != g.section
                || cur_groups[ci].expanded != g.expanded;
            if differs && g.modified > cur_groups[ci].modified {
                let parent = inc_parent.as_deref().and_then(|u| gindex.get(u).copied());
                cur_groups[ci].name = g.name.clone();
                cur_groups[ci].section = g.section;
                cur_groups[ci].expanded = g.expanded;
                cur_groups[ci].parent = parent;
                cur_groups[ci].modified = g.modified;
                rep.updated_in_place += 1;
            }
        }
        // Drop groups tombstoned on either side; sheets follow in the pass
        // below (their group links land on survivors or ungroup).
        let drop_gids: Vec<String> = cur_groups
            .iter()
            .filter(|g| tombstoned(&g.id))
            .map(|g| g.id.clone())
            .collect();
        if !drop_gids.is_empty() {
            let dropped: std::collections::HashSet<&str> =
                drop_gids.iter().map(|s| s.as_str()).collect();
            let before = cur_groups.len();
            cur_groups.retain(|g| !dropped.contains(g.id.as_str()));
            rep.dropped_tombstoned += before - cur_groups.len();
        }
        let mut gindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, g) in cur_groups.iter().enumerate() {
            gindex.entry(g.id.clone()).or_insert(i);
        }
        let group_idx = |uuid: &str| gindex.get(uuid).copied();

        let mut sindex: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, s) in cur_sheets.iter().enumerate() {
            sindex.entry(s.id.clone()).or_insert(i);
        }
        for s in &inc.sheets {
            if tombstoned(&s.id) {
                continue;
            }
            // Incoming sheets carry file-local group indices; resolve the
            // group by UUID so Documents/iCloud splits compare correctly.
            let incoming_group = s
                .group
                .and_then(|p| inc.groups.get(p))
                .and_then(|ig| group_idx(&ig.id));
            if let Some(&ci) = sindex.get(&s.id) {
                let same_content =
                    cur_sheets[ci].content == s.content && cur_sheets[ci].trashed == s.trashed;
                let same_meta = cur_sheets[ci].favorite == s.favorite
                    && cur_sheets[ci].material == s.material
                    && cur_sheets[ci].keywords == s.keywords
                    && cur_sheets[ci].group == incoming_group;
                if !same_content {
                    let incoming_newer = s.modified > cur_sheets[ci].modified;
                    let (winner, loser) = if incoming_newer {
                        (s.clone(), cur_sheets[ci].clone())
                    } else {
                        (cur_sheets[ci].clone(), s.clone())
                    };
                    let winner_group = if incoming_newer {
                        incoming_group
                    } else {
                        cur_sheets[ci].group
                    };
                    // The newer version wins wholesale, including tags,
                    // material/favorite flags and the group link.
                    cur_sheets[ci].content = winner.content.clone();
                    cur_sheets[ci].trashed = winner.trashed;
                    cur_sheets[ci].favorite = winner.favorite;
                    cur_sheets[ci].material = winner.material;
                    cur_sheets[ci].keywords = winner.keywords.clone();
                    cur_sheets[ci].group = winner_group;
                    cur_sheets[ci].modified = winner.modified;
                    rep.updated_in_place += 1;
                    // Preserve one conflict copy of the loser for review,
                    // unless one is already pending for this sheet.
                    let already = cur_sheets
                        .iter()
                        .any(|e| e.conflict_of.as_deref() == Some(s.id.as_str()));
                    if !already {
                        let wgroup = cur_sheets[ci].group;
                        cur_sheets.push(Sheet {
                            id: new_sheet_id(),
                            conflict_of: Some(s.id.clone()),
                            content: Self::with_conflict_suffix(&loser.content),
                            group: wgroup,
                            section: loser.section,
                            trashed: loser.trashed,
                            material: loser.material,
                            favorite: loser.favorite,
                            keywords: loser.keywords.clone(),
                            modified: loser.modified,
                        });
                        let ni = cur_sheets.len() - 1;
                        sindex.insert(cur_sheets[ni].id.clone(), ni);
                        rep.conflict_copies += 1;
                    }
                } else if !same_meta && s.modified > cur_sheets[ci].modified {
                    // Metadata-only changes (favorite, keywords, material,
                    // group move) sync newest-wins without a conflict copy.
                    cur_sheets[ci].favorite = s.favorite;
                    cur_sheets[ci].material = s.material;
                    cur_sheets[ci].keywords = s.keywords.clone();
                    cur_sheets[ci].group = incoming_group;
                    cur_sheets[ci].modified = s.modified;
                    rep.updated_in_place += 1;
                }
            } else {
                // Adopt unknown sheets, remapping the group link by UUID
                // (missing => ungrouped, preserving content either way).
                let group = incoming_group;
                cur_sheets.push(Sheet {
                    id: s.id.clone(),
                    conflict_of: None,
                    content: s.content.clone(),
                    group,
                    section: s.section,
                    trashed: s.trashed,
                    material: s.material,
                    favorite: s.favorite,
                    keywords: s.keywords.clone(),
                    modified: s.modified,
                });
                let ni = cur_sheets.len() - 1;
                sindex.insert(cur_sheets[ni].id.clone(), ni);
                rep.adopted_sheets += 1;
            }
        }
        // Drop sheets tombstoned on either side.
        let before = cur_sheets.len();
        cur_sheets.retain(|s| !tombstoned(&s.id));
        rep.dropped_tombstoned += before - cur_sheets.len();
        // Collapse value-identical folders (legacy imports minted fresh
        // UUIDs per store). Tombstones the losers so the fix converges.
        if Self::dedupe_duplicate_groups(cur_groups, cur_sheets, cur_tombs) {
            rep.dropped_tombstoned += 1;
        }
        rep
    }
}

/// What a merge changed. Drives status notes, mirror refreshes, and
/// whether a fresh load must immediately save the converged state.
#[derive(Default)]
pub(crate) struct MergeReport {
    pub(crate) adopted_sheets: usize,
    pub(crate) adopted_groups: usize,
    pub(crate) conflict_copies: usize,
    pub(crate) updated_in_place: usize,
    pub(crate) dropped_tombstoned: usize,
}

impl MergeReport {
    pub(crate) fn changed(&self) -> bool {
        self.adopted_sheets > 0
            || self.adopted_groups > 0
            || self.conflict_copies > 0
            || self.updated_in_place > 0
            || self.dropped_tombstoned > 0
    }

    pub(crate) fn absorb(&mut self, other: MergeReport) {
        self.adopted_sheets += other.adopted_sheets;
        self.adopted_groups += other.adopted_groups;
        self.conflict_copies += other.conflict_copies;
        self.updated_in_place += other.updated_in_place;
        self.dropped_tombstoned += other.dropped_tombstoned;
    }
}
