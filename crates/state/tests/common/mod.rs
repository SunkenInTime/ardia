#![allow(dead_code)]

use state::actions::{Action, ActionError, NewTab, Outcome, PageUpdate, same_address};
use state::ids::{IdGen, ProfileId, TabId, WindowId};
use state::model::{Millis, PageKind, TabPin};
use state::persistence::session::{LoadOptions, SessionData, session_from_doc};
use state::pin_share::holder_of;
use state::settings::SettingsPatch;
use state::state::BrowserState;
use state::tab_use;
use state::tabs::{Tab, is_blank_address, is_new_tab_url};
use state::windows::WindowKind;
use std::collections::{HashMap, HashSet};

pub const T0: Millis = 1_795_624_452_665;

pub struct World {
    pub state: BrowserState,
    pub ids: IdGen,
    pub now: Millis,
}

impl World {
    pub fn new() -> World {
        Self::from_state(BrowserState::from_session(
            SessionData::fresh(LoadOptions::default()),
            T0,
        ))
    }

    pub fn from_state(state: BrowserState) -> World {
        World {
            state,
            ids: IdGen::with_launch("test"),
            now: T0,
        }
    }

    pub fn try_act(&mut self, action: Action) -> Result<Outcome, ActionError> {
        self.now += 1_000;
        self.state.apply(action, self.now, &self.ids)
    }

    pub fn act(&mut self, action: Action) -> Outcome {
        let shown = format!("{action:?}");
        self.try_act(action)
            .unwrap_or_else(|e| panic!("{shown} failed: {e}"))
    }

    pub fn open(&mut self) -> WindowId {
        self.act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .window
        .expect("a window")
    }

    pub fn open_tab(&mut self, window: &WindowId, url: &str) -> TabId {
        self.act(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: Some(url.into()),
                ..NewTab::default()
            },
        })
        .tab
        .expect("a tab")
    }

    pub fn open_child(
        &mut self,
        window: &WindowId,
        opener: &TabId,
        url: &str,
        background: bool,
    ) -> TabId {
        let tab = NewTab {
            url: Some(url.into()),
            opener: Some(opener.clone()),
            background,
            ..NewTab::default()
        };
        self.act(Action::NewTab {
            window: window.clone(),
            tab,
        })
        .tab
        .expect("a tab")
    }

    pub fn report_url(&mut self, tab: &TabId, url: &str) {
        self.act(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                url: Some(url.into()),
                ..PageUpdate::default()
            },
        });
    }

    pub fn urls(&self, window: &WindowId) -> Vec<String> {
        self.state
            .view_tabs(window.as_str(), None)
            .iter()
            .map(|t| t.url.clone())
            .collect()
    }

    pub fn order(&self, window: &WindowId) -> Vec<TabId> {
        self.state.windows[window].tab_ids.clone()
    }

    pub fn active(&self, window: &WindowId) -> TabId {
        self.state
            .active_tab(window.as_str())
            .map(|t| t.id.clone())
            .expect("an active tab")
    }

    pub fn active_url(&self, window: &WindowId) -> String {
        self.state
            .active_tab(window.as_str())
            .map(|t| t.url.clone())
            .expect("an active tab")
    }

    pub fn default_profile(&self) -> ProfileId {
        self.state.profile_order[0].clone()
    }

    pub fn create_profile(&mut self, name: &str) -> ProfileId {
        self.act(Action::CreateProfile {
            name: name.into(),
            color: None,
            icon: None,
        })
        .profile
        .expect("a profile")
    }

    pub fn set_pin(&mut self, tab: &TabId, pin: Option<TabPin>) -> Outcome {
        self.act(Action::SetPin {
            tab: tab.clone(),
            pin,
        })
    }

    pub fn set_setting(&mut self, key: &str, value: impl serde::Serialize) -> Outcome {
        self.act(Action::UpdateSettings {
            patch: SettingsPatch::new().set(key, value),
            from_sync: false,
        })
    }

    pub fn tab_in(&mut self, window: &WindowId, profile: &ProfileId, url: &str) -> TabId {
        self.act(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: Some(url.into()),
                profile: Some(profile.clone()),
                background: true,
                ..NewTab::default()
            },
        })
        .tab
        .expect("a tab")
    }

    pub fn close(&mut self, tabs: &[&TabId]) -> Outcome {
        self.act(Action::CloseTabs {
            tabs: tabs.iter().map(|t| (*t).clone()).collect(),
            last_closes_window: false,
        })
    }
}

