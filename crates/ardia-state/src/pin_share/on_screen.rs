use super::*;

pub(super) fn shown_in(s: &BrowserState, t: &Tab) -> bool {
    s.windows.get(&t.window_id).is_some_and(|w| {
        w.profile_id == t.profile_id && w.active_tab_ids.get(&t.profile_id) == Some(&t.id)
    })
}

pub(super) fn on_screen_in_front(s: &BrowserState) -> Vec<TabId> {
    let front = s.focus_order.first().and_then(|id| s.windows.get(id));
    front.map_or_else(Vec::new, |w| crate::tab_use::shown_in(s, w))
}

pub(super) fn pictures_of_pages_elsewhere(s: &BrowserState) -> Option<BrowserState> {
    let empty: Vec<(TabId, Arc<Tab>)> = s
        .windows
        .values()
        .filter_map(|w| s.tabs.get(w.active_tab()?))
        .filter(|t| t.page.kind == PageKind::Idle && !t.url.is_empty())
        .filter_map(|t| Some((t.id.clone(), Arc::clone(holder_of(s, &t.id)?))))
        .collect();
    if empty.is_empty() {
        return None;
    }
    let mut next = s.clone();
    let tabs = Arc::make_mut(&mut next.tabs);
    for (id, holder) in empty {
        if let Some(tab) = tabs.get_mut(&id) {
            freeze_onto(Arc::make_mut(tab), &holder);
            next.frozen_count += 1;
        }
    }
    Some(next)
}
