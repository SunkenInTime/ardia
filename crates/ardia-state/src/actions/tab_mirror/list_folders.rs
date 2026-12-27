use super::*;

pub(super) struct ListTabs<'a> {
    pub(super) within: &'a IndexMap<String, Vec<TabId>>,
    pub(super) section: &'a HashSet<TabId>,
    pub(super) demoted: &'a HashSet<TabId>,
    pub(super) ids: &'a [TabId],
}

fn leave_former_ancestors(groups: &mut groups::Groups, was: &groups::Groups, moved: &GroupId) {
    let above = groups::ancestors(groups, moved.as_str());
    for former in groups::ancestors(was, moved.as_str()) {
        if above.contains(&former)
            || groups::ancestors(groups, former.as_str()).contains(moved)
            || !groups.contains_key(&former)
        {
            continue;
        }
        let taken = groups[moved].tab_ids.clone();
        let holder = Arc::make_mut(&mut groups[&former]);
        holder.tab_ids.retain(|t| !taken.contains(t));
        if holder.tab_ids.is_empty() {
            groups.shift_remove(&former);
        }
    }
}

impl Tx<'_> {
    pub(super) fn conform_list_folders(
        &mut self,
        window: &WindowId,
        profile: &ProfileId,
        spec: &Section,
        cur: &Section,
        tabs: &ListTabs<'_>,
    ) -> groups::Groups {
        let mut groups = (*self.s.groups).clone();
        let mut used_groups: HashSet<GroupId> = HashSet::new();
        let mut group_of: HashMap<String, GroupId> = HashMap::new();
        for (key, members) in tabs.within {
            let Some(src) = spec.groups.get(key) else {
                continue;
            };
            let own = cur
                .own
                .iter()
                .find(|g| !used_groups.contains(&g.id) && g.pin_key() == key)
                .or_else(|| {
                    self.s.groups.values().find(|g| {
                        !g.pinned
                            && g.window_id == *window
                            && g.profile_id == *profile
                            && !used_groups.contains(&g.id)
                            && g.pin_key() == key
                    })
                })
                .cloned();
            let id = own
                .as_ref()
                .map_or_else(|| self.ids.group(), |g| g.id.clone());
            used_groups.insert(id.clone());
            group_of.insert(key.clone(), id.clone());
            let outside: Vec<TabId> = own
                .as_ref()
                .map(|g| {
                    g.tab_ids
                        .iter()
                        .filter(|x| !tabs.section.contains(*x) && tabs.ids.contains(*x))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let mut g = own.map(|g| (*g).clone()).unwrap_or_else(|| {
                let mut g = TabGroup::new(
                    id.clone(),
                    window.clone(),
                    profile.clone(),
                    Vec::new(),
                    self.now,
                );
                g.collapsed = src.group.collapsed;
                g.auto_ungroup = src.group.auto_ungroup;
                g
            });
            g.pin_key = key_field(id.as_str(), key);
            g.name = src.group.name.clone();
            g.icon = src.group.icon.clone();
            g.color = src.group.color;
            g.pinned = false;
            g.tab_ids = members.iter().chain(outside.iter()).cloned().collect();
            g.parent_id = src.parent.as_ref().and_then(|p| group_of.get(p).cloned());
            groups.insert(id, Arc::new(g));
        }
        let was = groups::group_index_arc(&self.s.groups);
        let held_for_another = |holder: &GroupId, t: &TabId| {
            !tabs.section.contains(t)
                && was.innermost.get(t).is_some_and(|owner| {
                    std::iter::once(owner.clone())
                        .chain(groups::ancestors(&self.s.groups, owner.as_str()))
                        .find(|g| g == holder || used_groups.contains(g))
                        .is_some_and(|g| g != *holder)
                })
        };
        for id in group_of.values() {
            if let Some(g) = groups.get_mut(id)
                && g.tab_ids.iter().any(|t| held_for_another(id, t))
            {
                Arc::make_mut(g)
                    .tab_ids
                    .retain(|t| !held_for_another(id, t));
            }
        }
        for id in group_of.values() {
            let held = groups[id].tab_ids.clone();
            groups::hold_in_ancestors(&mut groups, id, &held);
        }
        for id in group_of.values() {
            leave_former_ancestors(&mut groups, &self.s.groups, id);
        }
        let mut kept_keys: HashSet<&str> = group_of.keys().map(String::as_str).collect();
        let open_elsewhere_or_pinned_here = |key: &str| {
            self.s.groups.values().any(|g| {
                g.pinned == (g.window_id == *window)
                    && g.profile_id == *profile
                    && g.pin_key() == key
            })
        };
        let mut leftover: HashSet<GroupId> = HashSet::new();
        for g in &cur.own {
            if used_groups.contains(&g.id) {
                continue;
            }
            let left: Vec<TabId> = g
                .tab_ids
                .iter()
                .filter(|x| {
                    (!tabs.section.contains(*x) || tabs.demoted.contains(*x))
                        && tabs.ids.contains(*x)
                        && !held_for_another(&g.id, x)
                })
                .cloned()
                .collect();
            if left.is_empty() {
                groups.shift_remove(&g.id);
            } else {
                let mut edited = (**g).clone();
                if !open_elsewhere_or_pinned_here(g.pin_key()) || !kept_keys.insert(g.pin_key()) {
                    edited.pin_key = None;
                }
                edited.tab_ids = left;
                groups.insert(g.id.clone(), Arc::new(edited));
                leftover.insert(g.id.clone());
            }
        }
        for id in &leftover {
            if let Some(g) = groups.get(id).cloned()
                && g.parent_id
                    .as_ref()
                    .is_some_and(|p| !groups.contains_key(p))
            {
                let mut edited = (*g).clone();
                edited.parent_id = None;
                groups.insert(id.clone(), Arc::new(edited));
            }
        }
        groups
    }
}