pub fn counted(counts: &[(&'static str, u64)], field: &str) -> u64 {
    counts
        .iter()
        .filter(|(name, _)| *name == field)
        .map(|(_, n)| n)
        .sum()
}

pub fn reloaded(state: &BrowserState, now: Millis) -> BrowserState {
    let doc = match state.to_session_value() {
        serde_json::Value::Object(doc) => doc,
        other => panic!("session is not an object: {other}"),
    };
    let (data, dropped) = session_from_doc(doc, LoadOptions::default());
    assert_eq!(dropped, 0, "a saved session dropped rows on reload");
    BrowserState::from_session(data, now)
}

fn forgets_on_purpose(action: &Action, tab: &Tab) -> bool {
    match action {
        Action::ForgetTabs { .. }
        | Action::CancelFreshTab { .. }
        | Action::RemoveEmptySplitPane { .. } => true,
        Action::DeleteProfile { profile } => {
            tab.profile_id == *profile || tab.profile_id.incognito_original() == *profile
        }
        _ => false,
    }
}

fn is_in_split(s: &BrowserState, tab: &Tab) -> bool {
    s.split_of(tab.id.as_str()).is_some()
}

fn other_copies<'a>(s: &'a BrowserState, tab: &'a Tab) -> impl Iterator<Item = &'a Tab> {
    let copies = s.tabs.values().map(|t| &**t);
    copies.filter(|t| {
        t.id != tab.id && t.profile_id == tab.profile_id && t.pin_key() == tab.pin_key()
    })
}

fn known_fault(before: &BrowserState, after: &BrowserState, tab: &Tab) -> Option<&'static str> {
    let shares_tabs = before.settings.share_tabs_across_windows;
    let window_closed = !after.windows.contains_key(tab.window_id.as_str());
    let stays_open = |t: &Tab| {
        let window = after.windows.get(&t.window_id);
        window.is_some_and(|w| w.kind == WindowKind::Main)
    };
    if !before.in_pinned_container(tab.id.as_str()) {
        let on_another_page = |t: &Tab| stays_open(t) && t.url != tab.url;
        let left_out = shares_tabs
            && window_closed
            && is_in_split(before, tab)
            && other_copies(before, tab).any(on_another_page);
        return left_out.then_some("#16043");
    }
    if window_closed {
        let pins_stay = before.tabs.values().any(|t| {
            stays_open(t)
                && t.profile_id == tab.profile_id
                && before.in_pinned_container(t.id.as_str())
        });
        return (!pins_stay).then_some("#15663");
    }
    None
}

fn blank_copy_left_the_pins(before: &BrowserState, action: &Action, tab: &Tab) -> bool {
    let Action::MoveGroup {
        group,
        pinned: false,
        ..
    } = action
    else {
        return false;
    };
    let moved = &before.groups[group].tab_ids;
    before.settings.share_tabs_across_windows
        && other_copies(before, tab).any(|t| is_blank_address(&t.url) && moved.contains(&t.id))
}

fn replaced_by_opening(action: &Action, was: &Tab) -> bool {
    match action {
        Action::SplitBeside { tab, .. } => *tab == was.id,
        Action::ActivateTab { .. }
        | Action::CycleTab { .. }
        | Action::SelectTabAt { .. }
        | Action::SwitchProfile { .. } => true,
        _ => false,
    }
}

fn reopened_in_place(before: &BrowserState, action: &Action, was: &Tab, now: &Tab) -> bool {
    matches!(
        action,
        Action::ReopenClosed { .. } | Action::RestoreClosed { .. }
    ) && before.closed.tabs.iter().any(|c| {
        c.pinned_tile
            && c.tab_id.as_ref() == Some(&was.id)
            && c.tab.profile_id == now.profile_id
            && c.tab.url == now.url
    })
}

fn known_replacement(
    before: &BrowserState,
    action: &Action,
    was: &Tab,
    now: &Tab,
) -> Option<&'static str> {
    if !before.in_pinned_container(was.id.as_str()) || was.page.has_page() {
        return None;
    }
    if is_blank_address(&now.url) && blank_copy_left_the_pins(before, action, was) {
        return Some("#16043");
    }
    if replaced_by_opening(action, was) || matches!(now.page.kind, PageKind::Frozen { .. }) {
        return None;
    }
    if reopened_in_place(before, action, was, now) {
        return Some("#15912");
    }
    None
}

