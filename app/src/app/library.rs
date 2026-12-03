//! The library itself: groups and their nesting, sheets, trash, templates,
//! and the drag-and-drop rules that reorder them.

use std::time::{Duration, SystemTime};

use egui::{Color32, RichText, ScrollArea, Vec2};

use crate::{
    new_group_id, new_sheet_id, project_templates, ConfirmDelete, DropZone, Group, GroupSort,
    GroupStyle, PaneFocus, Section, Sheet, SidebarSelection, SmartFilter, Tombstone, WritingApp,
};

impl WritingApp {
    pub(crate) fn first_documents_group(&self) -> usize {
        self.groups
            .iter()
            .position(|g| g.section == Section::Documents)
            .unwrap_or(0)
    }

    pub(crate) fn default_group(&self) -> usize {
        match self.selection {
            SidebarSelection::Group(g) if g < self.groups.len() => g,
            SidebarSelection::Sheet(s) => self
                .sheets
                .get(s)
                .and_then(|sh| sh.group)
                .filter(|g| *g < self.groups.len())
                .unwrap_or_else(|| self.first_documents_group()),
            _ => self.first_documents_group(),
        }
    }

    /// Sheet indices visible in the middle panel for the current selection.
    /// Trashed sheets only show up in the Trash filter.
    /// Sheets the sheets panel shows this frame: the smart filter/group
    /// list, or a cached-body search over the whole library. Computed once
    /// per frame by the panel.
    pub(crate) fn current_visible_list(&self) -> Vec<usize> {
        if self.search_query.trim().is_empty() {
            self.visible_sheets()
        } else {
            self.sheets
                .iter()
                .enumerate()
                .filter(|(i, s)| !s.trashed && self.sheet_matches_cached(*i, &self.search_query))
                .map(|(i, _)| i)
                .collect()
        }
    }

