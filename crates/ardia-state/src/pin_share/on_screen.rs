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
