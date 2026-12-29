use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use crate::json::Fields;
use crate::state::BrowserState;

pub fn group_choice_key(key: &str) -> String {
    format!("group:{key}")
}

pub fn place_choice_key(key: &str) -> String {
    format!("place:{key}")
}

pub fn order_choice_key(key: &str) -> String {
    format!("order:{key}")
}

fn live_keys(s: &BrowserState) -> HashMap<String, HashSet<String>> {
    let mut keys: HashMap<String, HashSet<String>> = HashMap::new();
    let mut add = |profile: &str, key: String| {
        keys.entry(profile.to_owned()).or_default().insert(key);
    };
    let mut members = HashSet::new();
    for g in s.groups.values().filter(|g| g.pinned) {
        let key = g
            .pin_key
            .clone()
            .unwrap_or_else(|| g.id.as_str().to_owned());
        add(g.profile_id.as_str(), group_choice_key(&key));
        add(g.profile_id.as_str(), order_choice_key(&key));
        members.extend(g.tab_ids.iter().cloned());
    }
    for t in s.tabs.values() {
        if t.pin.is_some() || members.contains(&t.id) {
            let key = t
                .pin_key
                .clone()
                .unwrap_or_else(|| t.id.as_str().to_owned());
            add(t.profile_id.as_str(), place_choice_key(&key));
            add(t.profile_id.as_str(), key);
        }
    }
    for (profile, park) in &s.persisted.parked_pins {
        for p in &park.tabs {
            add(profile.as_str(), p.id.clone());
            add(profile.as_str(), place_choice_key(&p.id));
        }
        for g in &park.groups {
            add(profile.as_str(), group_choice_key(&g.id));
            add(profile.as_str(), order_choice_key(&g.id));
        }
    }
    keys
}

fn live_table(
    table: &Fields,
    s: &BrowserState,
    keys: &HashMap<String, HashSet<String>>,
) -> Option<Fields> {
    let mut changed = false;
    let mut out = Fields::new();
    for (profile, mine) in table {
        let live = s
            .profiles
            .keys()
            .any(|p| p.as_str() == profile)
            .then(|| keys.get(profile))
            .flatten();
        let Some(entries) = mine.as_object() else {
            changed = true;
            continue;
        };
        let kept: Fields = entries
            .iter()
            .filter(|(key, _)| live.is_some_and(|l| l.contains(*key)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if kept.is_empty() || kept.len() != entries.len() {
            changed = true;
        }
        if !kept.is_empty() {
            out.insert(profile.clone(), Value::Object(kept));
        }
    }
    changed.then_some(out)
}

fn tabs_alike(next: &BrowserState, prev: &BrowserState) -> bool {
    if Arc::ptr_eq(&next.tabs, &prev.tabs) {
        return true;
    }
    next.tabs.len() == prev.tabs.len()
        && next.tabs.iter().all(|(id, t)| {
            prev.tabs.get(id).is_some_and(|b| {
                Arc::ptr_eq(t, b)
                    || (t.pin.is_some() == b.pin.is_some()
                        && t.profile_id == b.profile_id
                        && t.pin_key == b.pin_key)
            })
        })
}

pub fn live_pin_tables(next: &BrowserState, prev: &BrowserState) -> Option<(Fields, Fields)> {
    let tables = &next.persisted;
    if tables.pin_choices.is_empty() && tables.pin_sync.is_empty() {
        return None;
    }
    let same_tables = tables.pin_choices == prev.persisted.pin_choices
        && tables.pin_sync == prev.persisted.pin_sync
        && tables.parked_pins == prev.persisted.parked_pins;
    if same_tables
        && Arc::ptr_eq(&next.groups, &prev.groups)
        && Arc::ptr_eq(&next.profiles, &prev.profiles)
        && tabs_alike(next, prev)
    {
        return None;
    }
    let keys = live_keys(next);
    let choices = live_table(&tables.pin_choices, next, &keys);
    let sync = live_table(&tables.pin_sync, next, &keys);
    if choices.is_none() && sync.is_none() {
        return None;
    }
    Some((
        choices.unwrap_or_else(|| tables.pin_choices.clone()),
        sync.unwrap_or_else(|| tables.pin_sync.clone()),
    ))
}

pub fn settle_pin_tables(next: &mut BrowserState, prev: &BrowserState) -> bool {
    let Some((choices, sync)) = live_pin_tables(next, prev) else {
        return false;
    };
    let persisted = Arc::make_mut(&mut next.persisted);
    persisted.pin_choices = choices;
    persisted.pin_sync = sync;
    true
}