    pub(crate) fn visible_sheets(&self) -> Vec<usize> {
        const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
        let now = SystemTime::now();
        let fresh = |s: &Sheet| {
            !s.trashed
                && now
                    .duration_since(s.modified)
                    .map(|age| age <= WEEK)
                    .unwrap_or(true)
        };
        match self.selection {
            SidebarSelection::Filter(SmartFilter::All) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.trashed)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::Last7Days) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| fresh(s))
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::Favorites) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.trashed && s.favorite)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Filter(SmartFilter::OpenFiles) => {
                let open: Vec<usize> = self
                    .selected_sheets
                    .iter()
                    .copied()
                    .filter(|i| *i < self.sheets.len() && !self.sheets[*i].trashed)
                    .collect();
                if open.is_empty() {
                    if self.selected_sheet < self.sheets.len()
                        && !self.sheets[self.selected_sheet].trashed
                    {
                        vec![self.selected_sheet]
                    } else {
                        vec![]
                    }
                } else {
                    open
                }
            }
            SidebarSelection::Filter(SmartFilter::Trash) => self
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.trashed)
                .map(|(i, _)| i)
                .collect(),
            SidebarSelection::Group(g) => self.sort_sheet_indices(
                self.sheets
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.trashed && s.group == Some(g))
                    .map(|(i, _)| i)
                    .collect(),
                self.group_style(g).sort,
            ),
            SidebarSelection::Sheet(s) => {
                if let Some(sheet) = self.sheets.get(s) {
                    if sheet.trashed {
                        return vec![];
                    }
                    if let Some(g) = sheet.group {
                        if self.groups.get(g).is_some() {
                            return self.sort_sheet_indices(
                                self.sheets
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, x)| !x.trashed && x.group == Some(g))
                                    .map(|(i, _)| i)
                                    .collect(),
                                self.group_style(g).sort,
                            );
                        }
                    }
                    return vec![s];
                }
                vec![]
            }
        }
    }

    /// Human-readable name of the current middle-panel context.
    pub(crate) fn context_name(&self) -> String {
        match self.selection {
            SidebarSelection::Filter(f) => f.title().to_string(),
            SidebarSelection::Group(g) => self
                .groups
                .get(g)
                .map(|gr| gr.name.clone())
                .unwrap_or_else(|| "Sheets".to_string()),
            SidebarSelection::Sheet(s) => self
                .sheets
                .get(s)
                .and_then(|sh| sh.group)
                .and_then(|g| self.groups.get(g))
                .map(|gr| gr.name.clone())
                .unwrap_or_else(|| "Sheets".to_string()),
        }
    }

    /// Library rows in on-screen order: smart filters first, then every
    /// visible group of every section. Collapsed groups hide their children
    /// exactly like the rendered list.
    pub(crate) fn library_nav_entries(&self) -> Vec<SidebarSelection> {
        let mut out: Vec<SidebarSelection> = [
            SmartFilter::All,
            SmartFilter::Last7Days,
            SmartFilter::Favorites,
            SmartFilter::OpenFiles,
            SmartFilter::Trash,
        ]
        .into_iter()
        .map(SidebarSelection::Filter)
        .collect();
        for section in Self::visible_sections() {
            for (gi, _) in self.flatten_section_groups(section) {
                out.push(SidebarSelection::Group(gi));
            }
        }
        out
    }

    /// Style (icon, color, sort) for a group, defaulted when unset.
    pub(crate) fn group_style(&self, gi: usize) -> GroupStyle {
        self.groups
            .get(gi)
            .and_then(|g| self.group_styles.get(&g.id))
            .cloned()
            .unwrap_or_default()
    }

    /// Change a group's icon. `None` restores the default folder.
    pub(crate) fn set_group_icon(&mut self, gi: usize, icon: Option<String>) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.icon = icon;
            style.modified = SystemTime::now();
            self.save_library();
        }
    }

    /// Tint a group's row. `None` restores the theme text color.
    pub(crate) fn set_group_color(&mut self, gi: usize, color: Option<String>) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.color = color;
            style.modified = SystemTime::now();
            self.save_library();
        }
    }

    /// Set how sheets inside this group are ordered.
    pub(crate) fn set_group_sort(&mut self, gi: usize, sort: GroupSort) {
        if let Some(id) = self.groups.get(gi).map(|g| g.id.clone()) {
            let style = self.group_styles.entry(id).or_default();
            style.sort = sort;
            style.modified = SystemTime::now();
            self.status = format!(
                "{}: sorted by {}",
                self.groups
                    .get(gi)
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| "Group".to_string()),
                sort.title().to_lowercase()
            );
            self.save_library();
        }
    }

    /// Order a group's sheets for display. `Manual` keeps the stored order.
    pub(crate) fn sort_sheet_indices(&self, mut idxs: Vec<usize>, sort: GroupSort) -> Vec<usize> {
        match sort {
            GroupSort::Manual => {}
            GroupSort::Title => {
                // Cache the sort key so a big group does not recompute every
                // title O(n log n) times per frame.
                idxs.sort_by_cached_key(|i| self.sheet_title(*i).to_lowercase());
            }
            GroupSort::Modified => idxs.sort_by(|a, b| {
                let at = self.sheets.get(*a).map(|s| s.modified);
                let bt = self.sheets.get(*b).map(|s| s.modified);
                bt.cmp(&at)
            }),
            GroupSort::Created => idxs.sort_by(|a, b| {
                let at = self.created_dates.get(&self.sheets[*a].id);
                let bt = self.created_dates.get(&self.sheets[*b].id);
                match (at, bt) {
                    (Some(a), Some(b)) => b.cmp(a),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => self.sheets[*b].modified.cmp(&self.sheets[*a].modified),
                }
            }),
        }
        idxs
    }

    /// Create a group inside a section and select it.
    pub(crate) fn add_group(&mut self, section: Section) -> usize {
        let n = self.groups.len() + 1;
        let name = format!("Group {n}");
        self.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.clone(),
            section,
            expanded: true,
            parent: None,
        });
        let idx = self.groups.len() - 1;
        self.selection = SidebarSelection::Group(idx);
        self.status = format!("Created {name} in {}", section.title());
        self.save_library();
        idx
    }

    /// Start renaming `gi` in place in the library list, prefilled with
    /// the current name. Selection is untouched: the sheets panel simply
    /// reflects the new name once committed.
    pub(crate) fn begin_group_rename(&mut self, gi: usize) {
        let Some(g) = self.groups.get(gi) else {
            return;
        };
        let (id, name) = (g.id.clone(), g.name.clone());
        self.start_group_rename(id, name);
    }

    /// Arm the inline library-row editor for an already-selected group
    /// (used right after creating one, whose default name is prefilled
    /// and selected so typing replaces it).
    pub(crate) fn start_group_rename(&mut self, id: String, draft: String) {
        self.group_rename = Some(id);
        self.group_rename_draft = draft;
        self.group_rename_focus = true;
    }

    /// Commit a rename. Blank names revert to the old one; returns true
    /// when the name actually changed.
    pub(crate) fn commit_group_rename(&mut self, gi: usize, raw: &str) -> bool {
        let name = raw.trim().to_string();
        let Some(g) = self.groups.get_mut(gi) else {
            return false;
        };
        if name.is_empty() || name == g.name {
            return false;
        }
        g.name = name.clone();
        g.modified = SystemTime::now();
        self.status = format!("Renamed group to {name}");
        self.save_library();
        true
    }

    /// Delete a group. Its sheets are kept as ungrouped sheets (still
    /// listed under All) rather than trashed, so nothing is lost.
    /// Higher group indices shift down; sheet and selection references
    /// follow.
    pub(crate) fn delete_group(&mut self, gi: usize) {
        if gi >= self.groups.len() {
            return;
        }
        let name = self.groups[gi].name.clone();
        let removed_id = self.groups[gi].id.clone();
        self.group_styles.remove(&removed_id);
        // A rename in progress dies with its group.
        if self.group_rename.as_deref() == Some(removed_id.as_str()) {
            self.group_rename = None;
        }
        let parent = self.groups[gi].parent;
        let mut kept = 0usize;
        for sheet in self.sheets.iter_mut() {
            match sheet.group {
                Some(g) if g == gi => {
                    sheet.group = None;
                    kept += 1;
                }
                Some(g) if g > gi => {
                    sheet.group = Some(g - 1);
                }
                _ => {}
            }
        }
        // Children move up to the deleted group's parent (or top level),
        // so the subtree survives; other parent links shift down.
        let new_parent = parent.map(|p| if p > gi { p - 1 } else { p });
        for (idx, group) in self.groups.iter_mut().enumerate() {
            if idx == gi {
                continue;
            }
            match group.parent {
                Some(p) if p == gi => group.parent = new_parent,
                Some(p) if p > gi => group.parent = Some(p - 1),
                _ => {}
            }
        }
        let removed = self.groups.remove(gi);
        // Sync must not resurrect it on another device.
        self.tombstones.push(Tombstone {
            id: removed.id,
            section: removed.section,
        });
        self.selection = match self.selection {
            SidebarSelection::Group(g) if g == gi => SidebarSelection::Filter(SmartFilter::All),
            SidebarSelection::Group(g) if g > gi => SidebarSelection::Group(g - 1),
            sel => sel,
        };
        self.status = if kept == 0 {
            format!("Deleted {name}")
        } else {
            format!(
                "Deleted {name} ({} {} kept under All)",
                kept,
                if kept == 1 { "sheet" } else { "sheets" }
            )
        };
        self.ensure_visible_selection();
        self.save_library();
    }

    /// Ordered children of `parent` within `section` (vec order).
    /// `None` = the section's top level.
    pub(crate) fn group_children(&self, section: Section, parent: Option<usize>) -> Vec<usize> {
        self.groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.section == section && g.parent == parent)
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether `x` is `anc` itself or nested under it.
    pub(crate) fn is_group_descendant(&self, anc: usize, mut x: usize) -> bool {
        let mut guard = 0;
        loop {
            if x == anc {
                return true;
            }
            guard += 1;
            if guard > self.groups.len() {
                return false;
            }
            match self.groups.get(x).and_then(|g| g.parent) {
                Some(p) => x = p,
                None => return false,
            }
        }
    }

    /// Visible `(group, depth)` rows of a section, depth-first; collapsed
    /// groups hide their children.
    pub(crate) fn flatten_section_groups(&self, section: Section) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut stack: Vec<(usize, usize)> = self
            .group_children(section, None)
            .into_iter()
            .rev()
            .map(|gi| (gi, 0))
            .collect();
        while let Some((gi, depth)) = stack.pop() {
            out.push((gi, depth));
            if self.groups.get(gi).is_some_and(|g| g.expanded) {
                for child in self.group_children(section, Some(gi)).into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        out
    }

    /// Create a subgroup nested under `parent`.
    pub(crate) fn add_subgroup(&mut self, parent: usize) -> Option<usize> {
        let section = self.groups.get(parent)?.section;
        let n = self.groups.len() + 1;
        let name = format!("Group {n}");
        self.groups.push(Group {
            id: new_group_id(),
            modified: SystemTime::now(),
            name: name.clone(),
            section,
            expanded: true,
            parent: Some(parent),
        });
        let idx = self.groups.len() - 1;
        if let Some(gr) = self.groups.get_mut(parent) {
            gr.expanded = true;
        }
        let parent_name = self
            .groups
            .get(parent)
            .map(|g| g.name.clone())
            .unwrap_or_default();
        self.selection = SidebarSelection::Group(idx);
        self.status = format!("Created {name} in {parent_name}");
        self.save_library();
        Some(idx)
    }

    /// Map a pointer height to a [`DropZone`]. With `onto`, the row is
    /// split in thirds (middle = nest); otherwise in halves.
    /// Pure, so tests cover it directly.
    pub(crate) fn drop_zone(rect_top: f32, height: f32, y: f32, onto: bool) -> DropZone {
        let t = ((y - rect_top) / height.max(1.0)).clamp(0.0, 1.0);
        if onto {
            if t < 1.0 / 3.0 {
                DropZone::Before
            } else if t > 2.0 / 3.0 {
                DropZone::After
            } else {
                DropZone::Onto
            }
        } else if t < 0.5 {
            DropZone::Before
        } else {
            DropZone::After
        }
    }

    /// Nudge a scroll area while a drag hovers near its top or bottom
    /// edge. Call once per frame after `ScrollArea::show`.
    pub(crate) fn autoscroll_while_dragging<R>(
        ctx: &egui::Context,
        output: &egui::scroll_area::ScrollAreaOutput<R>,
        dragging: bool,
        next_offset: &mut Option<f32>,
    ) {
        if !dragging {
            return;
        }
        let Some(p) = ctx.pointer_interact_pos() else {
            return;
        };
        let view = output.inner_rect;
        if view.height() <= 0.0 {
            return;
        }
        let margin = 48.0;
        let speed = 14.0;
        let mut dy = 0.0;
        if p.y >= view.top() - margin && p.y < view.top() + margin {
            let t = 1.0 - ((p.y - view.top()) / margin).clamp(0.0, 1.0);
            dy = -speed * t;
        } else if p.y <= view.bottom() + margin && p.y > view.bottom() - margin {
            let t = 1.0 - ((view.bottom() - p.y) / margin).clamp(0.0, 1.0);
            dy = speed * t;
        } else {
            return;
        }
        let max = (output.content_size.y - view.height()).max(0.0);
        let current = output.state.offset().y;
        let next = (current + dy).clamp(0.0, max);
        if (next - current).abs() > f32::EPSILON {
            // `State::offset()` is a copy and there is no setter, so the
            // target is handed to the ScrollArea on the next frame.
            *next_offset = Some(next);
            ctx.request_repaint();
        }
    }

    /// Whether `dragged` may move under `new_parent` at all (same
    /// section, no cycles). Position no-ops are decided by the caller.
    pub(crate) fn can_move_group(&self, dragged: usize, new_parent: Option<usize>) -> bool {
        let n = self.groups.len();
        if dragged >= n {
            return false;
        }
        let section = self.groups[dragged].section;
        if let Some(p) = new_parent {
            if p >= n || self.groups[p].section != section {
                return false;
            }
            if self.is_group_descendant(dragged, p) {
                return false;
            }
        }
        true
    }

    /// Drop position for the sibling gaps around a visible row: the row's
    /// parent and the index there. `after` = gap below the row.
    /// `None` when the drop is invalid or would change nothing.
    pub(crate) fn group_sibling_target(
        &self,
        section: Section,
        over: usize,
        dragged: usize,
        after: bool,
    ) -> Option<(Option<usize>, usize)> {
        if over == dragged {
            return None;
        }
        let dg = self.groups.get(dragged)?;
        if dg.section != section {
            return None;
        }
        let og = self.groups.get(over)?;
        if og.section != section {
            return None;
        }
        let parent = og.parent;
        let remaining: Vec<usize> = self
            .group_children(section, parent)
            .into_iter()
            .filter(|c| *c != dragged)
            .collect();
        let pos = remaining.iter().position(|c| *c == over)?;
        let k = if after { pos + 1 } else { pos };
        if dg.parent == parent {
            let cur = self.group_children(section, parent);
            if cur.iter().position(|i| *i == dragged) == Some(k) {
                return None;
            }
        }
        Some((parent, k))
    }

    /// Drop position for nesting into a visible row: the row as parent,
    /// appended last. `None` when invalid (self, descendant, wrong
    /// section) or a no-op (already the last child).
    pub(crate) fn group_nest_target(
        &self,
        section: Section,
        over: usize,
        dragged: usize,
    ) -> Option<(Option<usize>, usize)> {
        if over == dragged || self.is_group_descendant(dragged, over) {
            return None;
        }
        let dg = self.groups.get(dragged)?;
        let og = self.groups.get(over)?;
        if dg.section != section || og.section != section {
            return None;
        }
        let kids: Vec<usize> = self
            .group_children(section, Some(over))
            .into_iter()
            .filter(|c| *c != dragged)
            .collect();
        if dg.parent == Some(over)
            && self.group_children(section, Some(over)).last() == Some(&dragged)
        {
            return None;
        }
        Some((Some(over), kids.len()))
    }

    /// Move a group to `new_parent` at `new_index` (among the new
    /// parent's children after removal). Stays in the same section;
    /// rejects drops onto itself or its own descendants. Returns whether
    /// anything changed.
    pub(crate) fn move_group(
        &mut self,
        dragged: usize,
        new_parent: Option<usize>,
        new_index: usize,
    ) -> bool {
        let n = self.groups.len();
        if dragged >= n {
            return false;
        }
        let section = self.groups[dragged].section;
        if !self.can_move_group(dragged, new_parent) {
            return false;
        }
        // Current children of the target parent, minus the dragged group.
        let mut siblings: Vec<usize> = self
            .group_children(section, new_parent)
            .into_iter()
            .filter(|i| *i != dragged)
            .collect();
        let k = new_index.min(siblings.len());
        // No-op when the order would not change.
        let current: Vec<usize> = self.group_children(section, new_parent);
        if current.iter().position(|i| *i == dragged) == Some(k)
            && self.groups[dragged].parent == new_parent
        {
            return false;
        }
        // Structural moves (new parent) count for sync; pure reorders don't.
        let reparented = self.groups[dragged].parent != new_parent;
        siblings.insert(k, dragged);
        // New global order: depth-first per section, sections in first-seen
        // order, so parents always precede their children.
        let mut section_order: Vec<Section> = Vec::new();
        for g in &self.groups {
            if !section_order.contains(&g.section) {
                section_order.push(g.section);
            }
        }
        // New child lists: everything keeps vec order except the target
        // parent, which uses `siblings`.
        let mut children_of: std::collections::HashMap<Option<usize>, Vec<usize>> =
            std::collections::HashMap::new();
        for (idx, group) in self.groups.iter().enumerate() {
            if idx == dragged {
                continue;
            }
            children_of.entry(group.parent).or_default().push(idx);
        }
        // Siblings computed above are already in the right order for the
        // target parent within its section; splice per section below.
        let mut new_order: Vec<usize> = Vec::with_capacity(n);
        // Depth-first walk emitting the new order.
        fn walk(
            app: &WritingApp,
            children_of: &std::collections::HashMap<Option<usize>, Vec<usize>>,
            siblings: &[usize],
            new_parent: Option<usize>,
            section: Section,
            dragged: usize,
            out: &mut Vec<usize>,
        ) {
            // Roots of this section in vec order, with the dragged group
            // placed per `siblings` when the target parent is top level.
            let mut roots: Vec<usize> = children_of
                .get(&None)
                .map(|v| {
                    v.iter()
                        .copied()
                        .filter(|i| app.groups[*i].section == section && *i != dragged)
                        .collect()
                })
                .unwrap_or_default();
            if new_parent.is_none() {
                roots = siblings
                    .iter()
                    .copied()
                    .filter(|i| app.groups[*i].section == section)
                    .collect();
                // Keep any same-section roots somehow missing (shouldn't happen).
                for i in children_of.get(&None).cloned().unwrap_or_default() {
                    if app.groups[i].section == section && i != dragged && !roots.contains(&i) {
                        roots.push(i);
                    }
                }
            }
            // Recurse with an explicit stack to keep borrowck simple.
            let mut stack: Vec<usize> = roots.into_iter().rev().collect();
            // Child lists per parent for this section.
            while let Some(gi) = stack.pop() {
                out.push(gi);
                let mut kids: Vec<usize> = if Some(gi) == new_parent {
                    siblings
                        .iter()
                        .copied()
                        .filter(|i| app.groups[*i].section == section)
                        .collect()
                } else {
                    children_of
                        .get(&Some(gi))
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|i| *i != dragged)
                        .collect()
                };
                // A moved group keeps its own children: reattach them here.
                if gi == dragged {
                    kids = children_of.get(&Some(dragged)).cloned().unwrap_or_default();
                }
                for k in kids.into_iter().rev() {
                    stack.push(k);
                }
            }
        }
        for sec in section_order {
            if sec == section {
                walk(
                    self,
                    &children_of,
                    &siblings,
                    new_parent,
                    sec,
                    dragged,
                    &mut new_order,
                );
            } else {
                // Other sections keep exact vec order (depth-first equals
                // vec order for untouched trees).
                let mut stack: Vec<usize> = self
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.section == sec && g.parent.is_none())
                    .map(|(i, _)| i)
                    .rev()
                    .collect();
                while let Some(gi) = stack.pop() {
                    new_order.push(gi);
                    let mut kids: Vec<usize> = self
                        .groups
                        .iter()
                        .enumerate()
                        .filter(|(_, g)| g.section == sec && g.parent == Some(gi))
                        .map(|(i, _)| i)
                        .rev()
                        .collect();
                    stack.append(&mut kids);
                }
            }
        }
        if new_order.len() != n {
            return false;
        }
        // old -> new index map.
        let mut old_to_new = vec![0usize; n];
        for (new_g, old_g) in new_order.iter().enumerate() {
            old_to_new[*old_g] = new_g;
        }
        let mut reordered: Vec<Option<Group>> = (0..n).map(|_| None).collect();
        for (new_g, old_g) in new_order.iter().enumerate() {
            reordered[new_g] = Some(std::mem::replace(
                &mut self.groups[*old_g],
                Group {
                    id: new_group_id(),
                    modified: SystemTime::now(),
                    name: String::new(),
                    section,
                    expanded: true,
                    parent: None,
                },
            ));
        }
        self.groups = reordered.into_iter().map(|o| o.unwrap()).collect();
        let remap = |i: usize| if i < n { old_to_new[i] } else { i };
        for group in self.groups.iter_mut() {
            if let Some(p) = group.parent {
                group.parent = Some(remap(p));
            }
        }
        // The moved group gets its new parent (in new indices).
        let new_gi = old_to_new[dragged];
        self.groups[new_gi].parent = new_parent.map(remap);
        if reparented {
            self.groups[new_gi].modified = SystemTime::now();
        }
        for sheet in self.sheets.iter_mut() {
            if let Some(g) = sheet.group {
                sheet.group = Some(remap(g));
            }
        }
        if let SidebarSelection::Group(g) = self.selection {
            self.selection = SidebarSelection::Group(remap(g));
        }
        // Dropping onto a group reveals the result.
        if let Some(p) = self.groups[new_gi].parent {
            if let Some(gr) = self.groups.get_mut(p) {
                gr.expanded = true;
            }
        }
        let name = self.groups[new_gi].name.clone();
        self.status = format!("Moved {name}");
        self.save_library();
        true
    }

    /// Browser build: sync sections don't exist on web (the library is
    /// local to the browser), so only Documents is ever shown.
    pub(crate) fn visible_sections() -> Vec<Section> {
        if cfg!(target_arch = "wasm32") {
            return vec![Section::Documents];
        }
        let mut sections = vec![Section::Documents];
        if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
            sections.push(Section::ICloud);
        }
        sections.push(Section::GoogleDrive);
        sections
    }

    /// Add a starter project's groups and sheets to the library, then open
    /// its first sheet. Templates are ordinary content, not a special mode.
    pub(crate) fn create_from_template(&mut self, key: &str) {
        let Some(template) = project_templates().into_iter().find(|t| t.key == key) else {
            return;
        };
        let mut first_child: Option<usize> = None;
        let mut first_sheet: Option<usize> = None;
        let now = SystemTime::now();
        // One new top-level group holds the template; its starter groups
        // become children, so the base library stays uncluttered.
        let mut root_name = template.name.to_string();
        let mut n = 1;
        while self.groups.iter().any(|g| {
            g.section == Section::Documents
                && g.parent.is_none()
                && g.name.eq_ignore_ascii_case(&root_name)
        }) {
            n += 1;
            root_name = format!("{} {n}", template.name);
        }
        self.groups.push(Group {
            id: new_group_id(),
            modified: now,
            name: root_name,
            section: Section::Documents,
            expanded: true,
            parent: None,
        });
        let root = self.groups.len() - 1;
        for group in template.groups {
            let name = group.name.to_string();
            self.groups.push(Group {
                id: new_group_id(),
                modified: now,
                name,
                section: Section::Documents,
                expanded: true,
                parent: Some(root),
            });
            let gi = self.groups.len() - 1;
            first_child.get_or_insert(gi);
            for sheet in group.sheets {
                let content = if sheet.content.trim_start().starts_with('#') {
                    sheet.content.to_string()
                } else {
                    format!("# {}\n\n{}", sheet.title, sheet.content)
                };
                self.sheets.push(Sheet {
                    id: new_sheet_id(),
                    conflict_of: None,
                    section: Section::Documents,
                    content,
                    group: Some(gi),
                    trashed: false,
                    modified: now,
                    material: false,
                    favorite: false,
                    keywords: Vec::new(),
                });
                let si = self.sheets.len() - 1;
                if let Some(id) = self.sheets.get(si).map(|s| s.id.clone()) {
                    self.created_dates.insert(id, now);
                }
                first_sheet.get_or_insert(si);
            }
        }
        if let Some(gi) = first_child {
            self.selection = SidebarSelection::Group(gi);
        } else {
            self.selection = SidebarSelection::Group(root);
        }
        if let Some(si) = first_sheet {
            self.selected_sheet = si;
            self.selected_sheets = vec![si];
        }
        self.pane_focus = PaneFocus::Sheets;
        self.ensure_visible_selection();
        // Starter content was not typed today: move the metric baseline so
        // it does not inflate today's words-written count.
        self.last_counted_words = Some(self.total_library_words());
        self.status = format!("Created the {} template", template.name);
        self.save_library();
    }

    /// Starter-project picker. Choosing a template appends its groups and
    /// sheets to the library (nothing existing is replaced).
    pub(crate) fn show_template_popup(&mut self, ctx: &egui::Context) {
        if !self.templates_open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<&'static str> = None;
        egui::Window::new("New from template")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(560.0, 460.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                ui.label(
                    RichText::new("Add a starter set of groups and sheets to this library")
                        .small()
                        .color(self.theme.text_dim()),
                );
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for template in project_templates() {
                            egui::Frame::new()
                                .fill(self.theme.bg_sheets())
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(12, 9))
                                .outer_margin(egui::Margin::symmetric(2, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(template.icon)
                                                .size(20.0)
                                                .color(self.theme.accent()),
                                        );
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(template.name)
                                                    .strong()
                                                    .size(14.0)
                                                    .color(self.theme.text_bright()),
                                            );
                                            ui.label(
                                                RichText::new(template.description)
                                                    .size(10.5)
                                                    .color(self.theme.text_faint()),
                                            );
                                            let sheet_count: usize = template
                                                .groups
                                                .iter()
                                                .map(|g| g.sheets.len())
                                                .sum();
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} groups · {sheet_count} sheets",
                                                    template.groups.len()
                                                ))
                                                .size(9.5)
                                                .color(self.theme.text_dim()),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(egui::Button::new("Use template"))
                                                    .clicked()
                                                {
                                                    chosen = Some(template.key);
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });
            });
        if let Some(key) = chosen {
            self.templates_open = false;
            self.create_from_template(key);
        }
        if !open {
            self.templates_open = false;
        }
    }

    /// Create a sheet in the group implied by the current selection.
    pub(crate) fn create_sheet(&mut self) {
        let g = self.default_group();
        let n = self.sheets.len() + 1;
        self.sheets.push(Sheet {
            section: self
                .groups
                .get(g)
                .map(|gr| gr.section)
                .unwrap_or(Section::Documents),
            id: new_sheet_id(),
            conflict_of: None,
            content: format!("# Sheet {n}\n\nStart writing...\n"),
            group: Some(g),
            trashed: false,
            modified: SystemTime::now(),

            material: false,

            favorite: false,
            keywords: Vec::new(),
        });
        self.selected_sheet = self.sheets.len() - 1;
        self.selected_sheets = vec![self.selected_sheet];
        if let Some(id) = self.sheets.get(self.selected_sheet).map(|s| s.id.clone()) {
            self.created_dates.insert(id, SystemTime::now());
        }
        if let Some(gr) = self.groups.get_mut(g) {
            gr.expanded = true;
        }
        let title = Self::inferred_title(&self.sheets[self.selected_sheet].content);
        self.selection = SidebarSelection::Sheet(self.selected_sheet);
        self.status = format!("Created {title}");
        self.save_library();
    }

    /// Move a sheet to the trash, keeping the selection on something visible.
    pub(crate) fn trash_sheet(&mut self, idx: usize) {
        let group = self.sheets.get(idx).and_then(|s| s.group);
        if let Some(sheet) = self.sheets.get_mut(idx) {
            if sheet.trashed {
                return;
            }
            sheet.trashed = true;
            let title = Self::inferred_title(&sheet.content);
            self.status = format!("Moved {title} to Trash");
        } else {
            return;
        }
        // Move selection off the trashed sheet, otherwise it would stay
        // visible with a dead trash button.
        self.selected_sheets.retain(|i| *i != idx);
        if self.selection == SidebarSelection::Sheet(idx) {
            self.selection = group
                .filter(|g| *g < self.groups.len())
                .map(SidebarSelection::Group)
                .unwrap_or(SidebarSelection::Filter(SmartFilter::All));
        }
        if self.selected_sheet == idx {
            self.selected_sheet = self.selected_sheets.first().copied().unwrap_or(usize::MAX);
        }
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Restore a trashed sheet to its group.
    pub(crate) fn restore_sheet(&mut self, idx: usize) {
        if let Some(sheet) = self.sheets.get_mut(idx) {
            if !sheet.trashed {
                return;
            }
            sheet.trashed = false;
            let title = Self::inferred_title(&sheet.content);
            self.status = format!("Restored {title}");
        } else {
            return;
        }
        // Jump to the restored sheet so it is visible in its group.
        if idx < self.sheets.len() {
            self.selection = SidebarSelection::Sheet(idx);
            self.selected_sheet = idx;
            self.selected_sheets = vec![idx];
        }
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Permanently delete a sheet.
    pub(crate) fn delete_sheet_forever(&mut self, idx: usize) {
        if idx >= self.sheets.len() {
            return;
        }
        let title = Self::inferred_title(&self.sheets[idx].content);
        let group = self.sheets[idx].group;
        let removed = self.sheets.remove(idx);
        // Sync must not resurrect it on another device.
        if !self.tombstones.iter().any(|t| t.id == removed.id) {
            self.tombstones.push(Tombstone {
                id: removed.id,
                section: removed.section,
            });
        }
        self.status = format!("Deleted {title} forever");
        self.remap_after_remove(idx, group);
        self.forget_history_above(idx);
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Permanently delete everything in the trash.
    pub(crate) fn empty_trash(&mut self) {
        let n = self.sheets.iter().filter(|s| s.trashed).count();
        // Tombstone first so sync drops (never resurrects) these elsewhere.
        for s in self.sheets.iter().filter(|s| s.trashed) {
            if !self.tombstones.iter().any(|t| t.id == s.id) {
                self.tombstones.push(Tombstone {
                    id: s.id.clone(),
                    section: s.section,
                });
            }
        }
        // Old index -> new index (None = removed).
        let map: Vec<Option<usize>> = {
            let mut kept = 0usize;
            self.sheets
                .iter()
                .map(|s| {
                    if s.trashed {
                        None
                    } else {
                        let m = Some(kept);
                        kept += 1;
                        m
                    }
                })
                .collect()
        };
        self.sheets.retain(|s| !s.trashed);
        let remap = |i: usize| map.get(i).copied().flatten();
        if n > 0 {
            // History follows the same remap; trashed sheets lose theirs.
            let mut history = std::collections::HashMap::new();
            for (k, v) in self.history.drain() {
                if let Some(nk) = remap(k) {
                    history.insert(nk, v);
                }
            }
            self.history = history;
            self.save_history();
        }
        self.selected_sheets = self
            .selected_sheets
            .iter()
            .filter_map(|i| remap(*i))
            .collect();
        self.selected_sheet = remap(self.selected_sheet).unwrap_or(usize::MAX);
        if let SidebarSelection::Sheet(s) = self.selection {
            match remap(s) {
                Some(ns) => self.selection = SidebarSelection::Sheet(ns),
                None => {
                    self.selection = SidebarSelection::Filter(SmartFilter::Trash);
                }
            }
        }
        self.status = if n == 0 {
            "Trash is already empty".to_string()
        } else {
            format!(
                "Emptied the trash ({n} {})",
                if n == 1 { "sheet" } else { "sheets" }
            )
        };
        self.ensure_visible_selection();
        self.reset_word_baseline();
        self.save_library();
    }

    /// Confirmation modal for irreversible deletion. Deleting a sheet or
    /// emptying the trash also drops its snapshots, so both actions get an
    /// explicit confirmation instead of firing from a single click.
    pub(crate) fn show_confirm_delete(&mut self, ctx: &egui::Context) {
        let Some(target) = self.confirm_delete.take() else {
            return;
        };
        let (heading, body, action) = match &target {
            ConfirmDelete::SheetForever(id) => {
                let name = self
                    .sheets
                    .iter()
                    .find(|s| &s.id == id)
                    .map(|s| Self::inferred_title(&s.content))
                    .unwrap_or_else(|| "This sheet".to_string());
                (
                    "Delete forever?",
                    format!(
                        "“{name}” and its saved snapshots will be permanently deleted. \
                     This cannot be undone."
                    ),
                    "Delete forever",
                )
            }
            ConfirmDelete::EmptyTrash => {
                let n = self.sheets.iter().filter(|s| s.trashed).count();
                (
                    "Empty the Trash?",
                    format!(
                        "{n} {} and their saved snapshots will be permanently deleted. \
                     This cannot be undone.",
                        if n == 1 { "sheet" } else { "sheets" }
                    ),
                    "Empty Trash",
                )
            }
        };
        let mut state: Option<bool> = None; // Some(true) = confirmed
        let resp = egui::Modal::new(egui::Id::new("confirm-delete")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(RichText::new(heading).strong().size(15.0));
            ui.add_space(6.0);
            ui.label(RichText::new(body).size(11.5));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    state = Some(false);
                }
                if ui
                    .button(RichText::new(action).color(Color32::from_rgb(0xd0, 0x4a, 0x4a)))
                    .clicked()
                {
                    state = Some(true);
                }
            });
        });
        let cancelled = resp.backdrop_response.clicked()
            || (state.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        match state {
            Some(true) => match target {
                ConfirmDelete::SheetForever(id) => {
                    if let Some(idx) = self.sheets.iter().position(|s| s.id == id) {
                        if self.sheets[idx].trashed {
                            self.delete_sheet_forever(idx);
                        } else {
                            self.status = "That sheet is no longer in the Trash".to_string();
                        }
                    }
                }
                ConfirmDelete::EmptyTrash => self.empty_trash(),
            },
            Some(false) => {}
            None if !cancelled => self.confirm_delete = Some(target),
            None => {}
        }
    }

    /// Keep `selected_sheet` pointing at something visible, if possible.
    pub(crate) fn ensure_visible_selection(&mut self) {
        let visible = self.visible_sheets();
        self.selected_sheets.retain(|i| visible.contains(i));
        if !visible.contains(&self.selected_sheet) {
            self.selected_sheet = self
                .selected_sheets
                .first()
                .copied()
                .or_else(|| visible.first().copied())
                .unwrap_or(0);
        }
        if self.selected_sheets.is_empty() && visible.contains(&self.selected_sheet) {
            self.selected_sheets = vec![self.selected_sheet];
        }
    }
}
