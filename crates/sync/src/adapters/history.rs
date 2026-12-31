use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};
use state::closed::forget_deleted_pages;
use state::history::{History, HistoryEntry, MAX_ENTRIES, page_key};
use state::sync_engine::scope::{Adapter, ApplyRecords, ExtractContext, Extraction};
use state::sync_engine::{IndexMap, IndexSet};
use state::{BrowserState, ProfileId};

use super::{CycleContext, HISTORY, InTodaysNames, data_engine, record_id};
pub use sync_protocol::history::{
    HISTORY_WINDOW_MS as HISTORY_KEPT_MS, MAX_VISIT_TIMES as RECORD_VISIT_TIMES, SAME_VISIT_MS,
};
use sync_protocol::history::{
    history_since_ms, is_expired_ms, kept_visits_ms as kept_visits, near_ms as near,
    same_visits_ms as same_visits,
};
pub use sync_protocol::tabs::is_web_page_url;
use sync_protocol::tabs::is_web_url;

#[cfg(test)]
mod before_18490;
#[cfg(test)]
mod delete_calls_tests;
mod extract;
mod merge;
#[cfg(test)]
mod remote_visit_tests;
#[cfg(test)]
mod same_page_tests;

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryValue {
    pub t: String,
    pub n: f64,
    pub vt: Vec<i64>,
}

impl HistoryValue {
    pub fn to_value(&self) -> Value {
        json!({ "t": self.t, "n": state::json::js_number(self.n), "vt": self.vt })
    }

    fn last_visit(&self) -> i64 {
        self.vt.iter().copied().max().unwrap_or(0).max(0)
    }
}

pub fn history_value(value: Option<&Value>) -> Option<HistoryValue> {
    let v = value?.as_object()?;
    let t = v.get("t")?.as_str()?.to_owned();
    let n = v.get("n")?.as_f64()?;
    let vt = v
        .get("vt")?
        .as_array()?
        .iter()
        .map(|t| t.as_f64().map(|t| t as i64))
        .collect::<Option<Vec<i64>>>()?;
    Some(HistoryValue { t, n, vt })
}

pub fn expired(key: &str, value: &Value, now: i64) -> bool {
    if !key.starts_with(HISTORY) {
        return false;
    }
    history_value(Some(value)).is_some_and(|v| is_expired_ms(v.last_visit(), now))
}

pub fn local_value(entry: &HistoryEntry) -> HistoryValue {
    let vt = if entry.visit_times.is_empty() {
        vec![entry.last_visit]
    } else {
        entry.visit_times.clone()
    };
    HistoryValue {
        t: entry.title.clone(),
        n: f64::from(entry.visits),
        vt,
    }
}

pub fn visit_of(entry: &HistoryEntry, known: Option<HistoryValue>) -> HistoryValue {
    merged_visit(local_value(entry), known)
}

fn merged_visit(local: HistoryValue, known: Option<HistoryValue>) -> HistoryValue {
    match known {
        Some(known)
            if same_visits(&local.vt, &known.vt)
                || local.vt.iter().all(|t| near(&known.vt, *t)) =>
        {
            known
        }
        _ => local,
    }
}

pub struct HistoryAdapter {
    cx: CycleContext,
    profile: ProfileId,
    #[cfg(test)]
    reference: bool,
    #[cfg(test)]
    clock: Option<Arc<dyn Fn() -> i64 + Send + Sync>>,
}