fn asked_for(before: &BrowserState, action: &Action, was: &Tab, now: &Tab) -> bool {
    let named = match action {
        Action::Navigate { tab, .. } | Action::UpdatePage { tab, .. } => &before.tabs[tab],
        Action::RestoreLayout { layout, .. } => {
            return layout.tabs.iter().any(|t| {
                let same_tab = t.id.as_ref() == Some(&was.id);
                (same_tab || t.pin_key.as_deref() == Some(was.pin_key()))
                    && same_address(&t.url, &now.url)
            });
        }
        _ => return false,
    };
    let shared_list = !before.in_pinned_container(was.id.as_str());
    named.id == was.id || (shared_list && named.pin_key() == was.pin_key() && named.url == was.url)
}

fn listed_under_its_pin(after: &BrowserState, tab: &Tab) -> bool {
    let mut closed = after.closed.tabs.iter().chain(after.closed.all_cleaned());
    closed.any(|c| {
        let listed_id = c.tab_id.as_ref().map(TabId::as_str);
        let its_tab = c.tab_id.as_ref().and_then(|id| after.tabs.get(id));
        let opens_in_the_pin = c.pinned_tile
            && its_tab.is_some_and(|t| t.is_pinned() && t.profile_id == c.tab.profile_id);
        c.pin_key.as_deref().or(listed_id) == Some(tab.pin_key())
            && !opens_in_the_pin
            && c.tab.profile_id == tab.profile_id
            && c.tab.url == tab.url
    })
}

fn follows_its_shared_tab(before: &BrowserState, was: &Tab, now: &Tab) -> bool {
    let is_shared = |t: &Tab| !before.in_pinned_container(t.id.as_str()) && !is_in_split(before, t);
    before.settings.share_tabs_across_windows
        && !was.page.has_page()
        && is_shared(was)
        && other_copies(before, was).any(|t| {
            let same_page = t.container_id == was.container_id && t.url == now.url;
            is_shared(t) && t.page.has_page() && same_page
        })
}

fn replaced_pages(
    before: &BrowserState,
    action: &Action,
    after: &BrowserState,
    now: Millis,
) -> Vec<(TabId, Option<&'static str>)> {
    let kept = |tab: &Tab| {
        let same_page =
            |profile: &ProfileId, url: &str| *profile == tab.profile_id && *url == tab.url;
        let mut open = after.tabs.values();
        let mut closed = after.closed.tabs.iter().chain(after.closed.all_cleaned());
        let parked = after.persisted.parked_pins.get(&tab.profile_id);
        open.any(|t| same_page(&t.profile_id, &t.url))
            || closed.any(|c| c.closed_at == now && same_page(&c.tab.profile_id, &c.tab.url))
            || listed_under_its_pin(after, tab)
            || parked.is_some_and(|park| {
                let mut pins = park.tabs.iter();
                pins.any(|p| p.id == tab.pin_key() && p.snapshot.url == tab.url)
            })
    };
    let had_a_page = |tab: &Tab| {
        !is_blank_address(&tab.url)
            && !tab.live.peek
            && !is_new_tab_url(&tab.url)
            && !matches!(tab.page.kind, PageKind::Frozen { .. })
    };
    let leads_back = |was: &Tab, now: &Tab| {
        let mut homes = was.pinned_url.iter().chain(&now.pinned_url);
        !is_blank_address(&now.url) && homes.any(|home| same_address(home, &was.url))
    };
    let stayed = before.tabs.values().filter_map(|was| {
        let now = after.tabs.get(was.id.as_str())?;
        let replaced = !same_address(&was.url, &now.url) && !leads_back(was, now);
        (had_a_page(was) && replaced).then_some((was, now))
    });
    stayed
        .filter(|(was, now)| !asked_for(before, action, was, now) && !kept(was))
        .filter(|(was, now)| !follows_its_shared_tab(before, was, now))
        .map(|(was, now)| {
            let known = known_replacement(before, action, was, now);
            (was.id.clone(), known)
        })
        .collect()
}

pub fn lost_for_good(
    before: &BrowserState,
    action: &Action,
    after: &BrowserState,
    now: Millis,
) -> Vec<TabId> {
    lost_pages(before, action, after, now)
        .into_iter()
        .filter(|(_, known)| known.is_none())
        .map(|(id, _)| id)
        .collect()
}

