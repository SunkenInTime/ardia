use super::*;
use crate::actions::pin_homes::{same_address, went_on_in};

pub(super) fn outlives_its_pin(w: &BrowserWindow, t: &Tab) -> bool {
    let shown = w.active_tab_ids.values().any(|active| *active == t.id);
    let off_screen_copy =
        matches!(t.page.kind, PageKind::Frozen { .. }) && t.profile_id != w.profile_id;
    t.page.has_page() || (shown && !off_screen_copy)
}

pub(super) fn stays_open(w: &BrowserWindow, t: &Tab, pins: &Section) -> bool {
    outlives_its_pin(w, t) || has_own_page(t, pins)
}

fn has_own_page(t: &Tab, pins: &Section) -> bool {
    let is_picture = matches!(t.page.kind, PageKind::Frozen { .. });
    let is_still_pinned = |item: &Item| same_address(pin_home(&item.tab), pin_home(t));
    crate::sync_writes::writing_from_sync()
        && !is_picture
        && went_on_in(t)
        && !pins.items.iter().any(is_still_pinned)
}

fn is_page(url: &str) -> bool {
    !crate::tabs::is_blank_address(url) && !crate::tabs::is_new_tab_url(url)
}

fn holds_address(tab: &Tab) -> bool {
    is_page(&tab.url)
}

fn is_entry_of_pin(entry: &crate::closed::ClosedTab, tab: &Tab) -> bool {
    let id = entry.tab_id.as_ref().map(TabId::as_str);
    entry.pin_key.as_deref().or(id) == Some(tab.pin_key())
        && entry.tab.profile_id == tab.profile_id
        && entry.tab.url == tab.url
}

fn reopens_in_its_pin(s: &BrowserState, entry: &crate::closed::ClosedTab) -> bool {
    let pin = entry.tab_id.as_ref().and_then(|id| s.tabs.get(id));
    entry.pinned_tile && pin.is_some_and(|t| t.is_pinned())
}

fn is_listed(s: &BrowserState, tab: &Tab, now: Millis) -> bool {
    let mut entries = s.closed.tabs.iter().filter(|c| is_entry_of_pin(c, tab));
    entries.any(|c| c.closed_at == now || !reopens_in_its_pin(s, c))
}

pub(in crate::actions) fn was_opened(tab: &Tab) -> bool {
    tab.page.wake.is_some() || tab.last_active_at > tab.created_at
}

fn is_at_home(tab: &Tab) -> bool {
    let home = tab.pinned_url.as_deref();
    home.is_some_and(|home| same_address(home, &tab.url))
}

fn gives_up_page(was: &Tab, now: Option<&Arc<Tab>>) -> bool {
    let is_blank_now = now.is_some_and(|t| !holds_address(t));
    holds_address(was) && (!is_at_home(was) || is_blank_now)
}

fn replaced_by_pictures(
    before: &BrowserState,
    authored: &BrowserState,
    settled: &BrowserState,
) -> Vec<Arc<Tab>> {
    let was_open = |id: &TabId| {
        let was = before.tabs.get(id);
        was.is_some_and(|t| t.page.has_page() || t.page.kind == PageKind::Idle)
    };
    let is_picture = |id: &TabId| {
        let now = settled.tabs.get(id);
        now.is_some_and(|t| crate::pin_share::holder_of_page(Some(t)).is_some())
    };
    let changed = crate::state::changed_tab_ids(&settled.tabs, &authored.tabs);
    changed
        .iter()
        .filter(|id| was_open(id) && is_picture(id))
        .filter_map(|id| authored.tabs.get(id))
        .filter(|t| gives_up_page(t, settled.tabs.get(&t.id)))
        .cloned()
        .collect()
}

impl BrowserState {
    pub(in crate::actions) fn settle_pins_between_windows(
        &mut self,
        prev: &BrowserState,
        now: Millis,
        ids: &IdGen,
        mut out: Outcome,
    ) -> Outcome {
        let Some(settled) = crate::pin_share::settle_shared_pins(self, prev) else {
            return out;
        };
        let replaced = replaced_by_pictures(prev, self, &settled);
        out.changes.note_settled(self, &settled);
        *self = settled;
        let mut tx = Tx::new(self, now, ids);
        tx.out = out;
        tx.record_left_pages(replaced);
        tx.out
    }
}

