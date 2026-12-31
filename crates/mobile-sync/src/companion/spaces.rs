use super::cycle::APP;
use super::view::{default_profile_id, live_profiles, visible};
use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use sync_merge::{IndexMap, ScopeState, has_refused_files, pull_settled};
use sync_protocol::spaces::{
    COMPUTER, COMPUTER_SPACES, DELETED, HELD, OTHER_COMPUTERS, SPACES_SCOPE,
};

const HIDDEN: &str = "deletedSpaces";

pub type SpaceReceipts = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedSpace {
    pub space_id: String,
    pub before: Option<String>,
    pub receipt: String,
    pub fallback: Option<String>,
}

#[derive(Default)]
pub(super) struct Deletions {
    pub clear: Vec<DeletedSpace>,
    pub keep: Vec<DeletedSpace>,
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    seen: BTreeMap<String, i64>,
    records: BTreeMap<String, String>,
    came_back: bool,
}

impl Receipt {
    fn is_new(&self, reports: &Reports<'_>) -> bool {
        let latest = self.seen.values().max();
        reports.iter().any(|(computer, at)| {
            let known = self.seen.get(*computer);
            known.map_or(self.came_back && Some(at) > latest, |last| at > last)
        })
    }

    fn learn(&mut self, said: &ScopeState, space: &str) -> bool {
        let mut is_held = false;
        for (key, record) in &said.records {
            if !key.starts_with(COMPUTER_SPACES) {
                continue;
            }
            let has = strings(&record.v, HELD).is_some_and(|held| held.contains(&space));
            let newest = self.records.entry(key.clone()).or_default();
            if record.h > *newest {
                self.came_back |= has;
                newest.clone_from(&record.h);
            }
            is_held |= has && record.h == *newest;
        }
        is_held
    }

    fn is_up_to_date(&self, said: &ScopeState) -> bool {
        let mut records = self.records.iter();
        records.all(|(key, at)| said.records.get(key).is_some_and(|said| said.h == *at))
    }
}

fn hidden(app: &ScopeState) -> Option<&Vec<Value>> {
    app.other.get(HIDDEN).and_then(Value::as_array)
}

fn strings<'a>(record: &'a Value, name: &str) -> Option<Vec<&'a str>> {
    let list = js::field(record, name)?.as_array()?;
    list.iter().map(Value::as_str).collect()
}

fn accounted_for(said: &ScopeState, id: &str) -> bool {
    let record = said.records.get(&format!("{COMPUTER_SPACES}{id}"));
    record.is_some_and(|record| !record.v.is_null())
}

fn all_arrived(state: &ScopeState) -> bool {
    state.joined
        && pull_settled(state)
        && !has_refused_files(state)
        && state.extra.values().all(Vec::is_empty)
}

fn every_computer_said(app: &ScopeState, said: &ScopeState) -> bool {
    all_arrived(app)
        && all_arrived(said)
        && app.records.iter().all(|(key, device)| {
            let Some(id) = key.strip_prefix("dev:") else {
                return true;
            };
            if device.v.is_null() {
                return accounted_for(said, id);
            }
            js::as_str(js::field(&device.v, "k")) == Some("phone")
                || js::as_str(js::field(&device.v, COMPUTER))
                    .is_some_and(|id| accounted_for(said, id))
        })
        && visible(said, COMPUTER_SPACES).all(|(_, record)| {
            strings(record, HELD).is_some()
                && strings(record, OTHER_COMPUTERS)
                    .is_some_and(|others| others.iter().all(|id| accounted_for(said, id)))
        })
}

type Reports<'a> = BTreeMap<&'a str, i64>;

fn deletions(said: &ScopeState) -> BTreeMap<&str, Reports<'_>> {
    let mut deletions = BTreeMap::<&str, Reports<'_>>::new();
    for (key, record) in visible(said, COMPUTER_SPACES) {
        let deleted = js::field(record, DELETED).and_then(Value::as_object);
        for (space, at) in deleted.into_iter().flatten() {
            if let Some(at) = at.as_i64() {
                deletions.entry(space).or_default().insert(key, at);
            }
        }
    }
    deletions
}