pub fn lost_pages(
    before: &BrowserState,
    action: &Action,
    after: &BrowserState,
    now: Millis,
) -> Vec<(TabId, Option<&'static str>)> {
    let family = |tab: &Tab| (tab.profile_id.clone(), tab.pin_key().to_owned());
    let closed = &after.closed;
    let recorded = |tab: &Tab| {
        closed
            .tabs
            .iter()
            .chain(closed.all_cleaned())
            .any(|c| c.tab_id.as_ref() == Some(&tab.id) && c.tab.url == tab.url)
            || listed_under_its_pin(after, tab)
            || closed.windows.iter().any(|w| {
                w.closed_at == now
                    && w.tabs.iter().any(|t| {
                        t.snapshot.url == tab.url && t.snapshot.profile_id == tab.profile_id
                    })
            })
            || closed
                .groups
                .iter()
                .chain(&closed.deleted_groups)
                .filter_map(|g| Some(g.tab_ids.as_ref()?.iter().zip(&g.tabs)))
                .flatten()
                .any(|(id, page)| *id == tab.history_key().to_string() && page.url == tab.url)
            || after
                .persisted
                .parked_pins
                .get(&tab.profile_id)
                .is_some_and(|park| {
                    let mut pins = park.tabs.iter();
                    pins.any(|p| p.id == tab.pin_key() && p.snapshot.url == tab.url)
                })
    };
    let shown_in_new_window_profile = |tab: &Tab| {
        matches!(action, Action::SwitchProfile { .. })
            && after.tabs.values().any(|t| {
                t.window_id == tab.window_id
                    && t.url == tab.url
                    && !before.tabs.contains_key(t.id.as_str())
            })
    };
    let mut kept: HashMap<_, Vec<&Tab>> = HashMap::new();
    for tab in after.tabs.values() {
        kept.entry(family(tab)).or_default().push(tab);
    }
    for tab in before.tabs.values() {
        if let Some(now) = after.tabs.get(tab.id.as_str()) {
            kept.entry(family(tab)).or_default().push(now);
        } else if recorded(tab) {
            kept.entry(family(tab)).or_default().push(tab);
        }
    }
    let is_back_in_its_pin = |tab: &Tab| {
        let Some(split) = before.split_of(tab.id.as_str()) else {
            return false;
        };
        let Some(origin) = split.origins.get(&tab.id) else {
            return false;
        };
        let key = origin.pin_key.as_deref().unwrap_or(tab.id.as_str());
        after.tabs.values().any(|t| {
            (t.pin_key() == key || split.contains(t.id.as_str()))
                && t.profile_id == tab.profile_id
                && t.url == tab.url
                && after.in_pinned_container(t.id.as_str())
        })
    };
    let page_kept = |tab: &Tab| {
        let window_closed = !after.windows.contains_key(tab.window_id.as_str());
        let at_home = tab.pinned_url.as_ref() == Some(&tab.url);
        let leads_back = at_home && (window_closed || tab.last_active_at <= tab.created_at);
        let still_open = window_closed
            && before.in_pinned_container(tab.id.as_str())
            && after
                .tabs
                .values()
                .any(|t| t.profile_id == tab.profile_id && t.url == tab.url);
        let listed_with_it = window_closed
            && closed.tabs.iter().any(|c| {
                c.closed_at == now && c.tab.profile_id == tab.profile_id && c.tab.url == tab.url
            });
        still_open
            || listed_with_it
            || is_back_in_its_pin(tab)
            || kept.get(&family(tab)).is_some_and(|copies| {
                copies.iter().any(|copy| {
                    let same_home = at_home
                        && copy.pinned_url == tab.pinned_url
                        && after.in_pinned_container(copy.id.as_str());
                    copy.url == tab.url
                        || ((leads_back || same_home) && !is_blank_address(&copy.url))
                })
            })
    };
    before
        .tabs
        .values()
        .filter(|tab| !after.tabs.contains_key(tab.id.as_str()))
        .filter(|tab| !tab.url.is_empty() && !tab.live.peek)
        .filter(|tab| {
            !tab.profile_id.is_incognito() || after.windows.contains_key(tab.window_id.as_str())
        })
        .filter(|tab| !page_kept(tab))
        .filter(|tab| !forgets_on_purpose(action, tab) && !shown_in_new_window_profile(tab))
        .map(|tab| (tab.id.clone(), known_fault(before, after, tab)))
        .chain(replaced_pages(before, action, after, now))
        .collect()
}

