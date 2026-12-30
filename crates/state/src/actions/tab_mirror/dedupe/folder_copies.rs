use super::*;
use crate::closed::ClosedLists;

type Place = (WindowId, ProfileId, String);

fn place(g: &TabGroup) -> Place {
    let key = g.pin_key().to_owned();
    (g.window_id.clone(), g.profile_id.clone(), key)
}

fn join(groups: &mut groups::Groups, kept: &GroupId, copy: &GroupId) -> Vec<TabId> {
    let mut joining = groups[copy].tab_ids.clone();
    let existing: HashSet<_> = groups[kept].tab_ids.iter().collect();
    joining.retain(|t| !existing.contains(t));
    let leaving: HashSet<_> = joining.iter().collect();
    let above = groups::ancestors(groups, kept.as_str());
    for former in groups::ancestors(groups, copy.as_str()) {
        if above.contains(&former) || former == *kept {
            continue;
        }
        let holder = Arc::make_mut(&mut groups[&former]);
        holder.tab_ids.retain(|t| !leaving.contains(t));
    }
    let removed = groups.shift_remove(copy);
    let token = removed.and_then(|g| g.chromium_group_id().map(str::to_owned));
    for inside in groups.values_mut() {
        if inside.parent_id.as_ref() == Some(copy) {
            Arc::make_mut(inside).parent_id = Some(kept.clone());
        }
    }
    let folder = Arc::make_mut(&mut groups[kept]);
    folder.tab_ids.extend(joining.iter().cloned());
    if let Some(token) = token {
        folder.set_chromium_group_id(token);
    }
    groups::hold_in_ancestors(groups, kept, &joining);
    joining
}

fn closed_lists_name_one(closed: &ClosedLists, joined: &HashMap<GroupId, GroupId>) -> bool {
    let tabs = closed.tabs.iter().chain(closed.all_cleaned());
    let mut homes = tabs.flat_map(|t| t.group.iter().chain(&t.parents));
    let folders = closed.groups.iter().chain(&closed.deleted_groups);
    let mut parents = folders.filter_map(|f| f.group.parent_id.as_ref());
    homes.any(|home| joined.contains_key(&home.id)) || parents.any(|p| joined.contains_key(p))
}

