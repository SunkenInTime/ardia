use std::collections::{HashMap, HashSet};

use serde_json::Value;
use state::actions::same_address;
use state::sync_engine::scope::ScopeState;
use state::tabs::Tab;
use state::{BrowserState, ProfileId};

use super::ids::Ids;
use super::open_tabs::{Mode, mode};
use super::{PIN_HOME, PIN_TAB, pinned_members, synced_home, tab_mut};
use crate::adapters::CycleContext;

#[derive(Clone, Default, PartialEq)]
pub struct LeftOver {
    is_known: bool,
    pages: HashMap<String, Option<String>>,
    was_pin: HashMap<String, String>,
}

impl LeftOver {
    pub fn may_be(&self, tab: &Tab) -> bool {
        !self.is_known || self.pages.contains_key(tab.pin_key())
    }

    pub fn is_untouched(&self, tab: &Tab) -> bool {
        let page = self.pages.get(tab.pin_key()).cloned().flatten();
        tab.page.is_asleep() && page.is_some_and(|page| same_address(&page, &tab.url))
    }

    pub(super) fn give_keys_back(&self, s: &mut BrowserState, profile: &ProfileId, ids: &Ids) {
        if self.was_pin.is_empty() {
            return;
        }
        let mut in_use: HashMap<&str, usize> = HashMap::new();
        for tab in s.tabs.values().filter(|t| t.profile_id == *profile) {
            *in_use.entry(tab.pin_key()).or_default() += 1;
        }
        let members = pinned_members(s);
        let mut back: HashMap<&String, state::TabId> = HashMap::new();
        for tab in loose_tabs(s, profile, &members) {
            let Some(was) = self.was_pin.get(tab.pin_key()) else {
                continue;
            };
            let has_linked_copy = in_use[tab.pin_key()] > 1;
            let is_free = !in_use.contains_key(was.as_str()) && !has_linked_copy;
            if is_free && ids.is_back_on(was, &tab.url) {
                back.entry(was).or_insert_with(|| tab.id.clone());
            }
        }
        for (was, id) in back {
            if let Some(tab) = tab_mut(s, id.as_str()) {
                tab.pin_key = Some(was.clone());
            }
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct AllLeftOver(HashMap<String, LeftOver>);

#[cfg(test)]
pub(super) fn left_over_from(key: &str, was: &str) -> LeftOver {
    LeftOver {
        was_pin: HashMap::from([(key.to_owned(), was.to_owned())]),
        ..LeftOver::default()
    }
}

#[cfg(test)]
pub(super) fn noted_pins(memory: &mut crate::adapters::AdapterMemory) -> usize {
    let all = memory.read::<AllLeftOver>("left-over-tabs");
    all.0.values().map(|left| left.was_pin.len()).sum()
}

fn with_left_over<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    f: impl FnOnce(&mut LeftOver) -> T,
) -> T {
    let mut memory = cx.memory.lock();
    memory.update("left-over-tabs", |all: &mut AllLeftOver| {
        f(all.0.entry(profile.as_str().to_owned()).or_default())
    })
}

pub fn left_over(cx: &CycleContext, profile: &ProfileId) -> LeftOver {
    with_left_over(cx, profile, |left| left.clone())
}

fn loose_tabs<'a>(
    s: &'a BrowserState,
    profile: &'a ProfileId,
    members: &'a HashSet<state::TabId>,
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
    let (was_pinned, is_pinned) = (pinned_members(prev), pinned_members(next));
    let removed = loose_tabs(next, profile, &is_pinned).filter_map(|t| {
        let was = prev.tabs.get(&t.id)?;
        let was_pin = was.pin.is_some() || was_pinned.contains(&t.id);
        was_pin.then(|| (t.pin_key().to_owned(), &**was))
    });
    if mode(cx, profile) == Mode::On {
        let pages = removed.map(|(key, was)| (key, Some(was.pin_home().to_owned())));
        let pages: Vec<(String, Option<String>)> = pages.collect();
        with_left_over(cx, profile, |left| left.pages.extend(pages));
        return;
    }
    let keys = removed.map(|(key, was)| (key, was.pin_key().to_owned()));
    let keys = keys.filter(|(key, was)| key != was);
    with_left_over(cx, profile, |left| left.was_pin.extend(keys));
}

pub fn note_left_over(
    cx: &CycleContext,
    profile: &ProfileId,
    s: &BrowserState,
    state: &ScopeState,
    base: &dyn Fn(&str) -> Option<Value>,
) {
    let members = pinned_members(s);
    let loose = || loose_tabs(s, profile, &members);
    let keys: HashSet<&str> = loose().map(Tab::pin_key).collect();
    if mode(cx, profile) != Mode::On {
        with_left_over(cx, profile, |left| {
            left.was_pin.retain(|key, _| keys.contains(key.as_str()));
        });
        return;
    }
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