pub fn pages_taken_from_the_front(before: &BrowserState, after: &BrowserState) -> Vec<TabId> {
    let Some(front) = before.focus_order.first() else {
        return Vec::new();
    };
    let mut taken = tab_use::shown_in(before, &before.windows[front]);
    taken.retain(|id| {
        let now = after.tabs.get(id.as_str());
        let now = now.filter(|now| now.window_id == *front);
        let Some(PageKind::Frozen { holder }) = now.map(|now| &now.page.kind) else {
            return false;
        };
        let went_to = after.tabs.get(holder.as_str()).map(|page| &page.window_id);
        before.tabs[id].page.has_page() && went_to != after.focus_order.first()
    });
    taken
}

fn check_keys(state: &BrowserState) {
    let members = state::groups::pinned_group_members(&state.groups);
    let shares_tabs = state.settings.share_tabs_across_windows;
    let tabs = state.tabs.values().map(|t| {
        let pinned = t.pin.is_some() || members.contains(&t.id);
        let home = t.pinned_url.clone().filter(|_| pinned);
        let key = ("tab", &t.profile_id, t.pin_key());
        (key, (pinned, &t.window_id, home))
    });
    let folders = state.groups.values().map(|g| {
        let key = ("group", &g.profile_id, g.pin_key());
        (key, (g.pinned, &g.window_id, Some(g.name.clone())))
    });
    let mut holders: HashMap<_, Vec<_>> = HashMap::new();
    for (key, holder) in tabs.chain(folders) {
        holders.entry(key).or_default().push(holder);
    }
    for (key, holders) in holders.into_iter().filter(|(_, h)| h.len() > 1) {
        let pinned = holders.iter().filter(|(pinned, ..)| *pinned).count();
        let windows: HashSet<_> = holders.iter().map(|(_, window, _)| window).collect();
        let homes: HashSet<_> = holders
            .iter()
            .filter_map(|(.., home)| home.as_ref())
            .collect();
        let one_pin = pinned == holders.len() && windows.len() == holders.len() && homes.len() < 2;
        let one_folder_each = key.0 != "group" || windows.len() == holders.len();
        assert!(
            one_pin || (shares_tabs && pinned == 0 && one_folder_each),
            "different entries share a key: {key:?}, {holders:?}"
        );
    }
}

