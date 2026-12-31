use super::pin_mirror::is_regular;
use super::*;
use crate::group_carry::{Carry, carry_plan, held_by};

mod pins;

impl Tx<'_> {
    pub(super) fn move_tabs(
        &mut self,
        ids: &[TabId],
        window: &WindowId,
        before: Option<&TabId>,
    ) -> Result<(), ActionError> {
        self.require_window(window)?;
        if let Some(first) = ids.first()
            && self.require_listed_tab(first)?.window_id != *window
        {
            return self.move_tabs_in_from(ids, window, before);
        }
        let mut moving = Vec::with_capacity(ids.len());
        let mut seen = (ids.len() > 8).then(|| HashSet::with_capacity(ids.len()));
        for id in ids {
            let duplicate = match &mut seen {
                Some(set) => !set.insert(id),
                None => moving.contains(id),
            };
            if duplicate {
                continue;
            }
            if self.require_listed_tab(id)?.window_id != *window {
                return Err(ActionError::Invalid(
                    "tabs only move together inside their own window",
                ));
            }
            moving.push(id.clone());
        }
        if let Some(w) = self.window_mut(window) {
            if let Some(seen) = seen {
                w.tab_ids.retain(|t| !seen.contains(t));
            } else {
                w.tab_ids.retain(|t| !moving.contains(t));
            }
            let at = before
                .and_then(|b| w.tab_ids.iter().position(|t| t == b))
                .unwrap_or(w.tab_ids.len());
            w.tab_ids.splice(at..at, moving.iter().cloned());
        }
        self.sidebar_moves.extend(moving);
        self.reorder_window(window);
        Ok(())
    }

    fn move_tabs_in_from(
        &mut self,
        ids: &[TabId],
        window: &WindowId,
        before: Option<&TabId>,
    ) -> Result<(), ActionError> {
        let mut seen = HashSet::with_capacity(ids.len());
        let moving: Vec<TabId> = ids.iter().filter(|t| seen.insert(*t)).cloned().collect();
        let source = self.require_listed_tab(&moving[0])?.window_id.clone();
        for id in &moving {
            if self.require_listed_tab(id)?.window_id != source {
                return Err(ActionError::Invalid(
                    "tabs only move together from one window",
                ));
            }
        }
        let index = before
            .and_then(|b| {
                self.s
                    .windows
                    .get(window)?
                    .tab_ids
                    .iter()
                    .position(|t| t == b)
            })
            .unwrap_or(usize::MAX);
        self.move_tabs_across(&moving, window, index)
    }
}