impl Tx<'_> {
    pub(super) fn join_folder_copies(&mut self, prev: &BrowserState) {
        let mut copies: IndexMap<Place, Vec<GroupId>> = IndexMap::new();
        for g in self.s.groups.values() {
            if !g.pinned && is_regular(self.s.windows.get(&g.window_id)) {
                copies.entry(place(g)).or_default().push(g.id.clone());
            }
        }
        copies.retain(|_, ids| ids.len() > 1);
        if copies.is_empty() {
            return;
        }
        let was_here = |id: &GroupId, window: &WindowId| {
            let was = prev.groups.get(id);
            was.is_some_and(|was| was.window_id == *window)
        };
        let before = Arc::clone(&self.s.groups);
        let mut groups = (*before).clone();
        let mut moved: Vec<(WindowId, Vec<TabId>, Vec<TabId>)> = Vec::new();
        let mut joined: HashMap<GroupId, GroupId> = HashMap::new();
        for ((window, ..), mut ids) in copies {
            ids.sort_by_key(|id| was_here(id, &window));
            let kept = ids.remove(0);
            for copy in ids {
                let own = groups[&kept].tab_ids.clone();
                let joining = join(&mut groups, &kept, &copy);
                moved.push((window.clone(), own, joining));
                joined.insert(copy, kept.clone());
            }
        }
        groups.retain(|_, g| !g.tab_ids.is_empty());
        groups::reparent(&mut groups, &before);
        self.set_groups(groups);
        self.rename_saved_folders(&joined);
        for (window, own, joining) in moved {
            let order = self.s.windows[&window].tab_ids.clone();
            let order = self.beside_their_twins(order, &own, &joining);
            if let Some(w) = self.window_mut(&window) {
                w.tab_ids = order;
            }
            self.reorder_window(&window);
        }
    }

    pub(in crate::actions::tab_mirror) fn rename_saved_folders(
        &mut self,
        joined: &HashMap<GroupId, GroupId>,
    ) {
        if closed_lists_name_one(&self.s.closed, joined) {
            let closed = self.closed_mut();
            let cleaned = closed.private_cleaned.values_mut().flatten();
            let tabs = closed.tabs.iter_mut().chain(closed.cleaned_tabs.iter_mut());
            for tab in tabs.chain(cleaned) {
                let homes = tab.group.iter_mut().chain(&mut tab.parents);
                for home in homes {
                    if let Some(kept) = joined.get(&home.id) {
                        home.was_joined_with(kept);
                    }
                }
            }
            let folders = closed.groups.iter_mut();
            for folder in folders.chain(closed.deleted_groups.iter_mut()) {
                let parent = &mut folder.group.parent_id;
                if let Some(kept) = parent.as_ref().and_then(|p| joined.get(p)) {
                    *parent = Some(kept.clone());
                }
            }
        }
        let names_one = |v: &SplitView| {
            let mut homes = v.origins.values().flat_map(|origin| &origin.groups);
            homes.any(|home| joined.contains_key(&home.id))
        };
        let splits = self.s.splits.values().filter(|v| names_one(v));
        let splits: Vec<SplitId> = splits.map(|v| v.id.clone()).collect();
        for id in splits {
            if let Some(split) = self.splits_mut().get_mut(&id) {
                let origins = Arc::make_mut(split).origins.values_mut();
                for home in origins.flat_map(|origin| &mut origin.groups) {
                    if let Some(kept) = joined.get(&home.id) {
                        home.was_joined_with(kept);
                    }
                }
            }
        }
    }

    fn beside_their_twins(
        &self,
        mut order: Vec<TabId>,
        own: &[TabId],
        joining: &[TabId],
    ) -> Vec<TabId> {
        let key = |id: &TabId| self.s.tabs.get(id).map(|t| t.pin_key());
        let incoming: HashSet<_> = joining.iter().collect();
        order.retain(|t| !incoming.contains(t));
        let positions: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i + 1))
            .collect();
        let mut twins = HashMap::new();
        let mut last = None;
        for id in own {
            let at = positions.get(id).copied();
            last = last.max(at);
            twins.entry(key(id)).or_insert(at.unwrap_or(order.len()));
        }
        let mut runs: HashMap<usize, Vec<&[TabId]>> = HashMap::new();
        let mut end = joining.len();
        for (i, id) in joining.iter().enumerate().rev() {
            let twin = twins.get(&key(id)).copied();
            if i == 0 || twin.is_some() {
                let at = twin.or(last).unwrap_or(order.len());
                runs.entry(at).or_default().push(&joining[i..end]);
                end = i;
            }
        }
        let mut result = Vec::with_capacity(order.len() + joining.len());
        for at in 0..=order.len() {
            for run in runs.get(&at).into_iter().flatten() {
                result.extend_from_slice(run);
            }
            if let Some(id) = order.get(at) {
                result.push(id.clone());
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_folder_order_matches_inserting_each_copy_after_its_twin() {
        let ids = IdGen::with_launch("twins");
        let own: Vec<_> = (0..3).map(|_| ids.tab()).collect();
        let joining: Vec<_> = (0..4).map(|_| ids.tab()).collect();
        for mut choices in 0..4usize.pow(4) {
            let mut s = BrowserState::default();
            for id in own.iter().chain(&joining) {
                let mut t = Tab::new(
                    id.clone(),
                    WindowId::new("w"),
                    ProfileId::default_profile(),
                    "",
                    0,
                );
                if joining.contains(id) {
                    t.pin_key = own.get(choices % 4).map(ToString::to_string);
                    choices /= 4;
                }
                Arc::make_mut(&mut s.tabs).insert(id.clone(), Arc::new(t));
            }
            let mut expected = own.clone();
            let mut previous = None;
            for id in &joining {
                let twin = own
                    .iter()
                    .find(|t| s.tabs[*t].pin_key() == s.tabs[id].pin_key());
                let at = twin.or(previous).map_or(expected.len(), |after| {
                    expected.iter().position(|t| t == after).unwrap() + 1
                });
                expected.insert(at, id.clone());
                previous = Some(id);
            }
            let order = joining.iter().chain(&own).cloned().collect();
            let tx = Tx::new(&mut s, 0, &ids);
            assert_eq!(tx.beside_their_twins(order, &own, &joining), expected);
        }
    }
}