pub fn check_invariants(state: &BrowserState) {
    check_keys(state);
    let mut placed: HashSet<&TabId> = HashSet::new();
    for (id, w) in state.windows.iter() {
        assert_eq!(&w.id, id);
        for t in &w.tab_ids {
            let tab = state
                .tabs
                .get(t)
                .unwrap_or_else(|| panic!("window {id} lists missing tab {t}"));
            assert_eq!(
                &tab.window_id, id,
                "tab {t} thinks it lives in {}",
                tab.window_id
            );
            assert!(placed.insert(t), "tab {t} is listed twice");
            assert!(!tab.live.peek, "peek tab {t} sits in the tab strip");
        }
        for (profile, active) in &w.active_tab_ids {
            let tab = state
                .tabs
                .get(active)
                .unwrap_or_else(|| panic!("window {id} activates missing tab {active}"));
            assert_eq!(
                &tab.profile_id, profile,
                "active tab {active} belongs to another profile"
            );
            assert_eq!(&tab.window_id, id);
        }
        if let Some(shown) = w.active_tab().and_then(|t| state.tabs.get(t)) {
            let empty = shown.page.kind == PageKind::Idle && !shown.url.is_empty();
            assert!(
                !empty || holder_of(state, &shown.id).is_none(),
                "window {id} shows an empty {} whose page is in another window",
                shown.id
            );
        }
        if w.kind.has_tabs() {
            assert!(!w.tab_ids.is_empty(), "window {id} has no tabs");
            assert!(
                state.active_tab(id.as_str()).is_some(),
                "window {id} shows no tab"
            );
        } else {
            assert!(w.tab_ids.is_empty(), "{:?} window {id} lists tabs", w.kind);
            assert!(w.chrome.peek.is_none(), "{:?} window {id} peeks", w.kind);
        }
        if w.kind == WindowKind::Incognito {
            assert!(w.profile_id.is_incognito());
            for t in &w.tab_ids {
                assert!(state.tabs[t].pin.is_none(), "incognito tab {t} is pinned");
            }
        }
        if w.kind == WindowKind::Main {
            for t in &w.tab_ids {
                assert!(
                    !state.tabs[t].profile_id.is_incognito(),
                    "incognito tab {t} sits in main window {id}"
                );
            }
        }
        let mut seen_regular = false;
        for t in &w.tab_ids {
            let pinned = state.in_pinned_container(t.as_str());
            if !pinned && state.tabs[t].profile_id == w.profile_id {
                seen_regular = true;
            }
            assert!(
                !(pinned && seen_regular && state.tabs[t].profile_id == w.profile_id),
                "pinned tab {t} sits below regular tabs in {id}"
            );
        }
        if let Some(peek) = &w.chrome.peek {
            assert!(
                state.tabs.get(&peek.tab_id).is_some_and(|t| t.live.peek),
                "window {id} peeks at a missing tab"
            );
            if let Some(source) = &peek.source_tab_id {
                assert!(
                    w.tab_ids.contains(source),
                    "window {id} peeks from a tab that isn't in it"
                );
            }
        }
    }
    for id in state.splits.values().flat_map(|split| split.tab_ids()) {
        let kind = &state.tabs[&id].page.kind;
        assert!(
            !matches!(kind, PageKind::Frozen { .. }),
            "split half {id} is a greyed copy"
        );
    }
    for (id, tab) in state.tabs.iter() {
        assert!(
            placed.contains(id) || tab.live.peek,
            "tab {id} is in no window"
        );
        assert!(state.windows.contains_key(&tab.window_id));
        assert!(
            state.profiles.contains_key(&tab.profile_id) || tab.profile_id.is_incognito(),
            "tab {id} has unknown profile {}",
            tab.profile_id
        );
    }
    let mut in_split: HashSet<TabId> = HashSet::new();
    for (id, split) in state.splits.iter() {
        let panes = split.tab_ids();
        assert!(
            (2..=4).contains(&panes.len()),
            "split {id} has {} panes",
            panes.len()
        );
        let mut slot_total = 0.0;
        for slot in &split.slots {
            let size = slot.size();
            assert!(
                size.is_finite() && size > 0.0,
                "split {id} has invalid slot size {size}"
            );
            slot_total += size;
            if let state::splits::SplitSlot::Stack { stack_sizes, .. } = slot {
                assert!(
                    stack_sizes.iter().all(|s| s.is_finite() && *s > 0.0),
                    "split {id} has invalid stack sizes {stack_sizes:?}"
                );
                let stack_sum: f64 = stack_sizes.iter().sum();
                assert!(
                    (stack_sum - 1.0).abs() <= 1e-4,
                    "split {id} stack sizes sum to {stack_sum}"
                );
            }
        }
        assert!(
            (slot_total - 1.0).abs() <= 1e-4,
            "split {id} slot sizes sum to {slot_total}"
        );
        let first = &state.tabs[&panes[0]];
        for p in &panes {
            let tab = state
                .tabs
                .get(p)
                .unwrap_or_else(|| panic!("split {id} holds missing tab {p}"));
            assert_eq!(tab.window_id, split.window_id);
            assert_eq!(tab.profile_id, first.profile_id);
            assert!(in_split.insert(p.clone()), "tab {p} is in two splits");
        }
        let order = &state.windows[&split.window_id].tab_ids;
        let members = state::groups::pinned_group_members(&state.groups);
        for rank in [1, 2] {
            let mut at: Vec<usize> = panes
                .iter()
                .filter(|p| state::state::section_rank(&state.tabs[*p], &members) == rank)
                .map(|p| order.iter().position(|t| t == p).expect("pane in strip"))
                .collect();
            at.sort_unstable();
            if let (Some(first), Some(last)) = (at.first(), at.last()) {
                assert_eq!(
                    last - first + 1,
                    at.len(),
                    "split {id} panes are not side by side"
                );
            }
        }
    }
    for (id, group) in state.groups.iter() {
        assert!(!group.tab_ids.is_empty(), "group {id} is empty");
        let depth = state::groups::depth(&state.groups, id.as_str());
        assert!(
            depth <= state::groups::MAX_GROUP_DEPTH,
            "group {id} exceeds max depth: {depth}"
        );
        let mut seen_groups = std::collections::HashSet::from([id]);
        let mut cursor = group.parent_id.as_ref();
        while let Some(parent) = cursor {
            assert!(
                seen_groups.insert(parent),
                "group {id} has a cycle through {parent}"
            );
            cursor = state.groups.get(parent).and_then(|g| g.parent_id.as_ref());
        }
        for t in &group.tab_ids {
            let tab = state
                .tabs
                .get(t)
                .unwrap_or_else(|| panic!("group {id} holds missing tab {t}"));
            assert_eq!(tab.window_id, group.window_id);
            assert_eq!(
                tab.profile_id, group.profile_id,
                "tab {t} is in group {id} of another profile"
            );
            assert!(tab.pin.is_none(), "pinned tab {t} is in group {id}");
        }
        if group.pinned {
            assert!(
                !group.profile_id.is_incognito(),
                "incognito group {id} is pinned"
            );
        }
        if let Some(parent) = &group.parent_id {
            let p = state
                .groups
                .get(parent)
                .unwrap_or_else(|| panic!("group {id} has missing parent {parent}"));
            assert!(
                group.tab_ids.iter().all(|t| p.tab_ids.contains(t)),
                "parent {parent} lacks tabs of {id}"
            );
            assert_eq!(
                p.pinned, group.pinned,
                "nested group {id} disagrees with its parent about pinning"
            );
        }
    }
    for tab in state.tabs.keys() {
        let holders: Vec<&state::ids::GroupId> = state
            .groups
            .values()
            .filter(|g| g.tab_ids.contains(tab))
            .map(|g| &g.id)
            .collect();
        if let Some(deepest) = holders
            .iter()
            .max_by_key(|g| state::groups::depth(&state.groups, g.as_str()))
        {
            let chain = state::groups::ancestors(&state.groups, deepest.as_str());
            assert!(
                holders.iter().all(|g| g == deepest || chain.contains(g)),
                "tab {tab} sits in unrelated groups {holders:?}"
            );
        }
    }
    let windows: HashSet<&WindowId> = state.windows.keys().collect();
    let window_order: HashSet<&WindowId> = state.window_order.iter().collect();
    assert_eq!(
        window_order.len(),
        state.window_order.len(),
        "window order repeats"
    );
    assert_eq!(window_order, windows, "window order disagrees with windows");
    let focus_order: HashSet<&WindowId> = state.focus_order.iter().collect();
    assert_eq!(
        focus_order.len(),
        state.focus_order.len(),
        "focus order repeats"
    );
    assert_eq!(focus_order, windows, "focus order disagrees with windows");
    assert!(!state.profiles.is_empty(), "there are no profiles");
    let profiles: HashSet<&ProfileId> = state.profiles.keys().collect();
    let profile_order: HashSet<&ProfileId> = state.profile_order.iter().collect();
    assert_eq!(
        profile_order.len(),
        state.profile_order.len(),
        "profile order repeats"
    );
    assert_eq!(
        profile_order, profiles,
        "profile order disagrees with profiles"
    );
    let default = ProfileId::new(&state.settings.default_profile_id);
    assert!(
        state.profiles.contains_key(&default) && !default.is_incognito(),
        "default profile {default} is unknown"
    );
}