impl HistoryAdapter {
    pub(crate) fn new(cx: CycleContext, profile: ProfileId) -> Self {
        Self {
            cx,
            profile,
            #[cfg(test)]
            reference: false,
            #[cfg(test)]
            clock: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_clock(mut self, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.clock = Some(clock);
        self
    }

    fn now(&self) -> i64 {
        #[cfg(test)]
        if let Some(clock) = &self.clock {
            return clock();
        }
        state::store::now_ms()
    }

    fn ready_history(&self) -> Option<Arc<History>> {
        if !data_engine::history_ready(&self.cx, &self.profile) {
            return None;
        }
        let state = self.cx.view.profile_view(&self.profile)?;
        let history = state.history_of(&self.profile)?;
        let current = self.cx.host.state();
        Arc::ptr_eq(history, current.history_of(&self.profile)?).then(|| history.clone())
    }

    fn install(&self, plan: &ApplyPlan) -> bool {
        let syncs = |profile: &ProfileId| {
            let doc = self.cx.doc.lock();
            let linked = doc.profiles.get(profile.as_str());
            linked.is_some_and(|link| link.enabled) && doc.types.get("tabs") == Some(&true)
        };
        let host = &self.cx.host;
        host.update_state(|state| (applied_state(state, &self.profile, plan, &syncs), ()))
            .is_some()
    }
}

pub fn adapter(cx: &CycleContext, profile: &ProfileId) -> Box<dyn Adapter> {
    Box::new(InTodaysNames(HistoryAdapter::new(
        cx.clone(),
        profile.clone(),
    )))
}

fn floor_of(history: &History) -> Option<i64> {
    (history.len() >= MAX_ENTRIES)
        .then(|| history.entries().map(|e| e.last_visit).min().unwrap_or(0))
}

pub fn extract_values(
    history: &History,
    now: i64,
    base: &dyn Fn(&str) -> Option<Value>,
) -> (IndexMap<String, Value>, HashSet<String>, Option<i64>) {
    let (values, older) = extract_entries(history, now, |key, entry| {
        visit_of(entry, history_value(base(key).as_ref())).to_value()
    });
    (values, older, floor_of(history))
}

fn extract_entries(
    history: &History,
    now: i64,
    mut value: impl FnMut(&str, &HistoryEntry) -> Value,
) -> (IndexMap<String, Value>, HashSet<String>) {
    let since = history_since_ms(now);
    let mut values = IndexMap::with_capacity(history.len());
    let mut older = HashSet::new();
    for entry in history.entries() {
        if !is_web_url(&entry.url) {
            continue;
        }
        let key = format!("{HISTORY}{}", entry.url);
        if entry.last_visit < since {
            older.insert(key);
            continue;
        }
        let visit = value(&key, entry);
        values.insert(key, visit);
    }
    (values, older)
}

const ENGINE_BATCH: usize = 128;

impl Adapter for HistoryAdapter {
    fn prefix(&self) -> &str {
        HISTORY
    }

    fn accepts_single_upsert(&self) -> bool {
        #[cfg(test)]
        {
            !self.reference
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    fn extract_uses_base(&self) -> bool {
        true
    }

    fn extracts_only_from(&self) -> Option<u64> {
        let state = self.cx.view.profile_view(&self.profile)?;
        let day = self.now() / 86_400_000;
        state
            .history_of(&self.profile)
            .map(|h| extract::source_of(&self.cx.memory, &self.profile, h, day))
    }

    fn edited_at(&self, value: &Value) -> Option<i64> {
        history_value(Some(value)).map(|v| v.last_visit())
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        let history = self.ready_history()?;
        let now = self.now();
        let extraction =
            extract::extract_for_adapter(&self.cx.memory, &self.profile, history, now, cx);
        #[cfg(test)]
        remote_visit_tests::note_extraction(cx, &extraction);
        Some(extraction)
    }

    fn apply_waits(&self) -> bool {
        data_engine::writes_wait(&self.cx, &self.profile, "history")
            || self.ready_history().is_none()
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        records: &ApplyRecords,
    ) -> bool {
        let Some(history) = self.ready_history() else {
            return false;
        };
        #[cfg(test)]
        remote_visit_tests::WORK.update(|n| n + visible.len());
        let mut with_alias;
        let visible = if changed.len() == 1
            && let Some(key) = changed.first()
            && visible.contains_key(key)
            && let Some(old) = history.get(record_id(HISTORY, key))
            && old.url != record_id(HISTORY, key)
            && let alias = format!("{HISTORY}{}", old.url)
            && !visible.contains_key(&alias)
            && let Some(record) = records.record(&alias)
            && !record.v.is_null()
        {
            with_alias = visible.clone();
            with_alias.insert(alias, super::from_legacy(&record.v));
            &with_alias
        } else {
            visible
        };
        let Some(mut plan) = plan_apply(&history, visible, changed, self.now()) else {
            return false;
        };
        name_every_address(&mut plan.remove, records);
        leave_out_moved(&mut plan.forget, visible, records);
        if plan.updates.is_empty() && plan.forget.is_empty() {
            return true;
        }
        for batch in plan.add.chunks(ENGINE_BATCH) {
            let pages: Vec<Value> = batch
                .iter()
                .map(|(u, t, v)| json!({ "u": u, "t": t, "v": v }))
                .collect();
            let added = data_engine::call(
                &self.cx,
                &self.profile,
                "ac_history_add",
                json!({ "pages": pages, "toleranceMs": SAME_VISIT_MS }),
            );
            if added.is_none() {
                log::warn!("[sync] the engine didn't take synced history visits");
                return false;
            }
        }
        let incoming = plan
            .updates
            .values()
            .flatten()
            .map(|entry| entry.url.as_str());
        plan.remove = state::history::engine_deletions(Some(&history), &plan.remove, incoming);
        let removed = whole_pages(&plan.remove).into_iter().all(|urls| {
            let args = json!({ "urls": urls });
            data_engine::call(&self.cx, &self.profile, "ac_history_delete_urls", args).is_some()
        });
        if !removed {
            log::warn!("[sync] the engine didn't remove synced history pages");
            plan.updates.clear();
        }
        let installed = self.install(&plan);
        if installed {
            let entries = plan.updates.values().flatten();
            extract::note_accepted(&self.cx.memory, &self.profile, records, entries);
        }
        installed && removed
    }
}

#[derive(Default)]
pub struct ApplyPlan {
    pub add: Vec<(String, String, Vec<i64>)>,
    pub remove: Vec<String>,
    pub forget: Vec<String>,
    pub updates: IndexMap<String, Option<HistoryEntry>>,
}

type Page<'a> = (&'a str, &'a str);

fn name_every_address(removed: &mut Vec<String>, records: &ApplyRecords) {
    if removed.is_empty() {
        return;
    }
    let pages: HashSet<Page> = removed.iter().map(|url| page_key(url)).collect();
    let known = records.state().records.keys();
    let mut addresses: IndexSet<String> = known
        .filter_map(|key| key.strip_prefix(HISTORY))
        .filter(|url| is_web_url(url) && pages.contains(&page_key(url)))
        .map(str::to_owned)
        .collect();
    addresses.extend(removed.iter().cloned());
    let others: Vec<String> = addresses
        .iter()
        .filter_map(|url| with_other_slash(url))
        .collect();
    addresses.extend(others);
    *removed = addresses.into_iter().collect();
}

fn whole_pages(urls: &[String]) -> Vec<Vec<String>> {
    let mut pages: IndexMap<Page, Vec<String>> = IndexMap::default();
    for url in urls {
        pages.entry(page_key(url)).or_default().push(url.clone());
    }
    let mut calls: Vec<Vec<String>> = Vec::new();
    for page in pages.into_values() {
        match calls.last_mut() {
            Some(call) if call.len() + page.len() <= ENGINE_BATCH => call.extend(page),
            _ => calls.push(page),
        }
    }
    calls
}

fn leave_out_moved(
    forget: &mut Vec<String>,
    visible: &IndexMap<String, Value>,
    records: &ApplyRecords,
) {
    if forget.is_empty() {
        return;
    }
    let sender = |key: &str| records.record(key).map(|record| record.o.0.as_str());
    let mut live: HashMap<Page, Vec<_>> = forget
        .iter()
        .map(|url| (page_key(url), Vec::new()))
        .collect();
    for (key, value) in visible {
        if let Some(addresses) = live.get_mut(&page_key(record_id(HISTORY, key)))
            && let Some(value) = history_value(Some(value))
        {
            addresses.push((sender(key), value.vt));
        }
    }
    let kept: Vec<String> = forget
        .iter()
        .filter(|url| {
            let key = format!("{HISTORY}{url}");
            let Some(before) = history_value(records.base(&key).as_ref()) else {
                return true;
            };
            !live[&page_key(url)].iter().any(|(from, visits)| {
                *from == sender(&key) && before.vt.iter().any(|at| near(visits, *at))
            })
        })
        .cloned()
        .collect();
    *forget = kept;
}

fn with_other_slash(url: &str) -> Option<String> {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let (path, rest) = url.split_at(end);
    let other = match path.strip_suffix('/') {
        Some(path) => format!("{path}{rest}"),
        None => format!("{path}/{rest}"),
    };
    (is_web_url(&other) && page_key(&other) == page_key(url)).then_some(other)
}

fn still_live<'a>(
    visible: &'a IndexMap<String, Value>,
    deleted: &[&'a str],
) -> HashMap<Page<'a>, (i64, &'a str)> {
    let pages: HashSet<Page> = deleted.iter().map(|url| page_key(url)).collect();
    let mut live = HashMap::new();
    if pages.is_empty() {
        return live;
    }
    for (key, value) in visible {
        let url = record_id(HISTORY, key);
        let page = page_key(url);
        if !pages.contains(&page) {
            continue;
        }
        if let Some(value) = history_value(Some(value)) {
            let found = (value.last_visit(), url);
            let best = live.entry(page).or_insert(found);
            *best = found.min(*best);
        }
    }
    live
}

pub fn plan_apply(
    history: &History,
    visible: &IndexMap<String, Value>,
    changed: &IndexSet<String>,
    now: i64,
) -> Option<ApplyPlan> {
    let since = history_since_ms(now);
    let mut plan = ApplyPlan::default();
    let visited_at = |url: &str| {
        let value = history_value(visible.get(&format!("{HISTORY}{url}")))?;
        Some(value.last_visit())
    };
    let mut listed: HashMap<Page, HistoryEntry> = HashMap::new();
    let mut deleted = Vec::new();
    for key in changed {
        let url = record_id(HISTORY, key);
        if !is_web_url(url) {
            continue;
        }
        let value = history_value(visible.get(key));
        if visible.contains_key(key) && value.is_none() {
            return None;
        }
        let kept = history.get(url);
        let Some(v) = value else {
            deleted.push(url);
            continue;
        };
        let old = listed.get(&page_key(url)).or(kept);
        let have = old.map(|o| o.visit_times.clone()).unwrap_or_default();
        let remembered = old.and_then(|o| o.earlier_visit);
        let known: Vec<i64> = have.iter().copied().chain(remembered).collect();
        let fresh: Vec<i64> = kept_visits(&v.vt)
            .into_iter()
            .filter(|t| *t >= since && !near(&known, *t))
            .collect();
        if !fresh.is_empty() {
            plan.add.push((url.to_owned(), v.t.clone(), fresh.clone()));
        }
        let mut times: Vec<i64> = have.iter().chain(fresh.iter()).copied().collect();
        times.sort_unstable();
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
        let address = old
            .filter(|o| {
                let at = visited_at(&o.url).unwrap_or(o.last_visit);
                (at, o.url.as_str()) < (v.last_visit(), url)
            })
            .map_or(url, |o| &o.url)
            .to_owned();
        for replaced in [old, kept].into_iter().flatten() {
            if replaced.url != address {
                plan.updates.shift_remove(&replaced.url);
            }
        }
        if let Some(kept) = kept.filter(|kept| kept.url != address) {
            plan.updates.insert(kept.url.clone(), None);
        }
        let mut entry = HistoryEntry {
            url: address.clone(),
            title,
            favicon: old.and_then(|o| o.favicon.clone()),
            visits,
            last_visit: last,
            visit_times: times,
            earlier_visit: old.and_then(|o| o.earlier_visit),
        };
        entry.keep_newest_visits();
        listed.insert(page_key(url), entry.clone());
        plan.updates.insert(address, Some(entry));
    }
    let live = still_live(visible, &deleted);
    for url in deleted {
        let Some(kept) = listed.get(&page_key(url)).or_else(|| history.get(url)) else {
            continue;
        };
        if kept.last_visit >= since {
            plan.forget.push(url.to_owned());
        }
        if let Some((_, address)) = live.get(&page_key(url)) {
            if kept.url == url {
                let mut entry = kept.clone();
                entry.url = (*address).to_owned();
                plan.updates.insert(kept.url.clone(), None);
                plan.updates.insert(entry.url.clone(), Some(entry));
            }
        } else if kept.last_visit >= since {
            plan.remove.push(url.to_owned());
            if kept.url != url {
                plan.remove.push(kept.url.clone());
            }
            plan.updates.insert(kept.url.clone(), None);
        }
    }
    Some(plan)
}

pub fn applied_state(
    state: &BrowserState,
    profile: &ProfileId,
    plan: &ApplyPlan,
    open_tabs_sync: &dyn Fn(&ProfileId) -> bool,
) -> Option<BrowserState> {
    let merged = merged_state(state, profile, &plan.updates);
    let changed = merged.is_some();
    let mut next = merged.unwrap_or_else(|| state.clone());
    let forgot = forget_deleted_pages(&mut next, profile, &plan.forget, open_tabs_sync);
    (changed || forgot).then_some(next)
}

pub fn merged_state(
    state: &BrowserState,
    profile: &ProfileId,
    updates: &IndexMap<String, Option<HistoryEntry>>,
) -> Option<BrowserState> {
    let engine = state.engine_profile(profile);
    let current = state.history.get(&engine).cloned().unwrap_or_default();
    let merged = merge::merged_history(&current, updates)?;
    let mut next = state.clone();
    Arc::make_mut(&mut next.history).insert(engine, Arc::new(merged));
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_engine::fake;
    use crate::adapters::tests_support::{MemoryTransport, joined, run_cycle};
    use state::sync_engine::scope::ScopeState;

    pub(super) fn entry(url: &str, title: &str, times: &[i64]) -> HistoryEntry {
        HistoryEntry {
            url: url.into(),
            title: title.into(),
            favicon: None,
            visits: times.len() as u32,
            last_visit: *times.last().unwrap(),
            visit_times: times.to_vec(),
            earlier_visit: None,
        }
    }

    fn state_with(entries: Vec<HistoryEntry>) -> BrowserState {
        let mut state = BrowserState::default();
        let engine = state.engine_profile(&ProfileId::default_profile());
        Arc::make_mut(&mut state.history).insert(engine, Arc::new(History::from_entries(entries)));
        state
    }

    fn cycle(transport: &MemoryTransport, cx: &CycleContext, scope: &mut ScopeState, device: &str) {
        run_cycle(
            transport,
            "p:x",
            scope,
            device,
            vec![adapter(cx, &ProfileId::default_profile())],
        );
    }

    #[test]
    fn a_page_deleted_elsewhere_leaves_the_closed_tabs_and_one_that_aged_out_stays() {
        let now = state::store::now_ms();
        let (gone, aged) = ("https://gone.example/", "https://aged.example/");
        let history = [
            entry(gone, "", &[now]),
            entry(aged, "", &[now - HISTORY_KEPT_MS - 1]),
        ];
        let with = |entries: Vec<HistoryEntry>| {
            let mut state = state_with(entries);
            Arc::make_mut(&mut state.closed).tabs = [gone, aged]
                .map(|url| {
                    serde_json::from_value(json!({
                        "id": url, "closedAt": now, "tab": { "url": url, "profileId": "default" }
                    }))
                    .unwrap()
                })
                .to_vec()
                .into();
            state
        };
        let profile = ProfileId::default_profile();
        let changed: IndexSet<String> = [gone, aged]
            .map(|url| format!("{HISTORY}{url}"))
            .into_iter()
            .collect();
        let known = History::from_entries(history.clone());
        let plan = plan_apply(&known, &IndexMap::new(), &changed, now).unwrap();
        for entries in [history.to_vec(), Vec::new()] {
            let next = applied_state(&with(entries), &profile, &plan, &|_| true).unwrap();
            assert_eq!(next.closed.tabs.len(), 1);
            assert_eq!(next.closed.tabs[0].tab.url, aged);
            assert!(applied_state(&next, &profile, &plan, &|_| true).is_none());
        }
    }

    #[test]
    fn a_shared_deletion_keeps_recently_cleaned_only_for_the_profile_that_syncs() {
        let now = state::store::now_ms();
        let gone = "https://gone.example/";
        let mut state = BrowserState::default();
        for (id, data) in [("default", None), ("work", Some("default"))] {
            let profile = json!({ "id": id, "name": id, "syncTabs": true, "dataId": data });
            let cleaned = json!({
                "id": id, "closedAt": now, "tab": { "url": gone, "profileId": id }
            });
            Arc::make_mut(&mut state.profiles).insert(
                ProfileId::new(id),
                Arc::new(serde_json::from_value(profile).unwrap()),
            );
            let closed = Arc::make_mut(&mut state.closed);
            closed
                .cleaned_tabs
                .push(serde_json::from_value(cleaned).unwrap());
        }
        let engine = state.engine_profile(&ProfileId::new("work"));
        assert_eq!(engine, state.engine_profile(&ProfileId::default_profile()));
        let visited = History::from_entries([entry(gone, "", &[now])]);
        Arc::make_mut(&mut state.history).insert(engine, Arc::new(visited));
        let (cx, _engine) = fake::context(state, "AAAA");
        for (id, enabled) in [("default", true), ("work", false)] {
            let link = state::sync::ProfileLink {
                sync_id: id.into(),
                enabled,
                extra: Default::default(),
            };
            cx.doc.lock().profiles.insert(id.into(), link);
        }
        let mut history = HistoryAdapter::new(cx, ProfileId::default_profile());
        let changed = [format!("{HISTORY}{gone}")].into_iter().collect();
        let scope = ScopeState::default();
        let records = ApplyRecords::new(&scope, now, 0, false, &|| false);
        assert!(history.apply(&IndexMap::new(), &changed, &records));
        let left = history.cx.host.state().closed.cleaned_tabs.clone();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].tab.profile_id, ProfileId::default_profile());
    }

    #[test]
    fn history_writes_bound_both_engine_calls_without_dropping_the_tail() {
        let now = state::store::now_ms();
        let (cx, engine) = fake::context(state_with(vec![]), "AAAA");
        let mut history = HistoryAdapter::new(cx, ProfileId::default_profile());
        let visible: IndexMap<_, _> = (0..257)
            .map(|i| {
                (
                    format!("h:https://example.org/{i}"),
                    json!({"t":"Page","n":1,"vt":[now]}),
                )
            })
            .collect();
        let changed = visible.keys().cloned().collect();
        let scope = ScopeState::default();
        let records = ApplyRecords::new(&scope, now, 0, false, &|| false);
        assert!(history.apply(&visible, &changed, &records));
        assert!(history.apply(&IndexMap::new(), &changed, &records));
        for (service, key, expected) in [
            ("ac_history_add", "pages", vec![128, 128, 1]),
            (
                "ac_history_delete_urls",
                "urls",
                vec![128, 128, 128, 128, 2],
            ),
        ] {
            let sizes: Vec<_> = engine
                .calls
                .lock()
                .iter()
                .filter(|(name, _)| name == service)
                .map(|(_, args)| args[key].as_array().unwrap().len())
                .collect();
            assert_eq!(sizes, expected);
        }
    }

    #[test]
    fn values_match_the_old_shape_and_keep_known_records() {
        let now = state::store::now_ms();
        let h = History::from_entries(vec![
            entry("https://a.com/", "A", &[now - 10, now - 5]),
            entry("ardia://settings", "S", &[now]),
            entry("file:///Users/ann/Taxes.pdf", "T", &[now]),
            entry("https://old.com/", "O", &[now - HISTORY_KEPT_MS - 5]),
        ]);
        let (values, older, _) = extract_values(&h, now, &|_| None);
        assert_eq!(
            values.get("h:https://a.com/"),
            Some(&json!({ "t": "A", "n": 2, "vt": [now - 10, now - 5] }))
        );
        assert_eq!(values.len(), 1);
        assert!(older.contains("h:https://old.com/"));
        let known = json!({ "t": "A", "n": 9, "vt": [now - 20, now - 10, now - 5] });
        let (values, _, _) = extract_values(&h, now, &|_| Some(known.clone()));
        assert_eq!(values["h:https://a.com/"], known);
        assert!(expired("h:x", &json!({ "t": "", "n": 1, "vt": [1] }), now));
        assert!(!expired(
            "bm:x",
            &json!({ "t": "", "n": 1, "vt": [1] }),
            now
        ));
    }

    #[test]
    fn two_macs_end_with_the_union_of_their_visits() {
        let now = state::store::now_ms();
        let transport = MemoryTransport::default();
        let (a, engine_a) = fake::context(
            state_with(vec![entry("https://a.com/", "A", &[now - 100])]),
            "AAAA",
        );
        let (b, _) = fake::context(
            state_with(vec![
                entry("https://a.com/", "A", &[now - 50]),
                entry("https://b.com/", "B", &[now - 40]),
            ]),
            "BBBB",
        );
        let profile = ProfileId::default_profile();
        let mut sa = joined();
        let mut sb = joined();
        cycle(&transport, &a, &mut sa, "AAAA");
        cycle(&transport, &b, &mut sb, "BBBB");
        cycle(&transport, &a, &mut sa, "AAAA");
        let state = a.host.state();
        let ha = state.history_of(&profile).unwrap();
        assert_eq!(
            ha.get("https://a.com/").unwrap().visit_times,
            vec![now - 100, now - 50]
        );
        assert!(ha.get("https://b.com/").is_some());
        assert!(engine_a.names().contains(&"ac_history_add".to_owned()));
        cycle(&transport, &a, &mut sa, "AAAA");
        cycle(&transport, &b, &mut sb, "BBBB");
        assert_eq!(
            sa.records["h:https://a.com/"],
            sb.records["h:https://a.com/"]
        );
        let hb = b.host.state();
        assert_eq!(
            hb.history_of(&profile)
                .unwrap()
                .get("https://a.com/")
                .unwrap()
                .visit_times,
            vec![now - 100, now - 50]
        );
    }

    #[test]
    fn a_local_file_visit_never_leaves_arrives_or_deletes() {
        let now = state::store::now_ms();
        let transport = MemoryTransport::default();
        let (ours, theirs) = ("file:///Users/ann/Taxes.pdf", "file:///Users/bo/Notes.txt");
        let visit = json!({ "t": "", "n": 1, "vt": [now - 50] });
        let key = |url: &str| format!("{HISTORY}{url}");
        transport.inject("p:x", "CCCC", vec![(&key(theirs), visit)]);
        transport.inject("p:x", "CCCC", vec![(&key(ours), Value::Null)]);
        let history = vec![
            entry(ours, "", &[now - 50]),
            entry("https://a.com/", "A", &[now - 40]),
        ];
        let (a, _) = fake::context(state_with(history), "AAAA");
        let mut sa = joined();
        cycle(&transport, &a, &mut sa, "AAAA");
        cycle(&transport, &a, &mut sa, "AAAA");
        let state = a.host.state();
        let kept = state.history_of(&ProfileId::default_profile()).unwrap();
        assert!(kept.get(ours).is_some(), "a deletion elsewhere leaves it");
        assert!(
            kept.get(theirs).is_none(),
            "another device's path isn't added"
        );
        let sent: Vec<String> = transport
            .all_ops()
            .into_iter()
            .filter(|(k, v)| !v.is_null() && !k.contains("/bo/"))
            .map(|(k, _)| k)
            .collect();
        assert_eq!(sent, [key("https://a.com/")]);
    }

    #[test]
    fn a_failed_engine_write_keeps_the_history_change_pending() {
        let now = state::store::now_ms();
        let transport = MemoryTransport::default();
        let (a, engine_a) = fake::context(
            state_with(vec![entry("https://a.com/", "A", &[now - 100])]),
            "AAAA",
        );
        let (b, _) = fake::context(
            state_with(vec![entry("https://b.com/", "B", &[now - 40])]),
            "BBBB",
        );
        let profile = ProfileId::default_profile();
        let mut sa = joined();
        let mut sb = joined();
        cycle(&transport, &a, &mut sa, "AAAA");
        cycle(&transport, &b, &mut sb, "BBBB");
        engine_a.failing.lock().push("ac_history_add".into());
        cycle(&transport, &a, &mut sa, "AAAA");
        assert!(
            a.host
                .state()
                .history_of(&profile)
                .unwrap()
                .get("https://b.com/")
                .is_none(),
            "history the engine refused isn't shown as synced"
        );
        assert!(
            sa.base.get("h:https://b.com/").is_none(),
            "a refused write doesn't advance the base"
        );
        engine_a.failing.lock().clear();
        cycle(&transport, &a, &mut sa, "AAAA");
        assert!(
            a.host
                .state()
                .history_of(&profile)
                .unwrap()
                .get("https://b.com/")
                .is_some()
        );
        assert!(sa.base.get("h:https://b.com/").is_some());
    }

    #[test]
    fn history_for_a_profile_the_engine_hasnt_opened_waits_untried_and_lands_once_it_opens() {
        let now = state::store::now_ms();
        let transport = MemoryTransport::default();
        let (a, engine_a) = fake::context(
            state_with(vec![entry("https://a.com/", "A", &[now - 100])]),
            "AAAA",
        );
        let (b, _) = fake::context(
            state_with(vec![entry("https://b.com/", "B", &[now - 40])]),
            "BBBB",
        );
        let profile = ProfileId::default_profile();
        let mut sa = joined();
        let mut sb = joined();
        cycle(&transport, &a, &mut sa, "AAAA");
        cycle(&transport, &b, &mut sb, "BBBB");
        engine_a.closed.lock().push(profile.clone());
        engine_a.calls.lock().clear();
        for _ in 0..3 {
            cycle(&transport, &a, &mut sa, "AAAA");
        }
        assert!(
            !engine_a.names().iter().any(|name| name == "ac_history_add"),
            "nothing is written into a profile the engine hasn't opened"
        );
        assert!(sa.unapplied.iter().any(|key| key == "h:https://b.com/"));
        assert!(sa.base.get("h:https://b.com/").is_none());
        engine_a.closed.lock().clear();
        cycle(&transport, &a, &mut sa, "AAAA");
        assert!(
            a.host
                .state()
                .history_of(&profile)
                .unwrap()
                .get("https://b.com/")
                .is_some(),
            "the waiting visit lands once the profile opens"
        );
        assert!(sa.base.get("h:https://b.com/").is_some());
    }

    #[test]
    fn unloaded_history_publishes_and_deletes_nothing() {
        let (cx, _) = fake::context(BrowserState::default(), "AAAA");
        let profile = ProfileId::default_profile();
        let mut state = ScopeState::default();
        state.put_base(
            "h:https://a.com/",
            "{\"n\":1,\"t\":\"A\",\"vt\":[5]}".into(),
        );
        let mut adapter = adapter(&cx, &profile);
        let ecx = ExtractContext::new(&state, 0);
        assert!(adapter.extract(&ecx).is_none());
    }

    #[test]
    fn visits_shortly_after_applying_remote_history_still_sync() {
        use state::sync_engine::Clock;
        use state::sync_engine::scope::{ScopeOptions, SyncScopeArgs, sync_scope};

        let now = 1_750_000_000_000;
        let time: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || now);
        let profile = ProfileId::default_profile();
        let sync_real = |transport: &MemoryTransport,
                         cx: &CycleContext,
                         scope: &mut ScopeState,
                         device: &str| {
            let mut clock = Clock::with_clock(device, None, time.clone());
            for record in scope.records.values() {
                clock.observe(&record.h);
            }
            let adapter = HistoryAdapter::new(cx.clone(), profile.clone()).with_clock(time.clone());
            let options = ScopeOptions {
                persist_applying: Some(Box::new(|_| Ok(()))),
                monotonic: || 1_000.0,
                through_sleep: &|| 1_000,
                ..ScopeOptions::default()
            };
            sync_scope(SyncScopeArgs {
                scope: "p:x",
                state: scope,
                transport,
                adapters: &mut [Box::new(InTodaysNames(adapter))],
                clock: &mut clock,
                device,
                now: &*time,
                options,
            })
            .expect("the cycle runs");
        };
        for count in 1..=4 {
            let transport = MemoryTransport::default();
            let (a, _) = fake::context(
                state_with(vec![entry("https://from-a.example/", "A", &[now - 100])]),
                "AAAA",
            );
            let (b, _) = fake::context(state_with(vec![]), "BBBB");
            let mut sa = joined();
            let mut sb = joined();
            sync_real(&transport, &a, &mut sa, "AAAA");
            sync_real(&transport, &b, &mut sb, "BBBB");
            assert!(sb.applying.is_some());
            sync_real(&transport, &b, &mut sb, "BBBB");
            assert!(sb.applying.is_some());
            for i in 0..count {
                let url = format!("https://new-{count}-{i}.example/");
                b.host.update_state(|state| {
                    let mut next = state.clone();
                    let engine = next.engine_profile(&profile);
                    let mut hist = (**next.history.get(&engine).unwrap()).clone();
                    hist.record_visit(&url, "New", None, now + i64::from(i));
                    Arc::make_mut(&mut next.history).insert(engine, Arc::new(hist));
                    (Some(next), ())
                });
            }
            for _ in 0..3 {
                sync_real(&transport, &b, &mut sb, "BBBB");
                sync_real(&transport, &a, &mut sa, "AAAA");
            }
            let ha = a.host.state().history_of(&profile).unwrap().clone();
            for i in 0..count {
                let url = format!("https://new-{count}-{i}.example/");
                assert!(
                    ha.get(&url).is_some(),
                    "visit {i} of {count} never reached device A"
                );
            }
        }
    }
}
