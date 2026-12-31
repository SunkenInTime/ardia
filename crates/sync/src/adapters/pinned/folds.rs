use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value};
use state::sync_engine::IndexMap;
use state::sync_engine::scope::ScopeState;
use state::{BrowserState, ProfileId};

use super::{PIN_GROUP, PIN_NEST_GROUP, folded_into, ids, local_group_depths, open_tabs};
use crate::adapters::CycleContext;

pub(super) const FOLDED_GROUPS: &str = "foldedGroups";

pub(super) fn folds_of(
    s: &BrowserState,
    profile: &ProfileId,
    pinned: bool,
    prefix: &str,
    visible: &IndexMap<String, Value>,
) -> Vec<(String, Option<String>)> {
    let local = local_group_depths(s, profile, pinned);
    let parent_of = |g: &str| {
        visible
            .get(&format!("{prefix}{g}"))
            .and_then(|v| v.get("p").and_then(Value::as_str).map(str::to_owned))
    };
    let unrecorded = HashMap::new();
    visible
        .keys()
        .filter_map(|k| k.strip_prefix(prefix))
        .filter_map(|g| {
            let key = format!("{prefix}{g}");
            if local.contains_key(g) {
                return Some((key, None));
            }
            folded_into(g, &local, &unrecorded, parent_of).map(|keeper| (key, Some(keeper)))
        })
        .collect()
}

fn session_folds<'a>(s: &'a BrowserState, profile: &ProfileId) -> Option<&'a Map<String, Value>> {
    let all = s.persisted.extra.get(FOLDED_GROUPS)?;
    all.get(profile.as_str())?.as_object()
}