pub fn differences(
    path: &str,
    was: &serde_json::Value,
    now: &serde_json::Value,
    out: &mut Vec<String>,
) {
    use serde_json::Value;
    match (was, now) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                match b.get(key) {
                    Some(other) => differences(&format!("{path}.{key}"), value, other, out),
                    None => out.push(format!("{path}.{key} was dropped")),
                }
            }
            for key in b.keys().filter(|k| !a.contains_key(*k)) {
                out.push(format!("{path}.{key} was added"));
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (value, other)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{i}]"), value, other, out);
            }
        }
        _ if was == now => {}
        _ => out.push(format!("{path}: {was} became {now}")),
    }
}

pub fn assert_same_document(was: &serde_json::Value, now: &serde_json::Value) {
    let mut out = Vec::new();
    differences("$", was, now, &mut out);
    assert!(
        out.is_empty(),
        "the saved session differs:\n{}",
        out.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
}

pub fn data_dir_with(files: &[(&str, &[u8])]) -> (tempfile::TempDir, state::persistence::DataDir) {
    let dir = tempfile::tempdir().expect("a temp dir");
    for (name, bytes) in files {
        std::fs::write(dir.path().join(name), bytes).expect("a fixture file");
    }
    let data = state::persistence::DataDir::new(dir.path());
    (dir, data)
}
