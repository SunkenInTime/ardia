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

pub(super) fn let_go_of_page(s: &BrowserState, out: &mut BrowserState, t: &Arc<Tab>) {
    let shown = shown_in(s, t) && !t.url.is_empty();
    let next = next_holder(s, t).filter(|next| shown && next.id != t.id);
    let mut tab = (**t).clone();
    if let Some(next) = next.filter(|_| shares(s, Some(t))) {
        let mut holder = (**next).clone();
        holder.page = woken_page(next);
        freeze_onto(&mut tab, &holder);
        Arc::make_mut(&mut out.tabs).insert(holder.id.clone(), Arc::new(holder));
    } else {
        out.frozen_count -= 1;
        tab.page = if shown { woken_page(t) } else { asleep_from(t) };
    }
    Arc::make_mut(&mut out.tabs).insert(t.id.clone(), Arc::new(tab));
}

fn next_holder<'a>(s: &'a BrowserState, t: &'a Tab) -> Option<&'a Arc<Tab>> {
    let pinned = |x: &Tab| s.in_pinned_container(x.id.as_str());
    let same_pin = |x: &Tab| {
        x.pin_key() == t.pin_key()
            && x.container_id == t.container_id
            && family_of(s, x, t)
            && pinned(x) == pinned(t)
    };
    let waits = |x: &Tab| match &x.page.kind {
        PageKind::Idle => !x.url.is_empty(),
        PageKind::Frozen { holder } => !holds(s, s.tabs.get(holder).map(Arc::as_ref), x),
        _ => false,
    };
    let behind = |x: &Tab| s.focus_order.iter().position(|w| *w == x.window_id);
    let in_front = s
        .windows
        .values()
        .filter_map(|w| s.tabs.get(w.active_tab()?));
    let waiting: Vec<&Arc<Tab>> = in_front
        .filter(|x| x.id == t.id || same_pin(x))
        .filter(|x| shares(s, Some(x)) && waits(x))
        .collect();
    let one_is_empty = waiting.iter().any(|x| x.page.kind == PageKind::Idle);
    waiting
        .into_iter()
        .filter(|_| one_is_empty)
        .max_by_key(|x| (x.last_active_at, std::cmp::Reverse(behind(x))))
}
