use std::collections::{HashMap, HashSet};

use crate::duplicate_tabs::{PageKey, same_page_key};
use crate::groups::pinned_group_members;
use crate::model::Millis;
use crate::state::BrowserState;
use crate::tab_share::{family_key, shares_tabs};
use crate::tab_use::KeptOpen;
use crate::tabs::Tab;
use crate::windows::WindowKind;
use crate::{ProfileId, TabId, WindowId};

pub const RECHECK_MS: Millis = 30 * 60 * 1000;
pub const RETRY_FLOOR_MS: Millis = 1000;
pub const MAX_CLEANED: usize = crate::closed::MAX_CLEANED;
const HIDDEN_REPLACES_CLEANED_AFTER_MS: Millis = 24 * 60 * 60 * 1000;

mod deselected;
mod times;

pub use deselected::Deselected;

pub fn active_tab_in(
    s: &BrowserState,
    window: &WindowId,
    profile: Option<&ProfileId>,
) -> Option<TabId> {
    let w = s.windows.get(window)?;
    let id = w.active_tab_ids.get(profile.unwrap_or(&w.profile_id))?;
    s.tabs
        .get(id)
        .is_some_and(|t| t.window_id == *window)
        .then(|| id.clone())
}

pub fn deselected_tabs(s: &BrowserState, prev: &BrowserState) -> Vec<TabId> {
    let mut left = Vec::new();
    for (id, w) in s.windows.iter() {
        if prev
            .windows
            .get(id)
            .is_some_and(|was| std::sync::Arc::ptr_eq(was, w))
        {
            continue;
        }
        let was = active_tab_in(prev, id, None);
        if let Some(was) = was
            && Some(&was) != active_tab_in(s, id, None).as_ref()
        {
            left.push(was);
        }
    }
    left
}

pub fn settle(next: &mut BrowserState, prev: &BrowserState, now: Millis) -> bool {
    settle_changes(next, prev, now)
}

pub(crate) fn settle_changes(next: &mut BrowserState, prev: &BrowserState, now: Millis) -> bool {
    if std::sync::Arc::ptr_eq(&next.windows, &prev.windows) {
        return false;
    }
    let left = deselected_tabs(next, prev);
    if !left.is_empty() {
        let mut deselected = (*next.deselected).clone();
        deselected.note(next, &left, now);
        next.deselected = std::sync::Arc::new(deselected);
    }
    let gone = next
        .closed
        .private_cleaned
        .keys()
        .any(|window| !next.windows.contains_key(window));
    if gone {
        let windows = std::sync::Arc::clone(&next.windows);
        std::sync::Arc::make_mut(&mut next.closed)
            .private_cleaned
            .retain(|window, _| windows.contains_key(window));
    }
    gone
}

fn regular(s: &BrowserState, window: &WindowId) -> bool {
    s.windows
        .get(window)
        .is_some_and(|w| w.kind == WindowKind::Main)
}

fn shared_latest(s: &BrowserState, at: impl Fn(&Tab) -> Millis) -> Option<HashMap<String, Millis>> {
    if !shares_tabs(s) {
        return None;
    }
    let pinned_members = pinned_group_members(&s.groups);
    let in_split: HashSet<TabId> = s.splits.values().flat_map(|v| v.tab_ids()).collect();
    let member = |t: &Tab| {
        t.pin.is_none()
            && !t.url.is_empty()
            && t.live_item.is_none()
            && !t.live.peek
            && !pinned_members.contains(&t.id)
            && !in_split.contains(&t.id)
    };
    let mut out = HashMap::new();
    for t in s.tabs.values() {
        if !regular(s, &t.window_id) || !member(t) {
            continue;
        }
        let latest = out.entry(family_key(t)).or_insert(0);
        *latest = (*latest).max(at(t));
    }
    Some(out)
}

struct LastUse<'a> {
    used: Option<HashMap<String, Millis>>,
    restored: Option<HashMap<String, Millis>>,
    deselected: &'a Deselected,
}