pub(super) fn computers_say_what_they_have(scopes: &IndexMap<String, ScopeState>) -> bool {
    scopes.contains_key(SPACES_SCOPE)
        || scopes.get(APP).is_some_and(|app| {
            visible(app, "dev:").any(|(_, device)| js::field(device, COMPUTER).is_some())
        })
}

pub(super) fn deleted_spaces(app: Option<&ScopeState>) -> Vec<Value> {
    app.and_then(hidden).cloned().unwrap_or_default()
}

fn last_space(
    shown: &IndexMap<String, Value>,
    all: &IndexMap<String, Value>,
    clear: &[DeletedSpace],
) -> Option<String> {
    [shown, all].into_iter().find_map(|spaces| {
        let mut left = spaces.clone();
        left.retain(|space, _| clear.iter().any(|deleted| deleted.space_id == *space));
        default_profile_id(&left)
    })
}

pub(super) fn note_deleted_spaces(
    scopes: &mut IndexMap<String, ScopeState>,
    receipts: &SpaceReceipts,
) -> Deletions {
    let mut out = Deletions::default();
    let nothing = ScopeState::default();
    let Some(app) = scopes.get(APP) else {
        return out;
    };
    let said = scopes.get(SPACES_SCOPE).unwrap_or(&nothing);
    let certain = every_computer_said(app, said);
    let mut deletions = deletions(said);
    let known = receipts.keys().map(String::as_str);
    let spaces: BTreeSet<&str> = known.chain(deletions.keys().copied()).collect();
    let mut hidden = BTreeSet::new();
    for space in spaces {
        let before = receipts.get(space);
        let saved: Option<Receipt> = before.and_then(|saved| serde_json::from_str(saved).ok());
        let mut receipt = saved.clone().unwrap_or_default();
        let is_held = receipt.learn(said, space);
        let reports = deletions.remove(space).unwrap_or_default();
        let is_new = before.is_none() || receipt.is_new(&reports);
        let clears = is_new && certain && !is_held && receipt.is_up_to_date(said);
        if clears {
            receipt.came_back = false;
            for (computer, at) in reports {
                let last = receipt.seen.entry(computer.to_owned()).or_insert(at);
                *last = at.max(*last);
            }
        } else if !receipt.came_back {
            for (computer, at) in reports {
                receipt.seen.entry(computer.to_owned()).or_insert(at);
            }
        }
        if clears || before.is_some() && !is_held && !receipt.came_back {
            hidden.insert(space.to_owned());
        }
        let list = if clears {
            &mut out.clear
        } else if saved.is_some_and(|saved| saved != receipt) {
            &mut out.keep
        } else {
            continue;
        };
        list.push(DeletedSpace {
            space_id: space.to_owned(),
            before: before.cloned(),
            receipt: serde_json::to_string(&receipt).unwrap_or_default(),
            fallback: None,
        });
    }
    let Some(app) = scopes.get_mut(APP) else {
        return out;
    };
    let shown = live_profiles(Some(app));
    app.other.remove(HIDDEN);
    let all = live_profiles(Some(app));
    if all.keys().all(|space| hidden.contains(space)) {
        let last = last_space(&shown, &all, &out.clear);
        out.clear.retain(|deleted| {
            let goes = last.as_ref().is_some_and(|last| *last != deleted.space_id);
            goes || !hidden.remove(&deleted.space_id)
        });
    }
    if !hidden.is_empty() {
        app.other
            .insert(HIDDEN.to_owned(), Value::from_iter(hidden));
    }
    let fallback = default_profile_id(&live_profiles(Some(app)));
    for deleted in &mut out.clear {
        deleted.fallback.clone_from(&fallback);
    }
    out
}

pub(super) fn is_deleted(app: &ScopeState, space: &str) -> bool {
    hidden(app).is_some_and(|hidden| hidden.iter().any(|id| id == space))
}
