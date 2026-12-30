use super::*;

fn may_have_duplicate_pins(s: &BrowserState, w: &BrowserWindow) -> bool {
    let mut keys = HashSet::new();
    for group in s
        .groups
        .values()
        .filter(|g| g.pinned && g.window_id == w.id)
    {
        if !keys.insert((&group.profile_id, group.pin_key())) {
            return true;
        }
    }
    let index = (!keys.is_empty()).then(|| groups::group_index_arc(&s.groups));
    keys.clear();
    for id in &w.tab_ids {
        if let Some(tab) = s.tabs.get(id)
            && (tab.pin.is_some() || index.as_ref().is_some_and(|i| i.pinned.contains(id)))
            && !keys.insert((&tab.profile_id, tab.pin_key()))
        {
            return true;
        }
    }
    false
}

pub(super) fn by_profile(s: &BrowserState) -> IndexMap<ProfileId, Vec<WindowId>> {
    let mut order: Vec<WindowId> = Vec::new();
    let mut seen_windows: HashSet<&WindowId> = HashSet::new();
    for id in s.focus_order.iter().chain(s.window_order.iter()) {
        if is_regular(s.windows.get(id)) && seen_windows.insert(id) {
            order.push(id.clone());
        }
    }
    if let [id] = order.as_slice()
        && !may_have_duplicate_pins(s, &s.windows[id])
    {
        return IndexMap::new();
    }
    let mut by_profile: IndexMap<ProfileId, Vec<WindowId>> = IndexMap::new();
    for id in &order {
        let w = &s.windows[id];
        let mut seen: HashSet<&ProfileId> = HashSet::new();
        for t in w.tab_ids.iter().filter_map(|t| s.tabs.get(t)) {
            if !t.profile_id.is_incognito() && seen.insert(&t.profile_id) {
                by_profile
                    .entry(t.profile_id.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
    }
    by_profile
}