pub(in crate::actions) fn is_untouched(tab: &Tab) -> bool {
    !was_opened(tab) && is_at_home(tab)
}

impl Tx<'_> {
    pub(in crate::actions) fn closing_page(&self, tab: &Arc<Tab>) -> Arc<Tab> {
        let own_page = holds_address(tab);
        if own_page && (was_opened(tab) || tab.page.has_page())
            || !self.s.in_pinned_container(tab.id.as_str())
        {
            return Arc::clone(tab);
        }
        let (staying, leaving): (Vec<_>, Vec<_>) = self
            .s
            .tabs
            .values()
            .filter(|t| t.id != tab.id && t.pin_key() == tab.pin_key())
            .filter(|t| t.profile_id == tab.profile_id && holds_address(t))
            .filter(|t| self.s.in_pinned_container(t.id.as_str()))
            .filter_map(|t| Some((self.s.windows.get(&t.window_id)?, t)))
            .filter(|(w, _)| w.kind == WindowKind::Main)
            .partition(|(w, t)| outlives_its_pin(w, t));
        leaving
            .into_iter()
            .map(|(_, t)| t)
            .filter(|t| !own_page || (was_opened(t) && same_address(&t.url, &tab.url)))
            .filter(|t| !staying.iter().any(|(_, s)| same_address(&s.url, &t.url)))
            .max_by_key(|t| (was_opened(t), t.last_active_at))
            .map_or_else(|| Arc::clone(tab), Arc::clone)
    }

    fn page_left_by(&self, tab: &Tab) -> String {
        if let Some(now) = self.s.tabs.get(&tab.id) {
            return now.url.clone();
        }
        let closed = &self.s.closed;
        let groups = closed.groups.iter().chain(&closed.deleted_groups);
        let in_group = groups.filter(|g| g.closed_at == self.now).find_map(|g| {
            g.tabs
                .get(g.closed_tab_ids.iter().position(|id| *id == tab.id)?)
        });
        let mut alone = closed.tabs.iter().rev();
        let alone = alone.find(|c| c.closed_at == self.now && c.tab_id.as_ref() == Some(&tab.id));
        in_group
            .or(alone.map(|c| &c.tab))
            .map_or_else(|| tab.url.clone(), |page| page.url.clone())
    }

    fn end_of_pins(&self, window: &WindowId, profile: &ProfileId) -> usize {
        let order = self.s.windows.get(window).map_or(&[][..], |w| &w.tab_ids);
        let tabs = order.iter().filter_map(|id| self.s.tabs.get(id));
        tabs.filter(|t| t.profile_id == *profile && self.s.in_pinned_container(t.id.as_str()))
            .count()
    }

    pub(in crate::actions) fn record_dropped_copies(
        &mut self,
        prev: &BrowserState,
        authored: &BrowserState,
    ) {
        if Arc::ptr_eq(&self.s.tabs, &authored.tabs) {
            return;
        }
        let mut dropped: Vec<Arc<Tab>> = authored
            .tabs
            .values()
            .filter(|tab| !self.s.tabs.contains_key(&tab.id) && prev.tabs.contains_key(&tab.id))
            .filter(|tab| holds_address(tab))
            .cloned()
            .collect();
        if dropped.is_empty() {
            return;
        }
        dropped.sort_by_key(|t| std::cmp::Reverse((was_opened(t), t.last_active_at)));
        let keys: HashSet<&str> = dropped.iter().map(|tab| tab.pin_key()).collect();
        let ids: HashSet<&TabId> = dropped.iter().map(|tab| &tab.id).collect();
        let mut kept: Vec<(Arc<Tab>, String)> = prev
            .tabs
            .values()
            .filter(|t| keys.contains(t.pin_key()) && !ids.contains(&t.id))
            .map(|t| (Arc::clone(t), self.page_left_by(t)))
            .collect();
        let is_copy = |a: &Tab, b: &Tab| {
            a.pin_key() == b.pin_key()
                && (a.profile_id == b.profile_id
                    || crate::pin_share::top_apps_shared(prev, &a.profile_id, &b.profile_id))
        };
        let forgotten = self.out.changes.forgotten_tabs.iter();
        let forgotten: Vec<_> = forgotten.filter_map(|id| prev.tabs.get(id)).collect();
        let mut lost = Vec::new();
        for tab in dropped {
            if forgotten
                .iter()
                .any(|f| holds_address(f) && is_copy(f, &tab))
            {
                continue;
            }
            let untouched = is_untouched(&tab) && is_untouched(&prev.tabs[&tab.id]);
            let shows_it = |t: &Arc<Tab>| is_copy(t, &tab) && same_address(&t.url, &tab.url);
            let is_pin = |t: &Arc<Tab>| self.s.in_pinned_container(t.id.as_str());
            let mut tabs = self.s.tabs.values();
            if lost.iter().any(shows_it) || tabs.any(|t| shows_it(t) && is_pin(t)) {
                continue;
            }
            let keeps_page = |url: &str| same_address(url, &tab.url) || (untouched && is_page(url));
            let own = &prev.tabs[&tab.id];
            let mut copies = kept
                .iter()
                .filter(|(was, _)| is_copy(was, &tab) && is_copy(was, own));
            if !copies.any(|(_, url)| keeps_page(url)) {
                kept.push((Arc::clone(&tab), tab.url.clone()));
                lost.push(tab);
            }
        }
        self.record_pages(&lost, true);
    }

    pub(in crate::actions) fn record_replaced_page(&mut self, was: Arc<Tab>) {
        let mut left = vec![was];
        self.keep_given_up_pages(&mut left);
        self.record_left_pages(left);
    }

    pub(in crate::actions) fn keep_given_up_pages(&self, left: &mut Vec<Arc<Tab>>) {
        left.retain(|was| gives_up_page(was, self.s.tabs.get(&was.id)));
    }

    pub(in crate::actions) fn record_left_pages(&mut self, mut left: Vec<Arc<Tab>>) {
        if left.is_empty() {
            return;
        }
        left.sort_by_key(|t| std::cmp::Reverse((was_opened(t), t.last_active_at)));
        let open = self.s.tabs.values();
        let mut known: HashSet<(&ProfileId, &str)> =
            open.map(|t| (&t.profile_id, t.url.as_str())).collect();
        let lost: Vec<Arc<Tab>> = left
            .iter()
            .filter(|t| known.insert((&t.profile_id, t.url.as_str())))
            .filter(|t| !is_listed(self.s, t, self.now))
            .cloned()
            .collect();
        self.record_pages(&lost, false);
    }

    fn record_pages(&mut self, lost: &[Arc<Tab>], joins_batch: bool) {
        if lost.is_empty() {
            return;
        }
        let now = self.now;
        let recorded = &self.s.closed.tabs;
        let earlier = recorded.iter().rposition(|c| c.closed_at != now);
        let first = earlier.map_or(0, |at| at + 1);
        let batch = recorded
            .get(first)
            .filter(|_| joins_batch)
            .and_then(|c| c.close_batch.clone())
            .or_else(|| (lost.len() > 1).then(|| self.ids.next("batch")));
        let mut entries = Vec::new();
        for tab in lost {
            let at = self.end_of_pins(&tab.window_id, &tab.profile_id);
            let mut entry = self.closed_entry_at(tab, batch.as_deref(), false, at, Some(at));
            entry.tab.pin = None;
            entry.tab.pinned_url = None;
            entry.tab.pinned_favicon = None;
            if !joins_batch {
                entry.group = None;
                entry.parents.clear();
            }
            entries.push(entry);
        }
        let closed = self.closed_mut();
        let asked = closed.tabs.split_off(first);
        closed.push_tabs(entries.into_iter().rev().chain(asked));
    }
}
