use std::collections::HashSet;

use ardia_state::ProfileId;
use ardia_state::history::{History, HistoryEntry, MAX_VISIT_TIMES};
use ardia_state::sync_engine::scope::{Adapter, ApplyRecords, ExtractContext, Extraction};
use ardia_state::sync_engine::{IndexMap, IndexSet, canonical};
use ardia_sync_protocol::history::history_since_ms;
use serde_json::Value;

use super::{
    ApplyPlan, HISTORY, extract_entries, floor_of, history_value, is_web_url, kept_visits,
    local_value, merged_state, merged_visit, near, record_id,
};
use crate::adapters::CycleContext;

pub(super) struct Before18490 {
    pub cx: CycleContext,
    pub now: i64,
}

impl Adapter for Before18490 {
    fn prefix(&self) -> &str {
        HISTORY
    }

    fn extract_uses_base(&self) -> bool {
        true
    }

    fn edited_at(&self, value: &Value) -> Option<i64> {
        history_value(Some(value)).map(|v| v.last_visit())
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        let state = self.cx.host.state();
        let history = state.history_of(&ProfileId::default_profile())?.clone();
        Some(extract_full(&history, self.now, cx))
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        _: &ApplyRecords,
    ) -> bool {
        let profile = ProfileId::default_profile();
        let state = self.cx.host.state();
        let history = state.history_of(&profile).unwrap().clone();
        let plan = plan_apply(&history, visible, changed, self.now).unwrap();
        self.cx
            .host
            .update_state(|state| (merged_state(state, &profile, &plan.updates), ()))
            .is_some()
    }
}

fn entry_value(
    key: &str,
    entry: &HistoryEntry,
    cx: &ExtractContext,
    outside: &impl Fn(i64) -> bool,
    ignored: &mut HashSet<String>,
) -> Value {
    let local = local_value(entry);
    let Some(base) = cx.base_json(key) else {
        return local.to_value();
    };
    let value = local.to_value();
    if canonical(&value) == base {
        if outside(local.last_visit()) && cx.state().base.contains_key(key) {
            ignored.insert(key.to_owned());
        }
        return value;
    }
    let known = history_value(serde_json::from_str(base).ok().as_ref());
    if known.as_ref().is_some_and(|v| outside(v.last_visit())) && cx.state().base.contains_key(key)
    {
        ignored.insert(key.to_owned());
    }
    merged_visit(local, known).to_value()
}

fn extract_full(history: &History, now: i64, cx: &ExtractContext) -> Extraction {
    let since = history_since_ms(now);
    let floor = floor_of(history);
    let outside = |last| last < since || floor.is_some_and(|f| last <= f);
    let mut ignored = HashSet::new();
    let (values, older) = extract_entries(history, now, |key, entry| {
        entry_value(key, entry, cx, &outside, &mut ignored)
    });
    for key in cx.base_keys(HISTORY) {
        if !values.contains_key(&key)
            && !older.contains(&key)
            && history_value(cx.base(&key).as_ref()).is_some_and(|v| outside(v.last_visit()))
        {
            ignored.insert(key);
        }
    }
    Extraction::of(values).ignoring(move |key| {
        older.contains(key) || ignored.contains(key) || !is_web_url(record_id(HISTORY, key))
    })
}

fn plan_apply(
    history: &History,
    visible: &IndexMap<String, Value>,
    changed: &IndexSet<String>,
    now: i64,
) -> Option<ApplyPlan> {
    let since = history_since_ms(now);
    let mut plan = ApplyPlan {
        add: Vec::new(),
        remove: Vec::new(),
        forget: Vec::new(),
        updates: IndexMap::new(),
    };
    for key in changed {
        let url = record_id(HISTORY, key);
        if !is_web_url(url) {
            continue;
        }
        let value = history_value(visible.get(key));
        if visible.contains_key(key) && value.is_none() {
            return None;
        }
        let old = history.get(url);
        match value {
            Some(v) => {
                let have = old.map(|o| o.visit_times.clone()).unwrap_or_default();
                let fresh: Vec<i64> = kept_visits(&v.vt)
                    .into_iter()
                    .filter(|t| *t >= since && !near(&have, *t))
                    .collect();
                if !fresh.is_empty() {
                    plan.add.push((url.to_owned(), v.t.clone(), fresh.clone()));
                }
                let mut times: Vec<i64> = have.iter().chain(fresh.iter()).copied().collect();
                times.sort_unstable();
                let times = times.split_off(times.len().saturating_sub(MAX_VISIT_TIMES));
                let Some(last) = times.last().copied() else {
                    continue;
                };
                let title = if v.t.is_empty() {
                    old.map(|o| o.title.clone()).unwrap_or_default()
                } else {
                    v.t.clone()
                };
                let visits =
                    (v.n.max(0.0).min(f64::from(u32::MAX)) as u32).max(old.map_or(0, |o| o.visits));
                plan.updates.insert(
                    url.to_owned(),
                    Some(HistoryEntry {
                        url: url.to_owned(),
                        title,
                        favicon: None,
                        visits,
                        last_visit: last,
                        visit_times: times,
                        earlier_visit: None,
                    }),
                );
            }
            None => {
                if old.is_some_and(|o| o.last_visit >= since) {
                    plan.remove.push(url.to_owned());
                    plan.updates.insert(url.to_owned(), None);
                }
            }
        }
    }
    Some(plan)
}
