use std::collections::HashSet;
use std::sync::Arc;

use ardia_state::actions::same_address;
use ardia_state::groups::leave_groups;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, ProfileId, TabId};

use super::{pinned_members, tab_mut};

#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    pub key: String,
    pub id: TabId,
    pub url: String,
}

pub fn take_places_of_copies(
    s: &BrowserState,
    profile: &ProfileId,
    open: &[OpenTab],
) -> Option<BrowserState> {
    let mut next = s.clone();
    let mut taken = false;
    for tab in open {
        let Some(copy) = copy_beside(&next, profile, tab) else {
            continue;
        };
        take_place(&mut next, &tab.id, &copy);
        taken = true;
    }
    taken.then_some(next)
}

fn copy_beside(s: &BrowserState, profile: &ProfileId, open: &OpenTab) -> Option<Arc<Tab>> {
    let members = pinned_members(s);
    let is_pin = |t: &Tab| t.pin.is_some() || members.contains(&t.id);
    let tab = s.tabs.get(&open.id)?;
    let is_same = tab.profile_id == *profile && same_address(&tab.url, &open.url);
    if !is_same || is_pin(tab) || s.split_of(open.id.as_str()).is_some() {
        return None;
    }
    let here = s.windows.get(&tab.window_id)?.tab_ids.iter();
    let mut pins = here.filter_map(|id| s.tabs.get(id)).filter(|t| is_pin(t));
    let copy = pins.find(|t| t.profile_id == *profile && t.pin_key() == open.key)?;
    let is_unused = copy.page.is_asleep() && s.split_of(copy.id.as_str()).is_none();
    is_unused.then(|| copy.clone())
}

fn take_place(s: &mut BrowserState, id: &TabId, copy: &Tab) {
    s.groups = Arc::new(leave_groups(&s.groups, &HashSet::from([id.clone()])));
    if let Some(tab) = tab_mut(s, id.as_str()) {
        tab.pin = copy.pin.clone();
        tab.pin_key = (id.as_str() != copy.pin_key()).then(|| copy.pin_key().to_owned());
        tab.pinned_url = copy.pinned_url.clone();
        tab.pinned_favicon = copy.pinned_favicon.clone();
        tab.custom_title = copy.custom_title.clone();
        tab.custom_icon = copy.custom_icon.clone();
        tab.tile_letters = copy.tile_letters.clone();
        tab.reopen_at_pinned_url = copy.reopen_at_pinned_url;
    }
    let put_in = |ids: &mut Vec<TabId>| {
        for slot in ids.iter_mut().filter(|slot| **slot == copy.id) {
            *slot = id.clone();
        }
    };
    if let Some(window) = Arc::make_mut(&mut s.windows).get_mut(&copy.window_id) {
        let ids = &mut Arc::make_mut(window).tab_ids;
        ids.retain(|open| open != id);
        put_in(ids);
    }
    for group in Arc::make_mut(&mut s.groups).values_mut() {
        if group.tab_ids.contains(&copy.id) {
            put_in(&mut Arc::make_mut(group).tab_ids);
        }
    }
    Arc::make_mut(&mut s.tabs).shift_remove(&copy.id);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ardia_state::actions::{Action, NewTab};
    use ardia_state::persistence::session::{LoadOptions, SessionData};
    use ardia_state::sync_engine::scope::{Adapter, ApplyRecords, ScopeState};
    use ardia_state::sync_engine::{IndexMap, IndexSet};
    use ardia_state::windows::WindowKind;
    use ardia_state::{BrowserStore, WindowId};
    use serde_json::json;

    use super::super::{PIN_TAB, PinnedAdapter};
    use super::*;
    use crate::adapters::data_engine::fake;

    const MAIL: &str = "https://mail.example/inbox";

    fn window(store: &BrowserStore, profile: &ProfileId) -> WindowId {
        let act = Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(profile.clone()),
            url: Some("https://other.example/".into()),
            frame: None,
        };
        store.dispatch(act).unwrap().window.unwrap()
    }

    #[test]
    fn a_tab_that_changes_its_page_between_the_two_steps_stays_an_ordinary_tab() {
        let pages = [
            (None, true),
            (Some("https://mail.example/inbox/"), true),
            (Some("https://holiday.example/"), false),
            (Some("https://mail.example/inbox#letter"), false),
        ];
        for (goes_to, takes_the_place) in pages {
            let session = SessionData::fresh(LoadOptions::default());
            let (cx, _) = fake::context(BrowserState::from_session(session, 0), "AAAA");
            let profile = ProfileId::new("default");
            let store = cx.host.store().clone();
            let behind = window(&store, &profile);
            let tab = NewTab {
                url: Some(MAIL.into()),
                ..NewTab::default()
            };
            let act = Action::NewTab {
                window: behind.clone(),
                tab,
            };
            let open = store.dispatch(act).unwrap().tab.unwrap();
            let front = window(&store, &profile);

            let writes = Arc::new(AtomicUsize::new(0));
            let (count, id) = (writes.clone(), open.clone());
            *cx.host.before_install.lock() = Some(Box::new(move |store: &BrowserStore| {
                let write = count.fetch_add(1, Ordering::SeqCst);
                if let Some(page) = goes_to.filter(|_| write == 1) {
                    let mut next = (*store.snapshot()).clone();
                    tab_mut(&mut next, id.as_str()).unwrap().url = page.into();
                    store.replace(next);
                }
            }));

            let record = format!("{PIN_TAB}{open}");
            let pin = json!({"u": MAIL, "ti": "Mail", "pos": "a0"});
            let visible = IndexMap::from_iter([(record.clone(), pin)]);
            let changed = IndexSet::from_iter([record]);
            let state = ScopeState::default();
            let records = ApplyRecords::new(&state, 1, 1, true, &|| false);
            let mut adapter = PinnedAdapter { cx, profile };
            assert!(adapter.apply(&visible, &changed, &records));
            assert!(writes.load(Ordering::SeqCst) >= 2, "{goes_to:?}");

            let s = store.snapshot();
            let is_pin = |t: &Tab| t.pin.is_some() && t.pin_key() == open.as_str();
            let tab = &s.tabs[&open];
            assert_eq!(tab.url, goes_to.unwrap_or(MAIL));
            assert_eq!(is_pin(tab), takes_the_place, "{goes_to:?}");
            for window in [&front, &behind] {
                let here = s.windows[window].tab_ids.iter().map(|id| &s.tabs[id]);
                let pins = here.filter(|t| is_pin(t)).count();
                assert_eq!(pins, 1, "{goes_to:?}, front {}", *window == front);
            }
        }
    }
}
