use super::{ClosedLists, HistoryKeys};
use crate::ids::ProfileId;
use crate::json;
use crate::state::BrowserState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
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
        let rows = self.left_histories.iter().enumerate();
        let mut places: HashMap<_, _> = rows
            .map(|(at, row)| ((row.profile_id.clone(), row.key.clone()), at))
            .collect();
        for named in keys {
            if let Some(at) = places.get(&named) {
                self.left_histories[*at].cleared |= cleared;
                continue;
            }
            places.insert(named.clone(), self.left_histories.len());
            let (profile_id, key) = named;
            self.left_histories.push(LeftHistory {
                profile_id,
                key,
                cleared,
            });
        }
        let mut newer: HashMap<(ProfileId, bool), usize> = HashMap::new();
        let mut kept: Vec<LeftHistory> = Vec::new();
        for row in self.left_histories.iter().rev() {
            let kind = (row.profile_id.clone(), row.cleared);
            let listed = newer.entry(kind).or_default();
            *listed += 1;
            let most = if row.cleared {
                MAX_CLEARED_HISTORIES
            } else {
                MAX_LEFT_HISTORIES
            };
            if *listed <= most {
                kept.push(row.clone());
            }
        }
        if kept.len() != self.left_histories.len() {
            kept.reverse();
            self.left_histories = kept.into();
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
    let named = |row: &LeftHistory| {
        let mut gone = gone.iter();
        gone.any(|(profile, key)| *profile == row.profile_id && *key == row.key)
    };
    if !state.closed.left_histories.iter().any(named) {
        return None;
    }
    let mut next = state.clone();
    let closed = Arc::make_mut(&mut next.closed);
    closed.left_histories.retain(|row| !named(row));
    Some(next)
}
