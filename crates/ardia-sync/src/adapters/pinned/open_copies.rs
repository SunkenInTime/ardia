use std::collections::HashSet;
use std::sync::Arc;

use ardia_state::groups::leave_groups;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, ProfileId, TabId};

use super::{pinned_members, tab_mut};

pub fn take_places_of_copies(
    s: &BrowserState,
    profile: &ProfileId,
    open: &[(String, TabId)],
) -> Option<BrowserState> {
    let mut next = s.clone();
    let mut taken = false;
    for (key, id) in open {
        let Some(copy) = copy_beside(&next, profile, key, id) else {
            continue;
        };
        take_place(&mut next, id, &copy);
        taken = true;
    }
    taken.then_some(next)
}

fn copy_beside(s: &BrowserState, profile: &ProfileId, key: &str, id: &TabId) -> Option<Arc<Tab>> {
    let members = pinned_members(s);
    let is_pin = |t: &Tab| t.pin.is_some() || members.contains(&t.id);
    let tab = s.tabs.get(id)?;
    if tab.profile_id != *profile || is_pin(tab) || s.split_of(id.as_str()).is_some() {
        return None;
    }
    let here = s.windows.get(&tab.window_id)?.tab_ids.iter();
    let mut pins = here.filter_map(|id| s.tabs.get(id)).filter(|t| is_pin(t));
    let copy = pins.find(|t| t.profile_id == *profile && t.pin_key() == key)?;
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
