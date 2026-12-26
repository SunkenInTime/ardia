use super::{ClosedLists, HistoryKeys, MAX_CLOSED_TABS};
use crate::ids::ProfileId;
use crate::json;
use crate::state::BrowserState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftHistory {
    pub profile_id: ProfileId,
    pub key: String,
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

    pub(crate) fn push_left_histories(&mut self, keys: HistoryKeys) {
        for (profile_id, key) in keys {
            let row = LeftHistory { profile_id, key };
            if !self.left_histories.contains(&row) {
                self.left_histories.push(row);
            }
        }
        let mut newer: HashMap<ProfileId, usize> = HashMap::new();
        let mut kept: Vec<LeftHistory> = Vec::new();
        for row in self.left_histories.iter().rev() {
            let listed = newer.entry(row.profile_id.clone()).or_default();
            *listed += 1;
            if *listed <= MAX_CLOSED_TABS {
                kept.push(row.clone());
            }
        }
        if kept.len() != self.left_histories.len() {
            kept.reverse();
            self.left_histories = kept.into();
        }
    }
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
