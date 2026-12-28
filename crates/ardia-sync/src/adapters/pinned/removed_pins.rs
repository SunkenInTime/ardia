use std::collections::{HashMap, HashSet};

use ardia_state::actions::same_address;
use ardia_state::sync_engine::scope::ScopeState;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, ProfileId};
use serde_json::Value;

use super::open_tabs::{Mode, mode};
use super::{PIN_HOME, PIN_TAB, pinned_members, synced_home};
use crate::adapters::CycleContext;

#[derive(Clone, Default)]
pub struct LeftOver {
    is_known: bool,
    pages: HashMap<String, Option<String>>,
}

impl LeftOver {
    pub fn may_be(&self, tab: &Tab) -> bool {
        !self.is_known || self.pages.contains_key(tab.pin_key())
    }

    pub fn is_untouched(&self, tab: &Tab) -> bool {
        let page = self.pages.get(tab.pin_key()).cloned().flatten();
        tab.page.is_asleep() && page.is_some_and(|page| same_address(&page, &tab.url))
    }
}

#[derive(Default)]
struct AllLeftOver(HashMap<String, LeftOver>);

fn with_left_over<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    f: impl FnOnce(&mut LeftOver) -> T,
) -> T {
    let mut memory = cx.memory.lock();
    let all = memory.slot::<AllLeftOver>("left-over-tabs");
    f(all.0.entry(profile.as_str().to_owned()).or_default())
}

pub fn left_over(cx: &CycleContext, profile: &ProfileId) -> LeftOver {
    with_left_over(cx, profile, |left| left.clone())
}

fn loose_tabs<'a>(
    s: &'a BrowserState,
    profile: &'a ProfileId,
    members: &'a HashSet<ardia_state::TabId>,
) -> impl Iterator<Item = &'a Tab> {
    let here = s.tabs.values().filter(|t| t.profile_id == *profile);
    let loose = here.filter(|t| t.pin.is_none() && !members.contains(&t.id));
    loose.map(|t| &**t)
}

pub fn note_removals_that_arrived(
    cx: &CycleContext,
    profile: &ProfileId,
    prev: &BrowserState,
    next: &BrowserState,
) {
    if mode(cx, profile) != Mode::On {
        return;
    }
    let (was_pinned, is_pinned) = (pinned_members(prev), pinned_members(next));
    let removed = loose_tabs(next, profile, &is_pinned).filter_map(|t| {
        let was = prev.tabs.get(&t.id)?;
        let was_pin = was.pin.is_some() || was_pinned.contains(&t.id);
        was_pin.then(|| (t.pin_key().to_owned(), Some(was.pin_home().to_owned())))
    });
    let removed: Vec<(String, Option<String>)> = removed.collect();
    with_left_over(cx, profile, |left| left.pages.extend(removed));
}

pub fn note_left_over(
    cx: &CycleContext,
    profile: &ProfileId,
    s: &BrowserState,
    state: &ScopeState,
    base: &dyn Fn(&str) -> Option<Value>,
) {
    if mode(cx, profile) != Mode::On {
        return;
    }
    let members = pinned_members(s);
    let loose = || loose_tabs(s, profile, &members);
    let keys: HashSet<&str> = loose().map(Tab::pin_key).collect();
    let removed_here = loose().filter_map(|t| {
        let key = t.pin_key();
        let pin = base(&format!("{PIN_TAB}{key}"))?;
        let home = synced_home(base(&format!("{PIN_HOME}{key}")).as_ref());
        let page = home.or_else(|| Some(pin.get("u")?.as_str()?.to_owned()));
        Some((key.to_owned(), page))
    });
    let removed_here: Vec<(String, Option<String>)> = removed_here.collect();
    let is_removed = |key: &&&str| {
        let record = state.records.get(&format!("{PIN_TAB}{key}"));
        record.is_some_and(|record| record.v.is_null())
    };
    let removed = keys.iter().filter(is_removed);
    with_left_over(cx, profile, |left| {
        left.pages.retain(|key, _| keys.contains(key.as_str()));
        left.pages.extend(removed_here);
        for key in removed {
            left.pages.entry((*key).to_owned()).or_default();
        }
        left.is_known = true;
    });
}
