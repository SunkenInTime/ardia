use super::{ClosedLists, HistoryKeys};
use crate::ids::ProfileId;
use crate::json;
use crate::state::BrowserState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const MAX_LEFT_HISTORIES: usize = 50;
pub const MAX_CLEARED_HISTORIES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftHistory {
    pub profile_id: ProfileId,
    pub key: String,
    #[serde(
        default,
        skip_serializing_if = "json::is_false",
        serialize_with = "json::serialize_true",
        deserialize_with = "json::true_flag"
    )]
    pub cleared: bool,
}

impl LeftHistory {
    pub(crate) fn entry(left: &[Self]) -> Option<(String, Value)> {
        let rows = serde_json::to_value(left).ok()?;
        (!left.is_empty()).then(|| ("leftHistories".to_owned(), rows))
    }

    pub fn row_is_valid(row: &Value) -> bool {
        let filled = |name: &str| {
            let value = row.get(name);
            json::string(value) && value.and_then(Value::as_str) != Some("")
        };
        filled("profileId") && filled("key")
    }
}

impl ClosedLists {
    pub(crate) fn drop_left_histories(&mut self, gone: impl Fn(&LeftHistory) -> bool) -> usize {
        let before = self.left_histories.len();
        self.left_histories.retain_rows(|row| !gone(row));
        before - self.left_histories.len()
    }

    pub(crate) fn push_left_histories(&mut self, keys: HistoryKeys, cleared: bool) {
        let places: HashMap<_, _> = self
            .left_histories
            .iter()
            .enumerate()
            .map(|(at, row)| ((&row.profile_id, row.key.as_str()), at))
            .collect();
        let mut promote = Vec::new();
        let mut added = indexmap::IndexSet::new();
        for (profile, key) in keys {
            if let Some(&at) = places.get(&(&profile, key.as_str())) {
                if cleared && !self.left_histories[at].cleared {
                    promote.push(at);
                }
            } else {
                added.insert((profile, key));
            }
        }
        for at in promote {
            self.left_histories[at].cleared = true;
        }
        for (profile_id, key) in added {
            self.left_histories.push(LeftHistory {
                profile_id,
                key,
                cleared,
            });
        }
        let mut newer = HashMap::new();
        let mut excess = Vec::new();
        for (at, row) in self.left_histories.iter().enumerate().rev() {
            let listed = newer.entry((&row.profile_id, row.cleared)).or_insert(0);
            *listed += 1;
            let most = if row.cleared {
                MAX_CLEARED_HISTORIES
            } else {
                MAX_LEFT_HISTORIES
            };
            if *listed > most {
                excess.push(at);
            }
        }
        if !excess.is_empty() {
            let mut at = 0;
            self.left_histories.retain(|_| {
                let remove = excess.last() == Some(&at);
                if remove {
                    excess.pop();
                }
                at += 1;
                !remove
            });
        }
    }
}

pub fn cleared_histories_of(state: &BrowserState, profile: &ProfileId) -> HistoryKeys {
    let rows = state.closed.left_histories.iter();
    rows.filter(|row| row.cleared && row.profile_id == *profile)
        .map(|row| (row.profile_id.clone(), row.key.clone()))
        .collect()
}

pub fn without_left_histories(state: &BrowserState, gone: &HistoryKeys) -> Option<BrowserState> {
    let rows = &state.closed.left_histories;
    if rows.is_empty() || gone.is_empty() {
        return None;
    }
    let gone: HashSet<_> = gone
        .iter()
        .map(|(profile, key)| (profile, key.as_str()))
        .collect();
    let named = |row: &LeftHistory| gone.contains(&(&row.profile_id, row.key.as_str()));
    let first = rows.iter().position(named)?;
    let kept = rows[..first]
        .iter()
        .chain(rows[first + 1..].iter().filter(|row| !named(row)));
    let mut next = state.clone();
    Arc::make_mut(&mut next.closed).left_histories = kept.cloned().collect();
    Some(next)
}