impl LastUse<'_> {
    fn of(s: &BrowserState) -> LastUse<'_> {
        LastUse {
            used: shared_latest(s, |t| t.last_active_at),
            restored: shared_latest(s, |t| t.restored_at.unwrap_or(0)),
            deselected: &s.deselected,
        }
    }

    fn used(&self, t: &Tab) -> Millis {
        self.used
            .as_ref()
            .and_then(|m| m.get(&family_key(t)).copied())
            .unwrap_or(t.last_active_at)
    }

    fn restored(&self, t: &Tab) -> Millis {
        self.restored
            .as_ref()
            .and_then(|m| m.get(&family_key(t)).copied())
            .unwrap_or_else(|| t.restored_at.unwrap_or(0))
    }

    fn recency(&self, t: &Tab) -> Millis {
        self.used(t).max(self.restored(t))
    }

    fn last_used(&self, t: &Tab) -> Millis {
        self.used(t)
            .max(self.deselected.of(t.id.as_str()))
            .max(self.deselected.of(&family_key(t)))
            .max(self.restored(t))
    }
}

fn protected_families(s: &BrowserState) -> HashSet<String> {
    let showing: HashSet<&ProfileId> = s.windows.values().map(|w| &w.profile_id).collect();
    let mut out = HashSet::new();
    for w in s.windows.values() {
        for (profile, id) in &w.active_tab_ids {
            if *profile != w.profile_id && showing.contains(profile) {
                continue;
            }
            if let Some(t) = s.tabs.get(id).filter(|t| t.window_id == w.id) {
                out.insert(family_key(t));
            }
        }
    }
    out
}

struct Inactivity<'a> {
    last: LastUse<'a>,
    active: Option<TabId>,
    grouped: HashSet<TabId>,
    in_split: HashSet<TabId>,
    kept: HashSet<String>,
    open: KeptOpen<'a>,
}