fn save_folds(s: &mut BrowserState, profile: &ProfileId, folds: Map<String, Value>) -> bool {
    if session_folds(s, profile).map_or(folds.is_empty(), |saved| *saved == folds) {
        return false;
    }
    let extra = &mut Arc::make_mut(&mut s.persisted).extra;
    let all = extra
        .entry(FOLDED_GROUPS.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !all.is_object() {
        *all = Value::Object(Map::new());
    }
    if let Some(all) = all.as_object_mut() {
        all.retain(|id, _| s.profiles.contains_key(&ProfileId::new(id.as_str())));
        all.insert(profile.as_str().to_owned(), Value::Object(folds));
    }
    true
}

pub(super) fn note_folds(
    s: &mut BrowserState,
    profile: &ProfileId,
    folds: Vec<(String, Option<String>)>,
) -> bool {
    let mut saved = session_folds(s, profile).cloned().unwrap_or_default();
    for (key, keeper) in folds {
        match keeper {
            Some(keeper) => {
                saved.insert(key, Value::String(keeper));
            }
            None => {
                if let Some(noted) = saved.get_mut(&key) {
                    *noted = Value::Null;
                }
            }
        }
    }
    save_folds(s, profile, saved)
}

fn all_folds(s: &BrowserState, profile: &ProfileId, state: &ScopeState) -> IndexMap<String, Value> {
    let in_scope = state.other.get(FOLDED_GROUPS).and_then(Value::as_object);
    in_scope
        .into_iter()
        .chain(session_folds(s, profile))
        .flatten()
        .map(|(key, keeper)| (key.clone(), keeper.clone()))
        .collect()
}

pub(super) fn recorded_folds(
    s: &BrowserState,
    profile: &ProfileId,
    state: &ScopeState,
    prefix: &str,
) -> HashMap<String, String> {
    all_folds(s, profile, state)
        .into_iter()
        .filter_map(|(k, keeper)| {
            let g = k.strip_prefix(prefix)?;
            Some((g.to_owned(), keeper.as_str()?.to_owned()))
        })
        .collect()
}

fn shown_in(values: &IndexMap<String, Value>, pinned: bool) -> HashMap<String, String> {
    if pinned {
        let tree = ids::tree_of(values);
        return values
            .keys()
            .filter_map(|key| key.strip_prefix(PIN_NEST_GROUP))
            .filter_map(|g| Some((g.to_owned(), (*tree.shown_around(g).first()?).to_owned())))
            .collect();
    }
    let parents: IndexMap<String, Option<String>> = values
        .iter()
        .filter_map(|(key, value)| {
            let g = key.strip_prefix(open_tabs::OPEN_GROUP)?;
            let parent = value.get("p").and_then(Value::as_str);
            Some((g.to_owned(), parent.map(str::to_owned)))
        })
        .collect();
    let chain_of = |g| {
        state::sync_engine::order::group_chain(
            &parents,
            Some(g),
            Option::as_deref,
            state::groups::MAX_GROUP_DEPTH,
        )
    };
    parents
        .keys()
        .filter_map(|g| Some((g.clone(), chain_of(g).pop()?)))
        .collect()
}

fn with_cut_off_applies(
    applied: &IndexMap<String, Value>,
    state: &ScopeState,
) -> IndexMap<String, Value> {
    let mut values = applied.clone();
    let cut_off = state.applying.iter().flatten().filter(|b| b.ok.is_none());
    for (key, (_, to)) in cut_off.flat_map(|batch| &batch.k) {
        let to = to.as_deref().and_then(|to| serde_json::from_str(to).ok());
        match to.filter(Value::is_object) {
            Some(value) => {
                values.insert(key.clone(), value);
            }
            None => {
                values.shift_remove(key);
            }
        }
    }
    values
}

fn add_missing_folds(
    s: &BrowserState,
    profile: &ProfileId,
    state: &ScopeState,
    folds: &mut IndexMap<String, Value>,
) {
    for (prefix, pinned) in [(PIN_NEST_GROUP, true), (open_tabs::OPEN_GROUP, false)] {
        let mut keys = state.base_keys_with(prefix);
        if keys.len() <= state::groups::MAX_GROUP_DEPTH {
            continue;
        }
        let local = local_group_depths(s, profile, pinned);
        let missing: Vec<String> = keys
            .iter()
            .filter(|key| !local.contains_key(&key[prefix.len()..]))
            .filter(|key| folds.get(*key).is_none_or(Value::is_null))
            .cloned()
            .collect();
        if missing.is_empty() {
            continue;
        }
        if pinned {
            keys.extend(state.base_keys_with(PIN_GROUP));
        }
        let applied: IndexMap<String, Value> = keys
            .into_iter()
            .filter_map(|key| {
                let value = state.base_value(&key)?;
                value.is_object().then_some((key, value))
            })
            .collect();
        let before = shown_in(&applied, pinned);
        let after = shown_in(&with_cut_off_applies(&applied, state), pinned);
        for key in missing {
            let g = &key[prefix.len()..];
            let (Some(old), Some(new)) = (before.get(g), after.get(g)) else {
                continue;
            };
            if old == g || new == g {
                continue;
            }
            if let Some(keeper) = [new, old].into_iter().find(|k| local.contains_key(*k)) {
                folds.insert(key, Value::String(keeper.clone()));
            }
        }
    }
}

pub(super) fn keep_folds(cx: &CycleContext, profile: &ProfileId, state: &mut ScopeState) {
    let copy = state.other.get(FOLDED_GROUPS).and_then(Value::as_object);
    let kept = cx.host.update_state(|s| {
        let mut folds = all_folds(s, profile, state);
        add_missing_folds(s, profile, state, &mut folds);
        if !folds.is_empty() {
            let shown = [
                (PIN_NEST_GROUP, local_group_depths(s, profile, true)),
                (open_tabs::OPEN_GROUP, local_group_depths(s, profile, false)),
            ];
            folds.retain(|key, _| state.records.get(key).is_some_and(|r| !r.v.is_null()));
            for (key, keeper) in &mut folds {
                let here = shown.iter().any(|(prefix, local)| {
                    key.strip_prefix(prefix)
                        .is_some_and(|g| local.contains_key(g))
                });
                if here {
                    *keeper = Value::Null;
                }
            }
        }
        folds.retain(|key, keeper| keeper.is_string() || copy.is_some_and(|c| c.contains_key(key)));
        let noted: Map<String, Value> = folds.clone().into_iter().collect();
        let mut next = s.clone();
        let changed = save_folds(&mut next, profile, noted);
        folds.retain(|_, keeper| keeper.is_string());
        (changed.then_some(next), folds)
    });
    let Some(folds) = kept else {
        return;
    };
    let next = (!folds.is_empty()).then(|| Value::Object(folds.into_iter().collect()));
    if state.other.get(FOLDED_GROUPS) == next.as_ref() {
        return;
    }
    match next {
        Some(folds) => {
            state.other.insert(FOLDED_GROUPS.to_owned(), folds);
        }
        None => {
            state.other.shift_remove(FOLDED_GROUPS);
        }
    }
}
