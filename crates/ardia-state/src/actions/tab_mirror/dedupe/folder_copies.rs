use super::*;
use crate::closed::ClosedLists;

type Place = (WindowId, ProfileId, String);

fn place(g: &TabGroup) -> Place {
    let key = g.pin_key().to_owned();
    (g.window_id.clone(), g.profile_id.clone(), key)
}

fn join(groups: &mut groups::Groups, kept: &GroupId, copy: &GroupId) -> Vec<TabId> {
    let mut joining = groups[copy].tab_ids.clone();
    joining.retain(|t| !groups[kept].tab_ids.contains(t));
    let above = groups::ancestors(groups, kept.as_str());
    for former in groups::ancestors(groups, copy.as_str()) {
        if above.contains(&former) || former == *kept {
            continue;
        }
        let holder = Arc::make_mut(&mut groups[&former]);
        holder.tab_ids.retain(|t| !joining.contains(t));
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
    if let Some(token) = token.filter(|_| folder.chromium_group_id().is_none()) {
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
        order.retain(|t| !joining.contains(t));
        let mut previous: Option<&TabId> = None;
        for id in joining {
            let twin = own.iter().find(|t| key(t) == key(id));
            let after = twin.or(previous);
            let at = match after {
                Some(after) => order.iter().position(|t| t == after),
                None => order.iter().rposition(|t| own.contains(t)),
            };
            let at = at.map_or(order.len(), |at| at + 1);
            order.insert(at, id.clone());
            previous = Some(id);
        }
        order
    }
}