impl<'a> Inactivity<'a> {
    fn of(s: &'a BrowserState, window: &WindowId, profile: Option<&ProfileId>) -> Inactivity<'a> {
        Inactivity {
            last: LastUse::of(s),
            active: active_tab_in(s, window, profile),
            grouped: s
                .groups
                .values()
                .flat_map(|g| g.tab_ids.iter().cloned())
                .collect(),
            in_split: s.splits.values().flat_map(|v| v.tab_ids()).collect(),
            kept: protected_families(s),
            open: KeptOpen::of(s),
        }
    }

    fn keep(&self, s: &BrowserState, t: &Tab) -> bool {
        Some(&t.id) == self.active.as_ref()
            || self.kept.contains(&family_key(t))
            || s.in_pinned_container(t.id.as_str())
            || self.open.keeps(&t.id)
    }

    fn expires(&self, s: &BrowserState, t: &Tab) -> bool {
        !self.keep(s, t) && !self.grouped.contains(&t.id) && !self.in_split.contains(&t.id)
    }
}

fn swept_view(s: &BrowserState, window: &WindowId, profile: Option<&ProfileId>) -> Vec<TabId> {
    let view: Vec<TabId> = s
        .view_tabs(window.as_str(), profile)
        .into_iter()
        .map(|t| t.id.clone())
        .collect();
    let shown = s.windows.get(window).map(|w| &w.profile_id);
    if profile.is_none() || profile == shown {
        return view;
    }
    let on_screen: HashSet<String> = s
        .windows
        .values()
        .flat_map(|w| s.view_tabs(w.id.as_str(), None))
        .map(|t| family_key(t))
        .collect();
    view.into_iter()
        .filter(|id| {
            s.tabs
                .get(id)
                .is_some_and(|t| !on_screen.contains(&family_key(t)))
        })
        .collect()
}

pub fn candidates(
    s: &BrowserState,
    window: &WindowId,
    inactive_for: Millis,
    now: Millis,
    profile: Option<&ProfileId>,
) -> Vec<TabId> {
    candidates_with(s, window, inactive_for, now, profile, true)
}

fn candidates_with(
    s: &BrowserState,
    window: &WindowId,
    inactive_for: Millis,
    now: Millis,
    profile: Option<&ProfileId>,
    include_duplicates: bool,
) -> Vec<TabId> {
    let view = swept_view(s, window, profile);
    let why = Inactivity::of(s, window, profile);
    let tabs: Vec<&Tab> = view
        .iter()
        .filter_map(|id| s.tabs.get(id).map(|t| t.as_ref()))
        .collect();
    let mut out: HashSet<TabId> = HashSet::new();
    if include_duplicates {
        let mut by_page: HashMap<PageKey<'_>, Vec<&Tab>> = HashMap::new();
        for t in &tabs {
            if t.url.is_empty() {
                continue;
            }
            by_page.entry(same_page_key(&t.url)).or_default().push(t);
        }
        for same in by_page.values() {
            if same.len() < 2 {
                continue;
            }
            let keeper = same
                .iter()
                .find(|t| t.pin.is_some())
                .or_else(|| same.iter().find(|t| Some(&t.id) == why.active.as_ref()))
                .or_else(|| {
                    let mut newest: Option<&&Tab> = None;
                    for t in same {
                        if newest.is_none_or(|n| why.last.recency(t) > why.last.recency(n)) {
                            newest = Some(t);
                        }
                    }
                    newest
                })
                .map(|t| t.id.clone());
            for t in same {
                if Some(&t.id) != keeper.as_ref()
                    && !why.keep(s, t)
                    && !why.in_split.contains(&t.id)
                {
                    out.insert(t.id.clone());
                }
            }
        }
    }
    for t in &tabs {
        if why.expires(s, t) && now - why.last.last_used(t) >= inactive_for {
            out.insert(t.id.clone());
        }
    }
    view.into_iter().filter(|id| out.contains(id)).collect()
}

pub fn hidden_profile_ids_in(s: &BrowserState, window: &WindowId) -> Vec<ProfileId> {
    let Some(w) = s.windows.get(window) else {
        return Vec::new();
    };
    let mut out: Vec<ProfileId> = Vec::new();
    for id in &w.tab_ids {
        if let Some(t) = s.tabs.get(id)
            && t.profile_id != w.profile_id
            && !out.contains(&t.profile_id)
        {
            out.push(t.profile_id.clone());
        }
    }
    out
}

fn hidden_cleaned_room(s: &BrowserState, window: &WindowId, now: Millis) -> usize {
    let list = s.cleaned_tabs_for(window.as_str());
    let young = list
        .iter()
        .position(|c| now - c.closed_at < HIDDEN_REPLACES_CLEANED_AFTER_MS)
        .unwrap_or(list.len());
    (MAX_CLEANED + young).saturating_sub(list.len())
}

fn hidden_candidates(
    s: &BrowserState,
    window: &WindowId,
    inactive_for: Millis,
    now: Millis,
) -> Vec<TabId> {
    let last = LastUse::of(s);
    let mut ids: Vec<TabId> = hidden_profile_ids_in(s, window)
        .iter()
        .flat_map(|profile| candidates_with(s, window, inactive_for, now, Some(profile), false))
        .collect();
    ids.sort_by_key(|id| s.tabs.get(id).map_or(0, |t| last.last_used(t)));
    ids
}

fn fill_room(
    oldest_first: Vec<TabId>,
    room: usize,
    safe_to_close: &dyn Fn(Vec<TabId>) -> Vec<TabId>,
) -> Vec<TabId> {
    let mut waiting = oldest_first.into_iter();
    let mut closing = Vec::new();
    while closing.len() < room {
        let next: Vec<TabId> = waiting.by_ref().take(room - closing.len()).collect();
        if next.is_empty() {
            break;
        }
        closing.extend(safe_to_close(next));
    }
    closing
}

pub fn hidden_sweep(
    s: &BrowserState,
    inactive_for: Millis,
    now: Millis,
    safe_to_close: &dyn Fn(Vec<TabId>) -> Vec<TabId>,
) -> Vec<(WindowId, Vec<TabId>)> {
    let last = LastUse::of(s);
    let mut queue: Vec<(&WindowId, &Tab)> = s
        .window_order
        .iter()
        .flat_map(|window| {
            hidden_candidates(s, window, inactive_for, now)
                .into_iter()
                .filter_map(move |id| s.tabs.get(&id).map(|t| (window, t.as_ref())))
        })
        .collect();
    queue.sort_by_key(|(_, t)| last.last_used(t));
    let mut seen: HashSet<String> = HashSet::new();
    let mut lists: Vec<(Option<&WindowId>, usize, Vec<TabId>)> = Vec::new();
    for (window, tab) in queue {
        if !seen.insert(family_key(tab)) {
            continue;
        }
        let private = s
            .windows
            .get(window)
            .is_some_and(|w| w.kind == WindowKind::Incognito)
            .then_some(window);
        match lists.iter_mut().find(|(owner, _, _)| *owner == private) {
            Some((_, _, tabs)) => tabs.push(tab.id.clone()),
            None => lists.push((
                private,
                hidden_cleaned_room(s, window, now),
                vec![tab.id.clone()],
            )),
        }
    }
    let mut closing: Vec<(WindowId, Vec<TabId>)> = Vec::new();
    for (_, room, oldest_first) in lists {
        for id in fill_room(oldest_first, room, safe_to_close) {
            let Some(tab) = s.tabs.get(&id) else {
                continue;
            };
            match closing.iter_mut().find(|(w, _)| *w == tab.window_id) {
                Some((_, tabs)) => tabs.push(id),
                None => closing.push((tab.window_id.clone(), vec![id])),
            }
        }
    }
    closing
}

pub fn next_clean_up_at(
    s: &BrowserState,
    window: &WindowId,
    inactive_for: Millis,
    profile: Option<&ProfileId>,
    after: Option<Millis>,
) -> Option<Millis> {
    let why = Inactivity::of(s, window, profile);
    swept_view(s, window, profile)
        .iter()
        .filter_map(|id| s.tabs.get(id))
        .filter(|t| why.expires(s, t))
        .map(|t| why.last.last_used(t) + inactive_for)
        .filter(|at| after.is_none_or(|after| *at > after))
        .min()
}

pub fn inactive_for(s: &BrowserState) -> Option<Millis> {
    s.settings
        .clean_up_inactive_tabs_after_minutes
        .map(|minutes| (minutes * 60_000.0) as Millis)
}

pub fn next_auto_clean_up_at(
    s: &BrowserState,
    now: Millis,
    swept_at: Option<Millis>,
) -> Option<Millis> {
    let after = inactive_for(s)?;
    let mut next = now + after.min(RECHECK_MS);
    for window in s.window_order.iter() {
        let hidden = hidden_profile_ids_in(s, window);
        for profile in std::iter::once(None).chain(hidden.iter().map(Some)) {
            if let Some(at) = next_clean_up_at(s, window, after, profile, swept_at) {
                next = next.min(at);
            }
        }
    }
    Some(next)
}

pub fn timer_delay(at: Millis, now: Millis, swept: bool) -> Millis {
    at.saturating_sub(now)
        .max(if swept { RETRY_FLOOR_MS } else { 0 })
}

pub fn window_sweep(
    s: &BrowserState,
    window: &WindowId,
    inactive_for: Millis,
    now: Millis,
) -> Vec<TabId> {
    candidates_with(s, window, inactive_for, now, None, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{Action, NewTab};
    use crate::clean_up::clean_up_candidates;
    use crate::ids::IdGen;
    use crate::store::BrowserStore;

    const HOUR: Millis = 60 * 60 * 1000;
    const T0: Millis = 1_700_000_000_000;

    fn window_with(
        store: &BrowserStore,
        kind: WindowKind,
        urls: &[&str],
    ) -> (WindowId, Vec<TabId>) {
        let before: HashSet<WindowId> = store.read(|s| s.windows.keys().cloned().collect());
        store
            .dispatch_at(
                Action::OpenWindow {
                    kind,
                    profile: None,
                    url: None,
                    frame: None,
                },
                T0,
            )
            .expect("window");
        let window = store
            .read(|s| s.windows.keys().find(|w| !before.contains(*w)).cloned())
            .expect("a new window");
        let mut tabs = Vec::new();
        for url in urls {
            let had: HashSet<TabId> = store.read(|s| s.tabs.keys().cloned().collect());
            store
                .dispatch_at(
                    Action::NewTab {
                        window: window.clone(),
                        tab: NewTab {
                            url: Some((*url).to_owned()),
                            ..NewTab::default()
                        },
                    },
                    T0,
                )
                .expect("tab");
            tabs.extend(store.read(|s| {
                s.tabs
                    .keys()
                    .filter(|id| !had.contains(*id))
                    .cloned()
                    .collect::<Vec<_>>()
            }));
        }
        (window, tabs)
    }

    #[test]
    fn timer_delay_saturates_before_applying_the_retry_floor() {
        assert_eq!(timer_delay(i64::MIN, 2, true), RETRY_FLOOR_MS);
        assert_eq!(timer_delay(i64::MIN, 2, false), 0);
        assert_eq!(timer_delay(i64::MAX, -1, false), i64::MAX);
    }

    #[test]
    fn manual_clean_up_counts_a_tab_as_used_until_you_leave_it() {
        let store = BrowserStore::in_memory(BrowserState::default(), IdGen::with_launch("leave"));
        let (window, tabs) = window_with(
            &store,
            WindowKind::Main,
            &["https://a.test/", "https://b.test/", "https://c.test/"],
        );
        let [a, b, c] = [&tabs[0], &tabs[1], &tabs[2]];
        store
            .dispatch_at(Action::ActivateTab { tab: a.clone() }, T0)
            .expect("on a");
        store
            .dispatch_at(Action::ActivateTab { tab: b.clone() }, T0 + 3 * HOUR)
            .expect("left a for b");
        let due = store.read(|s| clean_up_candidates(s, window.as_str(), 2 * HOUR, T0 + 4 * HOUR));
        assert!(
            !due.contains(a),
            "a was left an hour ago, so it is not two hours stale"
        );
        assert!(!due.contains(b), "b is the active tab");
        assert!(
            due.contains(c),
            "c was opened four hours ago and never used"
        );
        assert_eq!(
            store.read(|s| next_clean_up_at(s, &window, 2 * HOUR, None, None)),
            Some(T0 + 2 * HOUR),
            "c is due first"
        );
    }

    #[test]
    fn a_private_window_keeps_its_own_recently_cleaned_list_until_it_closes() {
        let store = BrowserStore::in_memory(BrowserState::default(), IdGen::with_launch("private"));
        let (main, _) = window_with(
            &store,
            WindowKind::Main,
            &["https://a.test/", "https://b.test/"],
        );
        let (private, _) = window_with(
            &store,
            WindowKind::Incognito,
            &["https://secret.test/", "https://other.test/"],
        );
        let in_window = |window: &WindowId| store.read(|s| s.windows[window].tab_ids.clone());
        let (main_tabs, private_tabs) = (in_window(&main), in_window(&private));
        let stale = |window: &WindowId| {
            store.read(|s| clean_up_candidates(s, window.as_str(), HOUR, T0 + 10 * HOUR))
        };
        let from_private = stale(&private);
        assert!(!from_private.is_empty());
        assert!(from_private.iter().all(|id| private_tabs.contains(id)));
        store
            .dispatch_at(
                Action::CleanUpTabs {
                    tabs: from_private.clone(),
                },
                T0 + 10 * HOUR,
            )
            .expect("clean up");
        let from_main = stale(&main);
        assert!(from_main.iter().all(|id| main_tabs.contains(id)));
        store
            .dispatch_at(
                Action::CleanUpTabs {
                    tabs: from_main.clone(),
                },
                T0 + 10 * HOUR,
            )
            .expect("clean up");
        let state = store.snapshot();
        assert_eq!(
            state.cleaned_tabs_for(private.as_str()).len(),
            from_private.len()
        );
        assert_eq!(state.cleaned_tabs_for(main.as_str()).len(), from_main.len());
        assert!(
            state
                .closed
                .cleaned_tabs
                .iter()
                .all(|c| !c.tab.profile_id.is_incognito()),
            "private tabs never reach the shared list"
        );

        let entry = state.cleaned_tabs_for(private.as_str())[0].id.clone();
        store
            .dispatch_at(
                Action::RestoreClosed {
                    id: entry,
                    window: Some(main.clone()),
                },
                T0 + 11 * HOUR,
            )
            .expect("restore");
        let restored = store.snapshot();
        assert_eq!(
            restored.cleaned_tabs_for(private.as_str()).len(),
            from_private.len() - 1
        );
        assert!(
            restored.windows[&main].tab_ids.iter().all(|id| {
                restored
                    .tabs
                    .get(id)
                    .is_none_or(|t| !t.profile_id.is_incognito())
            }),
            "a private tab comes back in its own window, never the main one"
        );

        store
            .dispatch_at(Action::CloseWindow { window: private }, T0 + 12 * HOUR)
            .expect("close");
        let closed = store.snapshot();
        assert!(
            closed.closed.private_cleaned.is_empty(),
            "the list goes with its window"
        );
        assert_eq!(
            closed.cleaned_tabs_for(main.as_str()).len(),
            from_main.len()
        );
    }

    #[test]
    fn manual_clean_up_keeps_distinct_query_slashes() {
        let store = BrowserStore::in_memory(BrowserState::default(), IdGen::with_launch("queries"));
        let (window, tabs) = window_with(
            &store,
            WindowKind::Main,
            &[
                "https://app.test/x?q=/",
                "https://app.test/x?q=",
                "https://app.test/#/search?q=/",
                "https://app.test/#/search?q=",
                "https://app.test/x/?q=1",
                "https://app.test/x?q=1",
            ],
        );
        let manual = store.read(|s| clean_up_candidates(s, window.as_str(), 24 * HOUR, T0 + HOUR));
        assert_eq!(manual, vec![tabs[4].clone()]);
    }

    #[test]
    fn auto_clean_up_does_not_close_recent_duplicate_or_hash_route_tabs() {
        let store = BrowserStore::in_memory(BrowserState::default(), IdGen::with_launch("recent"));
        let (window, tabs) = window_with(
            &store,
            WindowKind::Main,
            &[
                "https://app.test/#/inbox",
                "https://app.test/#/settings",
                "https://app.test/doc",
                "https://app.test/doc/#",
            ],
        );
        let thirty_days = 30 * 24 * HOUR;
        let half_hour_later = T0 + 30 * 60 * 1000;
        let sweep = store.read(|s| window_sweep(s, &window, thirty_days, half_hour_later));
        assert!(
            sweep.is_empty(),
            "recent duplicate and hash-route tabs must not auto-close before the inactivity window"
        );

        let manual =
            store.read(|s| clean_up_candidates(s, window.as_str(), thirty_days, half_hour_later));
        assert!(!manual.contains(&tabs[0]));
        assert!(!manual.contains(&tabs[1]));
        assert!(manual.contains(&tabs[2]));

        let after_thirty_days = T0 + thirty_days + HOUR;
        let expired = store.read(|s| window_sweep(s, &window, thirty_days, after_thirty_days));
        assert!(expired.contains(&tabs[0]));
        assert!(expired.contains(&tabs[1]));
        assert!(expired.contains(&tabs[2]));
        assert!(!expired.contains(&tabs[3]));
    }

    #[test]
    fn family_keys_that_encode_alike_still_share_a_deselection() {
        let mut s = BrowserState::default();
        let mut first = Tab::new(
            TabId::new("t1"),
            WindowId::new("w"),
            ProfileId::new("a\u{1}b"),
            "https://x.example/",
            0,
        );
        first.pin_key = Some("c".into());
        let mut second = Tab::new(
            TabId::new("t2"),
            WindowId::new("w"),
            ProfileId::new("a"),
            "https://y.example/",
            0,
        );
        second.pin_key = Some("b\u{1}c".into());
        let tabs = std::sync::Arc::make_mut(&mut s.tabs);
        tabs.insert(first.id.clone(), std::sync::Arc::new(first));
        tabs.insert(second.id.clone(), std::sync::Arc::new(second));
        let mut deselected = Deselected::default();
        deselected.note(&s, &[TabId::new("t2")], 5);
        assert_eq!(deselected.of("t1"), 5, "both tabs share the encoded family");
        std::sync::Arc::make_mut(&mut s.tabs).shift_remove("t2");
        deselected.note(&s, &[], 9);
        assert_eq!(
            deselected.of("a\u{1}b\u{1}c"),
            5,
            "the family stays while t1 holds it"
        );
    }

    fn ids(range: std::ops::Range<usize>) -> Vec<TabId> {
        range.map(|n| TabId::new(format!("t{n}"))).collect()
    }

    #[test]
    fn kept_tabs_take_no_place_whatever_is_kept_and_however_much_room_there_is() {
        use std::cell::RefCell;

        const TABS: usize = 9;
        let tabs = ids(0..TABS);
        for room in 0..=TABS + 1 {
            for kept in 0u32..1 << TABS {
                let keeps =
                    |id: &TabId| kept >> tabs.iter().position(|t| t == id).unwrap() & 1 == 1;
                let asked = RefCell::new(Vec::new());
                let closed = fill_room(tabs.clone(), room, &|next| {
                    assert!(!next.is_empty());
                    asked.borrow_mut().extend(next.clone());
                    next.into_iter().filter(|id| !keeps(id)).collect()
                });
                let ordinary: Vec<TabId> = tabs.iter().filter(|t| !keeps(t)).cloned().collect();
                let expected = &ordinary[..room.min(ordinary.len())];
                assert_eq!(closed, expected, "room {room}, kept {kept:b}");
                let asked = asked.into_inner();
                assert_eq!(asked, tabs[..asked.len()], "each once, oldest first");
                assert!(
                    asked.iter().filter(|t| !keeps(t)).count() <= room,
                    "a tab with no place left isn't asked about: room {room}, kept {kept:b}"
                );
            }
        }
    }

    fn hidden_world(room: usize, shared: bool) -> (BrowserState, Vec<String>) {
        use crate::settings::SettingsPatch;

        let store = BrowserStore::in_memory(BrowserState::default(), IdGen::with_launch("room"));
        let (first, _) = window_with(&store, WindowKind::Main, &["https://front.test/"]);
        let (second, _) = window_with(&store, WindowKind::Main, &["https://other-front.test/"]);
        let act = |action, at| store.dispatch_at(action, at).expect("runs");
        act(
            Action::UpdateSettings {
                patch: SettingsPatch::new().set("shareTabsAcrossWindows", shared),
                from_sync: false,
            },
            T0,
        );
        let open = |window: &WindowId, url: String, at| {
            act(
                Action::NewTab {
                    window: window.clone(),
                    tab: NewTab {
                        url: Some(url),
                        background: true,
                        ..NewTab::default()
                    },
                },
                at,
            );
        };
        let recent = MAX_CLEANED - room;
        for n in 0..recent {
            open(&first, format!("https://recent-{n}.test/"), T0);
        }
        let tabs = store.read(|s| {
            s.tabs
                .values()
                .filter(|t| t.window_id == first && t.url.starts_with("https://recent-"))
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        });
        act(Action::CleanUpTabs { tabs }, T0 + 9 * HOUR);
        let urls: Vec<String> = (0..6).map(|n| format!("https://old-{n}.test/")).collect();
        for (n, url) in urls.iter().enumerate() {
            let window = if n % 2 == 0 { &first } else { &second };
            open(window, url.clone(), T0 + n as Millis);
        }
        act(
            Action::CreateProfileAs {
                id: ProfileId::new("work"),
                name: "Work".into(),
                color: None,
                icon: None,
            },
            T0 + 10,
        );
        for window in [&first, &second] {
            act(
                Action::SwitchProfile {
                    window: window.clone(),
                    profile: ProfileId::new("work"),
                },
                T0 + 11,
            );
        }
        let state = store.read(BrowserState::clone);
        assert_eq!(state.closed.cleaned_tabs.len(), recent);
        (state, urls)
    }

    #[test]
    fn a_hidden_profiles_ordinary_tabs_go_as_if_the_kept_ones_were_not_there() {
        let now = T0 + 10 * HOUR;
        for shared in [false, true] {
            for room in 0..=4 {
                let (state, urls) = hidden_world(room, shared);
                for kept in 0u32..1 << urls.len() {
                    let keeps = |url: &str| {
                        urls.iter()
                            .position(|u| u == url)
                            .is_none_or(|n| kept >> n & 1 == 1)
                    };
                    let safe = |tabs: Vec<TabId>| -> Vec<TabId> {
                        tabs.into_iter()
                            .filter(|id| !keeps(&state.tabs[id].url))
                            .collect()
                    };
                    let swept = hidden_sweep(&state, HOUR, now, &safe);
                    let store = BrowserStore::in_memory(state.clone(), IdGen::with_launch("sweep"));
                    for (window, tabs) in swept {
                        assert!(tabs.iter().all(|id| state.tabs[id].window_id == window));
                        store
                            .dispatch_at(Action::CleanUpTabs { tabs }, now)
                            .expect("clean up");
                    }
                    let after = store.snapshot();
                    let gone: Vec<&String> = urls
                        .iter()
                        .filter(|url| !after.tabs.values().any(|t| t.url == **url))
                        .collect();
                    let expected: Vec<&String> =
                        urls.iter().filter(|url| !keeps(url)).take(room).collect();
                    let case = format!("shared {shared}, room {room}, kept {kept:b}");
                    assert_eq!(gone, expected, "{case}");
                    let recent = after
                        .closed
                        .cleaned_tabs
                        .iter()
                        .filter(|c| c.tab.url.starts_with("https://recent-"))
                        .count();
                    assert_eq!(recent, MAX_CLEANED - room, "no recent entry goes: {case}");
                }
            }
        }
    }

    #[test]
    fn a_private_windows_hidden_tabs_use_the_room_of_its_own_list() {
        let now = T0 + 10 * HOUR;
        let (mut state, urls) = hidden_world(2, false);
        let private = state
            .tabs
            .values()
            .find(|t| t.url == urls[1])
            .map(|t| t.window_id.clone())
            .expect("the second window");
        let windows = std::sync::Arc::make_mut(&mut state.windows);
        std::sync::Arc::make_mut(&mut windows[&private]).kind = WindowKind::Incognito;
        for kept in 0u32..1 << urls.len() {
            let ordinary = |n: &usize| kept >> n & 1 == 0;
            let safe = |tabs: Vec<TabId>| -> Vec<TabId> {
                tabs.into_iter()
                    .filter(|id| {
                        let place = urls.iter().position(|u| *u == state.tabs[id].url);
                        place.as_ref().is_some_and(ordinary)
                    })
                    .collect()
            };
            let mut closing: Vec<usize> = hidden_sweep(&state, HOUR, now, &safe)
                .into_iter()
                .flat_map(|(_, tabs)| tabs)
                .filter_map(|id| urls.iter().position(|u| *u == state.tabs[&id].url))
                .collect();
            closing.sort_unstable();
            let mut expected: Vec<usize> = [0, 2, 4].into_iter().filter(ordinary).take(2).collect();
            expected.extend([1, 3, 5].into_iter().filter(ordinary));
            expected.sort_unstable();
            assert_eq!(closing, expected, "kept {kept:b}");
        }
    }
}