impl Tx<'_> {
    pub(super) fn groups_held_by(&self, tabs: &[TabId]) -> Vec<Arc<TabGroup>> {
        let moving: HashSet<&TabId> = tabs.iter().collect();
        self.s
            .groups
            .values()
            .filter(|g| !g.pinned && held_by(&g.tab_ids, &moving))
            .cloned()
            .collect()
    }

    pub(super) fn move_tabs_across(
        &mut self,
        tabs: &[TabId],
        window: &WindowId,
        index: usize,
    ) -> Result<(), ActionError> {
        let carried = self.groups_held_by(tabs);
        if self.move_regular_batch(tabs, window, index, &carried)? {
            return Ok(());
        }
        let before = self.landing_before(tabs, window, index);
        let emptied = self.moves_whole_window(tabs);
        let mut pins = Vec::new();
        for tab in tabs {
            if let Some(landed) = self.move_pin(tab, window)? {
                pins.push(landed);
                continue;
            }
            let at = before.as_ref().and_then(|b| {
                let w = self.s.windows.get(window)?;
                w.tab_ids.iter().position(|t| t == b)
            });
            self.move_tab(tab, window, at.unwrap_or(usize::MAX))?;
        }
        self.place_pins(&pins, window, before.as_ref())?;
        self.land_carried_groups(window, &carried);
        self.close_emptied(emptied);
        Ok(())
    }

    pub(super) fn move_regular_batch(
        &mut self,
        tabs: &[TabId],
        window: &WindowId,
        index: usize,
        carried: &[Arc<TabGroup>],
    ) -> Result<bool, ActionError> {
        if tabs.len() < 2 || !is_regular(self.s.windows.get(window)) {
            return Ok(false);
        }
        let first = self.require_listed_tab(&tabs[0])?;
        let from = &first.window_id;
        if from == window || !is_regular(self.s.windows.get(from)) {
            return Ok(false);
        }
        let groups = groups::group_index_arc(&self.s.groups);
        let mut gone = HashSet::with_capacity(tabs.len());
        for id in tabs {
            let t = self.require_listed_tab(id)?;
            if t.window_id != *from
                || t.profile_id.is_incognito()
                || t.pin.is_some()
                || groups.pinned.contains(id)
                || !gone.insert(id.clone())
                || self.s.split_of(id.as_str()).is_some_and(|split| {
                    !split.origins.is_empty() || crate::tab_share::shares_tabs(self.s)
                })
            {
                return Ok(false);
            }
        }
        self.settle_peeks(&gone);
        self.detach_closing_from_splits(&gone, |tab| gone.contains(tab));
        self.set_groups(groups::leave_groups(&self.s.groups, &gone));
        let source = self.require_window(from)?;
        let mut active = source.active_tab_ids.clone();
        active.retain(|profile, id| {
            if !gone.contains(id) {
                return true;
            }
            if let Some(next) = self.successor(&source, profile, id, &gone) {
                *id = next;
                return true;
            }
            false
        });
        drop(source);
        if let Some(w) = self.window_mut(from) {
            w.tab_ids.retain(|t| !gone.contains(t));
            w.active_tab_ids = active;
        }
        if let Some(w) = self.window_mut(window) {
            let at = index.min(w.tab_ids.len());
            w.tab_ids.splice(at..at, tabs.iter().cloned());
        }
        for id in tabs {
            if let Some(t) = self.tab_mut(id) {
                t.move_to_window(window);
                t.opener_id = None;
            }
        }
        if self.s.windows[from].tab_ids.is_empty() {
            self.close_window(from, false);
        } else {
            self.reorder_window(from);
        }
        for id in tabs {
            let profile = self.s.tabs[id].profile_id.clone();
            if !self.arrives_behind(&profile, id, window) {
                self.activate(id);
            }
        }
        if carried.is_empty() {
            self.reorder_window(window);
        } else {
            self.land_carried_groups(window, carried);
        }
        Ok(true)
    }

    fn landed_as(&self, group: &TabGroup, window: &WindowId, id: &TabId) -> TabId {
        let swapped =
            self.s.tabs.get(id).filter(|t| {
                !group.pinned && t.window_id != group.window_id && t.window_id != *window
            });
        swapped
            .and_then(|copy| {
                let landed = self.s.windows.get(window)?.tab_ids.iter();
                landed.filter_map(|t| self.s.tabs.get(t)).find(|t| {
                    t.page.has_page()
                        && t.profile_id == copy.profile_id
                        && t.pin_key() == copy.pin_key()
                })
            })
            .map_or_else(|| id.clone(), |t| t.id.clone())
    }

    pub(super) fn land_carried_groups(&mut self, window: &WindowId, carried: &[Arc<TabGroup>]) {
        let mirrored = is_regular(self.s.windows.get(window));
        let carried: Vec<Arc<TabGroup>> = carried
            .iter()
            .filter(|g| !(g.pinned && mirrored))
            .cloned()
            .collect();
        if carried.is_empty() {
            return;
        }
        let members: Vec<Vec<TabId>> = carried
            .iter()
            .map(|g| {
                g.tab_ids
                    .iter()
                    .map(|t| self.landed_as(g, window, t))
                    .filter(|t| self.s.tabs.get(t).is_some_and(|t| t.pin.is_none()))
                    .collect()
            })
            .collect();
        let covered: Vec<bool> = {
            let arrived: HashSet<&TabId> = self
                .s
                .windows
                .get(window)
                .map(|w| w.tab_ids.iter().collect())
                .unwrap_or_default();
            members.iter().map(|m| held_by(m, &arrived)).collect()
        };
        let positions: HashMap<_, _> = carried
            .iter()
            .enumerate()
            .map(|(i, g)| (&g.id, i))
            .collect();
        let parents: Vec<Option<usize>> = carried
            .iter()
            .map(|g| g.parent_id.as_ref().and_then(|p| positions.get(p).copied()))
            .collect();
        let mut blocks: Vec<Vec<TabId>> = Vec::new();
        let mut landed: Vec<TabGroup> = Vec::new();
        let plans = carry_plan(&covered, &parents);
        for ((group, plan), kept) in carried.iter().zip(plans).zip(members) {
            let Carry::Lands { parent } = plan else {
                continue;
            };
            let mut moved = (**group).clone();
            moved.tab_ids = kept;
            moved.window_id = window.clone();
            moved.parent_id = parent.map(|p| carried[p].id.clone());
            if moved.parent_id.is_none() {
                blocks.push(moved.tab_ids.clone());
            }
            landed.push(moved);
        }
        if landed.is_empty() {
            return;
        }
        changes::extend_unique(&mut self.out.changes.groups, landed.iter().map(|g| &g.id));
        self.s.lookups.reset_groups();
        let all = Arc::make_mut(&mut self.s.groups);
        for moved in landed {
            all.insert(moved.id.clone(), Arc::new(moved));
        }
        self.out.changes.note(Topics::GROUPS, false);
        if let Some(w) = self.window_mut(window) {
            let mut by_tab = HashMap::new();
            for (i, block) in blocks.iter().enumerate() {
                by_tab.extend(block.iter().map(|id| (id, i)));
            }
            let mut emitted = vec![false; blocks.len()];
            let mut order = Vec::with_capacity(w.tab_ids.len());
            for id in &w.tab_ids {
                match by_tab.get(id) {
                    Some(&i) if !emitted[i] => {
                        order.extend_from_slice(&blocks[i]);
                        emitted[i] = true;
                    }
                    Some(_) => {}
                    None => order.push(id.clone()),
                }
            }
            w.tab_ids = order;
        }
        self.reorder_window(window);
    }
}

#[cfg(test)]
mod tests;
