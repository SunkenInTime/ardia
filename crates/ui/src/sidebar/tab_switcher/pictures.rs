use super::{BrowserState, PICTURE_WATCH, TabId, TabSwitcherView};

pub fn settle_target(state: &BrowserState, window: &str) -> Option<(u64, TabId)> {
    if state.settings.tab_switcher_view != TabSwitcherView::Thumbnails {
        PICTURE_WATCH.with(|watch| {
            if let Some((seen, generation)) = watch.borrow_mut().get_mut(window)
                && seen.take().is_some()
            {
                *generation += 1;
            }
        });
        return None;
    }
    let tab = state.active_tab(window)?;
    let loading = tab.live.loading;
    let seen = (tab.id.clone(), tab.url.clone(), loading);
    PICTURE_WATCH.with(|m| {
        let mut m = m.borrow_mut();
        let entry = m.entry(window.to_owned()).or_insert((None, 0));
        if entry.0.as_ref() == Some(&seen) {
            return None;
        }
        entry.0 = Some(seen);
        entry.1 += 1;
        (!loading).then(|| (entry.1, tab.id.clone()))
    })
}

pub fn settle_current(window: &str, generation: u64) -> bool {
    PICTURE_WATCH.with(|m| m.borrow().get(window).is_some_and(|w| w.1 == generation))
}
