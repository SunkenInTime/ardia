use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

use engine::{EngineResult, ServiceEvent, Services};
use serde::Deserialize;
use serde_json::Value;
use state::actions::Action;
use state::history::{History, HistoryEntry, MAX_ENTRIES, MAX_VISIT_TIMES, earliest, same_entry};
use state::store::ReplaceLibraryOutcome;
use state::{BrowserState, ProfileId};

use crate::coordinator::AppCoordinator;

pub use sync::adapters::history::is_web_page_url;

#[derive(Deserialize)]
struct WireHistoryReply {
    entries: Vec<WireHistoryRow>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireHistoryRow {
    u: String,
    t: String,
    n: Option<u64>,
    v: Vec<f64>,
}

impl WireHistoryRow {
    fn into_entry(self) -> Option<HistoryEntry> {
        if self.u.is_empty() || !is_web_page_url(&self.u) {
            return None;
        }
        let visit_times: Vec<i64> = self
            .v
            .into_iter()
            .filter(|at| at.is_finite() && *at > 0.0)
            .map(|at| at as i64)
            .collect();
        let mut entry = HistoryEntry {
            url: self.u,
            title: self.t,
            favicon: None,
            visits: self.n.map_or(visit_times.len() as u32, |n| {
                n.min(u64::from(u32::MAX)) as u32
            }),
            last_visit: visit_times.last().copied().unwrap_or(0),
            visit_times,
            earlier_visit: None,
        };
        entry.keep_newest_visits();
        Some(entry)
    }
}

pub fn engine_entries(answer: &Value) -> Vec<HistoryEntry> {
    answer
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ENTRIES)
        .filter_map(|row| {
            WireHistoryRow {
                u: row.get("u")?.as_str()?.to_owned(),
                t: row
                    .get("t")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                n: row.get("n").and_then(Value::as_u64),
                v: row
                    .get("v")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_f64)
                    .collect(),
            }
            .into_entry()
        })
        .collect()
}

fn decode_history(raw: &str) -> EngineResult<Vec<HistoryEntry>> {
    match serde_json::from_str::<WireHistoryReply>(raw) {
        Ok(reply) => Ok(reply
            .entries
            .into_iter()
            .take(MAX_ENTRIES)
            .filter_map(WireHistoryRow::into_entry)
            .collect()),
        Err(_) => engine::services::parse_service_reply("ac_history_query", Some(raw))
            .map(|answer| engine_entries(&answer)),
    }
}

fn merge_history_entry(existing: &mut HistoryEntry, incoming: HistoryEntry) {
    let mut visit_times = std::mem::take(&mut existing.visit_times);
    visit_times.extend(incoming.visit_times);
    visit_times.sort_unstable();
    visit_times.dedup();
    existing.visit_times = visit_times;
    existing.earlier_visit = earliest([existing.earlier_visit, incoming.earlier_visit]);
    existing.keep_newest_visits();
    existing.visits = existing
        .visits
        .max(incoming.visits)
        .max(u32::try_from(existing.visit_times.len()).unwrap_or(u32::MAX));
    if incoming.last_visit > existing.last_visit {
        existing.url = incoming.url;
        existing.last_visit = incoming.last_visit;
        if !incoming.title.is_empty() {
            existing.title = incoming.title;
        }
        if incoming.favicon.is_some() {
            existing.favicon = incoming.favicon;
        }
    } else {
        if existing.title.is_empty() && !incoming.title.is_empty() {
            existing.title = incoming.title;
        }
        if existing.favicon.is_none() && incoming.favicon.is_some() {
            existing.favicon = incoming.favicon;
        }
    }
}

pub fn merged_history<'a>(
    engine: Vec<HistoryEntry>,
    kept: impl IntoIterator<Item = &'a HistoryEntry>,
) -> Vec<HistoryEntry> {
    let mut by_page: HashMap<String, HistoryEntry> = HashMap::with_capacity(engine.len());
    for entry in engine.into_iter().chain(kept.into_iter().cloned()) {
        let key = state::omnibox::suggest::page_key(&entry.url);
        match by_page.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut occupied) => {
                merge_history_entry(occupied.get_mut(), entry);
            }
            std::collections::hash_map::Entry::Vacant(vacant) => {
                vacant.insert(entry);
            }
        }
    }
    let mut list: Vec<HistoryEntry> = by_page.into_values().collect();
    list.sort_by_key(|entry| std::cmp::Reverse(entry.last_visit));
    list
}

pub(crate) fn event_profile_folder(event: &ServiceEvent) -> &str {
    let named = event
        .payload
        .get("profile")
        .and_then(Value::as_str)
        .or(event.profile.as_deref())
        .unwrap_or_default();
    let trimmed = named.trim_end_matches(['/', '\\']);
    let folder = trimmed
        .rsplit_once(['/', '\\'])
        .map_or(trimmed, |(_, folder)| folder);
    if folder.is_empty() { "Default" } else { folder }
}

fn owners_of(state: &BrowserState, event_folder: &str) -> Vec<ProfileId> {
    let canonical = crate::reconcile::chromium_profile_folder(event_folder);
    state
        .profile_order
        .iter()
        .filter(|profile| {
            !profile.is_incognito()
                && crate::reconcile::canonical_profile_folder(state, profile) == canonical
        })
        .cloned()
        .collect()
}

#[cfg(test)]
fn owner_of(state: &BrowserState, event_folder: &str) -> Option<ProfileId> {
    owners_of(state, event_folder).into_iter().next()
}

fn build_history(raw: Vec<u8>, expected: Option<&History>) -> EngineResult<Arc<History>> {
    let entries = decode_history(&String::from_utf8_lossy(&raw))?;
    drop(raw);
    let kept = expected.into_iter().flat_map(History::entries);
    Ok(Arc::new(History::from_entries(merged_history(
        entries, kept,
    ))))
}

fn merge_delta(
    mut built: Arc<History>,
    expected: Option<&History>,
    current: &History,
) -> Option<Arc<History>> {
    let empty = History::default();
    let delta = current.changed_since(expected.unwrap_or(&empty))?;
    if !load::can_rebase(delta.removed.len(), delta.changed.len()) {
        return None;
    }
    let history = Arc::make_mut(&mut built);
    for entry in delta.changed {
        let merged = if let Some(existing) = history.get(&entry.url) {
            let mut merged = existing.clone();
            merge_history_entry(&mut merged, entry.clone());
            if entry.last_visit == existing.last_visit
                && let Some(base) = expected.and_then(|history| history.get(&entry.url))
            {
                if entry.title != base.title {
                    merged.title.clone_from(&entry.title);
                }
                if entry.favicon != base.favicon {
                    merged.favicon.clone_from(&entry.favicon);
                }
            }
            merged
        } else {
            entry.clone()
        };
        history.upsert(merged);
    }
    Some(built)
}

mod load;
mod worker;
pub(crate) use worker::history_worker;
#[cfg(test)]
pub(crate) use worker::{HELD_WORK, RUNNING_WORK};
mod range_clears;
use range_clears::ClearedRange;
pub(crate) use range_clears::{RangeClears, RunningRangeClear};

pub(crate) type HistoryLoadState = load::HistoryLoadState<Forgotten>;

#[derive(Default)]
pub(crate) struct Forgotten {
    pages: HashSet<String>,
    ranges: Vec<ClearedRange>,
}

impl Forgotten {
    fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.ranges.is_empty()
    }

    fn leave(self, history: &mut Arc<History>) {
        if self.is_empty() {
            return;
        }
        let history = Arc::make_mut(history);
        for url in self.pages {
            history.remove(&url);
        }
        for range in self.ranges {
            remove_range(history, range);
        }
    }
}

fn remove_range(history: &mut History, (since, until): ClearedRange) -> usize {
    history.remove_between(since, until.saturating_add(1))
}

struct HistoryLoad {
    profile: ProfileId,
    engine: String,
    generation: u64,
    ticket: Arc<()>,
}

impl HistoryLoad {
    fn begin(app: &AppCoordinator, state: &BrowserState, profile: &ProfileId) -> Option<Self> {
        Self::reserve(app, state, profile, HistoryLoadState::Pending)
    }

    fn reserve(
        app: &AppCoordinator,
        state: &BrowserState,
        profile: &ProfileId,
        pending: impl FnOnce(Arc<()>) -> HistoryLoadState,
    ) -> Option<Self> {
        let mut bridge = app.bridge.lock();
        match bridge.history_loaded.get(profile) {
            None => {}
            Some(HistoryLoadState::RetryAt(at)) if app.clock_now() >= *at => {}
            Some(_) => return None,
        }
        let ticket = Arc::new(());
        bridge
            .history_loaded
            .insert(profile.clone(), pending(ticket.clone()));
        Some(Self {
            profile: profile.clone(),
            engine: state.engine_profile(profile),
            generation: bridge.profile_generation(profile),
            ticket,
        })
    }

    fn owns_ticket(&self, bridge: &crate::coordinator::Bridge) -> bool {
        bridge
            .history_loaded
            .get(&self.profile)
            .is_some_and(|state| state.owns(&self.ticket))
    }

    fn current(&self, app: &AppCoordinator) -> bool {
        let bridge = app.bridge.lock();
        !app.is_shutting_down()
            && bridge.profile_generation(&self.profile) == self.generation
            && self.owns_ticket(&bridge)
            && !matches!(bridge.history_loaded.get(&self.profile),
                Some(HistoryLoadState::Carrying { deleted, .. }) if !deleted.is_empty())
    }

    fn finish(&self, app: &AppCoordinator, result: EngineResult<ReplaceLibraryOutcome>) {
        let mut bridge = app.bridge.lock();
        if !self.owns_ticket(&bridge) {
            return;
        }
        match result {
            Ok(ReplaceLibraryOutcome::Applied) => {
                bridge
                    .history_loaded
                    .insert(self.profile.clone(), HistoryLoadState::Ready);
            }
            Err(problem) => {
                let retry = app.clock_now() + Duration::from_secs(5);
                bridge
                    .history_loaded
                    .insert(self.profile.clone(), HistoryLoadState::RetryAt(retry));
                drop(bridge);
                log::warn!("{}'s history couldn't be read: {problem}", self.profile);
            }
            Ok(outcome) => {
                bridge.history_loaded.remove(&self.profile);
                drop(bridge);
                if outcome == ReplaceLibraryOutcome::Stale {
                    app.wake();
                }
            }
        }
    }

    async fn apply(
        &self,
        app: &Weak<AppCoordinator>,
        prepare: impl FnOnce(Option<&History>) -> EngineResult<Arc<History>> + Send + 'static,
        expected: Option<Arc<History>>,
    ) -> EngineResult<ReplaceLibraryOutcome> {
        let base = expected.clone();
        let built = history_worker(app, move || prepare(base.as_deref())).await??;
        self.publish(app, built, expected).await
    }

    async fn publish(
        &self,
        app: &Weak<AppCoordinator>,
        mut built: Arc<History>,
        mut expected: Option<Arc<History>>,
    ) -> EngineResult<ReplaceLibraryOutcome> {
        for attempt in 0..=1 {
            self.range_clears_settle(app).await;
            let current = {
                let Some(app) = app.upgrade().filter(|app| self.current(app)) else {
                    return Ok(ReplaceLibraryOutcome::MissingProfile);
                };
                let outcome = app.store.replace_history_if_current(
                    &self.profile,
                    &self.engine,
                    expected.as_ref(),
                    Arc::clone(&built),
                );
                if outcome != ReplaceLibraryOutcome::Stale {
                    return Ok(outcome);
                }
                app.store.snapshot().history.get(&self.engine).cloned()
            };
            if attempt == 1 || current.is_none() {
                break;
            }
            let base = expected;
            expected = current.clone();
            let Some(rebased) = history_worker(app, move || {
                merge_delta(built, base.as_deref(), current.as_deref()?)
            })
            .await?
            else {
                break;
            };
            built = rebased;
        }
        Ok(ReplaceLibraryOutcome::Stale)
    }

    async fn carry(
        &self,
        app: &Weak<AppCoordinator>,
        mut previous: Arc<History>,
        mut expected: Option<Arc<History>>,
    ) -> EngineResult<()> {
        let mut deleted = Forgotten::default();
        loop {
            let base = expected.clone();
            let (source, built) = history_worker(app, move || {
                deleted.leave(&mut previous);
                let built = match base.filter(|h| !h.is_empty()) {
                    None => previous.clone(),
                    Some(base) => Arc::new(History::from_entries(merged_history(
                        previous.entries().cloned().collect(),
                        base.entries(),
                    ))),
                };
                (previous, built)
            })
            .await?;
            if self.publish(app, built, expected).await? == ReplaceLibraryOutcome::Applied {
                return Ok(());
            }
            let Some(app) = app.upgrade() else {
                return Ok(());
            };
            deleted = {
                let mut bridge = app.bridge.lock();
                let Some(batch) = bridge
                    .history_loaded
                    .get_mut(&self.profile)
                    .and_then(|state| state.take_deletions(&self.ticket))
                else {
                    return Ok(());
                };
                if batch.is_empty() {
                    return Ok(());
                }
                batch
            };
            expected = app.store.snapshot().history_of(&self.profile).cloned();
            previous = source;
        }
    }
}

impl AppCoordinator {
    pub(crate) fn carry_alias_history(
        &self,
        state: &BrowserState,
        profile: &ProfileId,
        previous: Arc<History>,
    ) {
        let Some(load) =
            HistoryLoad::reserve(self, state, profile, |ticket| HistoryLoadState::Carrying {
                ticket,
                deleted: Forgotten::default(),
            })
        else {
            return;
        };
        let expected = state.history_of(profile).cloned();
        let weak = self.weak();
        self.spawn(async move {
            if let Err(problem) = load.carry(&weak, previous, expected).await {
                log::warn!("couldn't carry shared history: {problem}");
            }
            let Some(app) = weak.upgrade() else {
                return;
            };
            let mut bridge = app.bridge.lock();
            if load.owns_ticket(&bridge) {
                bridge.history_loaded.remove(&load.profile);
                drop(bridge);
                app.wake();
            }
        });
    }

    pub(crate) fn invalidate_engine_history(&self) {
        self.bridge
            .lock()
            .history_loaded
            .retain(|_, state| matches!(state, HistoryLoadState::Carrying { .. }));
    }

    pub(crate) fn reload_engine_history(&self, profile: &ProfileId) {
        let mut bridge = self.bridge.lock();
        if !matches!(
            bridge.history_loaded.get(profile),
            Some(HistoryLoadState::Carrying { .. })
        ) {
            bridge.history_loaded.remove(profile);
        }
        drop(bridge);
        self.wake();
    }

    pub(crate) fn load_engine_history(&self) {
        let state = self.store.snapshot();
        for profile in state.profile_order.iter() {
            if profile.is_incognito() || self.engine_profile(profile).is_none() {
                continue;
            }
            let Some(load) = HistoryLoad::begin(self, &state, profile) else {
                continue;
            };
            let (Some(engine), Some(profile_dir)) =
                (self.engine(), self.service_profile_dir(profile))
            else {
                load.finish(self, Ok(ReplaceLibraryOutcome::MissingProfile));
                continue;
            };
            let expected = state.history_of(profile).cloned();
            let watch = Services::new(engine.as_ref(), &profile_dir)
                .history()
                .watch();
            let query = Services::new(engine.as_ref(), &profile_dir)
                .history()
                .query_raw(MAX_ENTRIES as u32, MAX_VISIT_TIMES as u32);
            let me = self.weak();
            self.spawn(async move {
                let _ = watch.await;
                let answer = query.await;
                if !me.upgrade().is_some_and(|me| load.current(&me)) {
                    return;
                }
                let result = match answer {
                    Ok(raw) => {
                        load.apply(&me, move |base| build_history(raw, base), expected)
                            .await
                    }
                    Err(problem) => Err(problem),
                };
                if let Some(me) = me.upgrade() {
                    load.finish(&me, result);
                }
            });
        }
    }

    pub(crate) fn engine_history_changed(&self, event: &ServiceEvent) {
        let Some(changes) = event.payload.get("changes").and_then(Value::as_array) else {
            return;
        };
        let mut all = false;
        let mut reports = Vec::new();
        let mut urls = HashSet::<&str>::new();
        for change in changes {
            if change.get("kind").and_then(Value::as_str) != Some("deleted") {
                continue;
            }
            if change.get("all").and_then(Value::as_bool) == Some(true) {
                all = true;
            } else if let Some(since) = change.get("since").and_then(Value::as_f64) {
                let before = change.get("before").and_then(Value::as_f64);
                reports.push((since as i64, before.map(|end| end as i64)));
            } else if let Some(rows) = change.get("urls").and_then(Value::as_array) {
                urls.extend(rows.iter().filter_map(Value::as_str));
            }
        }
        let reload = all || !reports.is_empty();
        if !reload && urls.is_empty() {
            return;
        }
        let state = self.store.snapshot();
        let owners = owners_of(&state, event_profile_folder(event));
        if owners.is_empty() {
            return;
        }
        for profile in &owners {
            self.forget_pages_before(profile, |page| {
                reload || urls.iter().any(|url| same_entry(page, url))
            });
        }
        let mut actions = Vec::new();
        {
            let now = self.clock_now();
            let mut bridge = self.bridge.lock();
            let mut engines = HashMap::new();
            for profile in owners {
                let engine = state.engine_profile(&profile);
                let ranges = engines.entry(engine.clone()).or_insert_with(|| {
                    let (ranges, external) = bridge.range_clears.resolve(&engine, &reports, now);
                    if all || !ranges.is_empty() {
                        actions.push(Action::DropHistoryRanges {
                            profile: profile.clone(),
                            ranges: (!all).then(|| ranges.clone()),
                            wipe_cache: all || external,
                        });
                    }
                    if !urls.is_empty() {
                        actions.push(Action::DropHistoryPages {
                            profile: profile.clone(),
                            urls: urls.iter().copied().map(str::to_owned).collect(),
                        });
                    }
                    ranges
                });
                match bridge.history_loaded.get_mut(&profile) {
                    Some(HistoryLoadState::Carrying { deleted, .. }) if !all => {
                        deleted
                            .pages
                            .extend(urls.iter().copied().map(str::to_owned));
                        deleted.ranges.extend(ranges.iter().copied());
                    }
                    Some(HistoryLoadState::Pending(_)) => {
                        bridge.history_loaded.remove(&profile);
                    }
                    Some(_) if reload => {
                        bridge.history_loaded.remove(&profile);
                    }
                    _ => {}
                }
            }
        }
        if actions.is_empty() {
            return;
        }
        if let Err(problem) = self.store.dispatch_batch(actions) {
            log::warn!("couldn't remove deleted history pages: {problem}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::EngineError;
    use futures::executor::block_on;
    use serde_json::json;
    use sync::host::MainThread;

    #[test]
    fn an_engine_event_names_its_profile_by_folder_and_finds_its_owner() {
        let state = BrowserState::from_session(
            state::persistence::session::SessionData::fresh(
                state::persistence::session::LoadOptions::default(),
            ),
            1_795_000_000_000,
        );
        let default = state.profile_order[0].clone();
        let folder = "/Users/me/Library/Application Support/com.ardia.browser/Chromium/Default";
        let event = ServiceEvent {
            topic: "history.changed".into(),
            profile: Some(folder.into()),
            off_the_record: false,
            payload: json!({ "profile": folder, "changes": [] }),
        };
        assert_eq!(event_profile_folder(&event), "Default");
        assert_eq!(
            owner_of(&state, event_profile_folder(&event)),
            Some(default)
        );
        let prefixed_default = ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("/data/Chromium/Profile Default".into()),
            off_the_record: false,
            payload: json!({ "profile": "/data/Chromium/Profile Default", "changes": [] }),
        };
        assert_eq!(event_profile_folder(&prefixed_default), "Profile Default");
        assert_eq!(
            owner_of(&state, event_profile_folder(&prefixed_default)),
            None
        );
    }

    #[test]
    fn engine_rows_become_history_entries() {
        let answer = json!({ "entries": [
            { "u": "https://a.example/", "t": "A", "n": 3, "v": [10, 20, 30] },
            { "u": "chrome://settings", "t": "Settings", "n": 1, "v": [5] },
            { "u": "file:///tmp/x.html", "t": "", "n": 1, "v": [7] },
            { "t": "no url" }
        ]});
        let entries = engine_entries(&answer);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].last_visit, 30);
        assert_eq!(entries[0].visits, 3);
        assert!(engine_entries(&json!({})).is_empty());
    }

    #[test]
    fn typed_history_matches_existing_rows_and_service_errors() {
        let answer = json!({"entries": [
            {"u":"https://a.example", "t":"A", "n":u64::MAX, "v":[0,-1,1.5,20]},
            {"u":"https://b.example", "v":(0..70).collect::<Vec<_>>()},
            {"u":"chrome://settings"}, {}
        ]});
        let entries = decode_history(&answer.to_string()).unwrap();
        assert_eq!(entries, engine_entries(&answer));
        assert_eq!(entries[0].visits, u32::MAX);
        assert_eq!(entries[0].visit_times, [1, 20]);
        assert_eq!(entries[1].visit_times.len(), MAX_VISIT_TIMES);
        let mixed =
            json!({"entries":[null, {"u":"https://a.example", "t":1, "v":[3, null, "4", 5]}]});
        assert_eq!(
            decode_history(&mixed.to_string()).unwrap()[0].visit_times,
            [3, 5]
        );
        assert!(matches!(
            decode_history(r#"{"error":"no history"}"#),
            Err(EngineError::Service { .. })
        ));
        assert!(matches!(decode_history("{"), Err(EngineError::BadReply(_))));
    }

    fn history_app() -> (Arc<AppCoordinator>, ProfileId, ProfileId) {
        use state::persistence::session::SessionData;
        use state::profiles::Profile;
        use state::{BrowserStore, ids::IdGen};

        let mut state = BrowserState::from_session(SessionData::fresh(Default::default()), 0);
        let first = state.profile_order[0].clone();
        let other = ProfileId::new("work");
        Arc::make_mut(&mut state.profiles).insert(
            other.clone(),
            Arc::new(Profile::new(
                other.clone(),
                "Work",
                theme::ProfileColor::Blue,
                0,
            )),
        );
        Arc::make_mut(&mut state.profile_order).push(other.clone());
        let store = Arc::new(BrowserStore::in_memory(
            state,
            IdGen::with_launch("history-cas"),
        ));
        let app = AppCoordinator::new(
            store,
            Arc::new(engine::MockBrowserEngine::started()),
            Default::default(),
        );
        app.attach_spawner(|_| unreachable!());
        (app, first, other)
    }

    #[test]
    fn deletion_during_alias_carry_preserves_unrelated_state_only_visits() {
        for mask in 0..8 {
            check_alias_carry(mask);
        }
    }

    fn check_alias_carry(mask: u8) {
        use futures::task::LocalSpawnExt;

        let (app, profile, _) = history_app();
        let mut pool = futures::executor::LocalPool::new();
        let spawner = pool.spawner();
        app.attach_spawner(move |task| spawner.spawn_local(task).unwrap());
        let mut previous = History::default();
        let kept = "https://webkit-only.example/";
        let removed = "https://removed.example/";
        let shared = "https://shared.example/";
        for url in [kept, removed, shared] {
            previous.record_visit(url, "", None, 10);
        }
        let mut destination = History::default();
        destination.record_visit(shared, "", None, 20);
        destination.record_visit("https://existing.example/", "", None, 20);
        let state = app.store.snapshot();
        app.store.replace_history_if_current(
            &profile,
            &state.engine_profile(&profile),
            None,
            Arc::new(destination),
        );
        app.carry_alias_history(&app.store.snapshot(), &profile, Arc::new(previous));
        for (index, url) in [shared, removed, kept].into_iter().enumerate() {
            if mask & (1 << index) == 0 {
                continue;
            }
            app.engine_history_changed(&ServiceEvent {
                topic: "history.changed".into(),
                profile: Some("Default".into()),
                off_the_record: false,
                payload: json!({"changes":[{"kind":"deleted","urls":[url]}]}),
            });
        }
        pool.run();
        let state = app.store.snapshot();
        let history = state.history_of(&profile).unwrap();
        assert!(history.get("https://existing.example/").is_some());
        for (index, url) in [shared, removed, kept].into_iter().enumerate() {
            assert_eq!(history.get(url).is_none(), mask & (1 << index) != 0);
        }
        assert!(HistoryLoad::begin(&app, &state, &profile).is_some());
    }

    fn lets_go_while_a_worker_is_late(start: impl FnOnce(&AppCoordinator, &ProfileId)) {
        use std::cell::RefCell;
        use std::rc::Rc;

        let (app, profile, _) = history_app();
        let tasks = Rc::new(RefCell::new(Vec::new()));
        let spawned = tasks.clone();
        app.attach_spawner(move |task| spawned.borrow_mut().push(task));
        let engine_profile = app.engine().unwrap().default_profile().unwrap();
        app.bridge
            .lock()
            .profiles
            .insert(profile.clone(), engine_profile);
        let (resume, held) = std::sync::mpsc::channel();
        HELD_WORK.set(Some(held));
        start(&app, &profile);
        let mut tasks = std::mem::take(&mut *tasks.borrow_mut());
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        for task in &mut tasks {
            assert!(task.as_mut().poll(&mut cx).is_pending());
        }
        assert!(HELD_WORK.take().is_none(), "a worker has the job");
        assert_eq!(Arc::strong_count(&app), 1, "only the test holds the app");
        drop(app);
        resume.send(()).unwrap();
        for task in tasks {
            block_on(task);
        }
    }

    #[test]
    fn a_late_history_worker_never_keeps_the_app_alive() {
        lets_go_while_a_worker_is_late(|app, _| app.load_engine_history());
        lets_go_while_a_worker_is_late(|app, profile| {
            let mut previous = History::default();
            previous.record_visit("https://kept.example/", "", None, 10);
            app.carry_alias_history(&app.store.snapshot(), profile, Arc::new(previous));
        });
    }

    #[test]
    fn an_import_asks_for_the_history_again_from_every_load_state() {
        let (app, profile, other) = history_app();
        let ticket = Arc::new(());
        let later = app.clock_now() + Duration::from_secs(5);
        let states = [
            (None, false),
            (Some(HistoryLoadState::Pending(ticket.clone())), false),
            (Some(HistoryLoadState::Ready), false),
            (Some(HistoryLoadState::RetryAt(later)), false),
            (
                Some(HistoryLoadState::Carrying {
                    ticket,
                    deleted: Forgotten::default(),
                }),
                true,
            ),
        ];
        for (before, keeps_its_carry) in states {
            {
                let mut bridge = app.bridge.lock();
                bridge.history_loaded.clear();
                bridge
                    .history_loaded
                    .insert(other.clone(), HistoryLoadState::Ready);
                if let Some(before) = before {
                    bridge.history_loaded.insert(profile.clone(), before);
                }
            }
            app.reload_engine_history(&profile);
            let begun = HistoryLoad::begin(&app, &app.store.snapshot(), &profile);
            assert_eq!(begun.is_none(), keeps_its_carry);
            assert!(HistoryLoad::begin(&app, &app.store.snapshot(), &other).is_none());
        }
    }

    #[test]
    fn an_import_overtakes_a_history_load_that_asked_before_it() {
        let (app, profile, _) = history_app();
        let early = HistoryLoad::begin(&app, &app.store.snapshot(), &profile).unwrap();
        app.reload_engine_history(&profile);
        assert!(!early.current(&app));
        let fresh = HistoryLoad::begin(&app, &app.store.snapshot(), &profile).unwrap();
        early.finish(&app, Ok(ReplaceLibraryOutcome::Applied));
        assert!(fresh.current(&app));
    }

    #[test]
    fn engine_deletions_publish_once_per_batch() {
        let (app, profile, _) = history_app();
        let load = HistoryLoad::begin(&app, &app.store.snapshot(), &profile).unwrap();
        let revision = app.store.revision();
        let event = ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("Default".into()),
            off_the_record: false,
            payload: json!({
                "changes": vec![json!({"kind":"deleted","urls":["https://gone.example/"]}); 2000]
            }),
        };
        app.engine_history_changed(&event);
        assert!(!load.current(&app));
        assert_eq!(app.store.revision() - revision, 1);
    }

    #[test]
    fn a_page_the_engine_dropped_leaves_the_history_but_not_the_closed_tabs() {
        let (app, profile, _) = history_app();
        let gone = "https://gone.example/";
        let mut history = History::default();
        history.record_visit(gone, "", None, 10);
        app.store.edit(|state| {
            let mut next = state.clone();
            let engine = state.engine_profile(&profile);
            Arc::make_mut(&mut next.history).insert(engine, Arc::new(history.clone()));
            Arc::make_mut(&mut next.closed).tabs.push(
                serde_json::from_value(json!({
                    "id": "c1", "tabId": "t1", "closedAt": 20,
                    "tab": { "url": gone, "profileId": profile.as_str() }
                }))
                .unwrap(),
            );
            Some((next, ()))
        });
        app.engine_history_changed(&ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("Default".into()),
            off_the_record: false,
            payload: json!({"changes":[{"kind":"deleted","urls":[gone]}]}),
        });
        let state = app.store.snapshot();
        assert!(state.history_of(&profile).unwrap().get(gone).is_none());
        assert_eq!(state.closed.tabs.len(), 1);
    }

    #[test]
    fn a_wipe_inside_chromium_leaves_nothing_to_save_for_the_next_launch() {
        let (app, profile, _) = history_app();
        let mut history = History::default();
        history.record_visit("https://gone.example/", "", None, 10);
        app.store
            .commit_histories(|histories| histories.load(String::new(), Arc::new(history)));
        app.engine_history_changed(&ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("Default".into()),
            off_the_record: false,
            payload: json!({"changes":[{"kind":"deleted","all":true}]}),
        });
        let state = app.store.snapshot();
        assert!(state.engine_profile(&profile).is_empty());
        assert!(state.history.settled("").unwrap().is_empty());
        assert!(!app.history_ready(&profile));
    }

    #[test]
    fn mixed_deletions_keep_other_profiles_and_invalidate_only_the_named_load() {
        let (app, profile, other) = history_app();
        let mut history = History::default();
        for url in ["https://a.org/", "https://b.org/", "https://kept.org/"] {
            history.record_visit(url, "", None, 10);
        }
        for owner in [&profile, &other] {
            let load = HistoryLoad::begin(&app, &app.store.snapshot(), owner).unwrap();
            let result = app.store.replace_history_if_current(
                owner,
                &load.engine,
                None,
                Arc::new(history.clone()),
            );
            load.finish(&app, Ok(result));
        }
        let revision = app.store.revision();
        app.engine_history_changed(&ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("Default".into()),
            off_the_record: false,
            payload: json!({"changes":[
                {"kind":"deleted","urls":["https://a.org/",null]},
                {"kind":"deleted","since":11,"before":20},
                {"kind":"modified","urls":["https://kept.org/"]},
                {"kind":"deleted","urls":["https://b.org/","https://a.org/"]}
            ]}),
        });
        let state = app.store.snapshot();
        assert_eq!(app.store.revision() - revision, 1);
        assert!(!app.history_ready(&profile));
        assert!(app.history_ready(&other));
        assert_eq!(state.history_of(&other).unwrap().len(), 3);
        let kept = state.history_of(&profile).unwrap();
        assert_eq!(kept.len(), 1);
        assert!(kept.get("https://kept.org/").is_some());
    }

    #[test]
    fn failed_preparation_releases_only_its_own_ticket_for_retry() {
        let (app, profile, _) = history_app();
        let now = Instant::now();
        app.set_clock(move || now);
        let begin = || HistoryLoad::begin(&app, &app.store.snapshot(), &profile);
        let load = begin().unwrap();
        let failed =
            block_on(load.apply(&app.weak(), |_| build_history(b"{".to_vec(), None), None));
        assert!(matches!(failed, Err(EngineError::BadReply(_))));
        load.finish(&app, failed);
        assert!(!app.history_ready(&profile));
        assert!(!load.current(&app));
        assert!(begin().is_none());
        app.set_clock(move || now + Duration::from_secs(5));
        let retry = begin().unwrap();
        load.finish(&app, Err(EngineError::Cancelled));
        assert!(retry.current(&app));
        let published = block_on(retry.apply(&app.weak(), |_| Ok(Arc::default()), None));
        retry.finish(&app, published);
        assert!(app.history_ready(&profile));
        assert!(begin().is_none());
    }

    #[test]
    fn empty_or_partly_removed_deltas_require_a_fresh_load() {
        let mut base = History::default();
        base.record_visit("https://old.example/", "Old", None, 1);
        base.record_visit("https://keep.example/", "Keep", None, 2);
        let built = Arc::new(base.clone());
        assert!(merge_delta(built.clone(), Some(&base), &base).is_none());

        let mut current = base.clone();
        current.record_visit("https://new.example/", "New", None, 3);
        assert!(current.remove("https://old.example/"));
        let delta = current.changed_since(&base).unwrap();
        assert_eq!(delta.removed, ["https://old.example/"]);
        assert_eq!(delta.changed.len(), 1);
        assert!(merge_delta(built, Some(&base), &current).is_none());
    }

    #[test]
    fn concurrent_deletions_never_restore_a_page_or_lose_state_only_visits() {
        let urls = [
            "https://a.example/",
            "https://b.example/",
            "https://c.example/",
        ];
        for removed in 0..8 {
            for added in 0..8 {
                let mut base = History::default();
                for url in urls {
                    base.record_visit(url, "local", None, 1);
                }
                let built = build_history(
                    br#"{"entries":[{"u":"https://a.example/","v":[2]}]}"#.to_vec(),
                    Some(&base),
                )
                .unwrap();
                let mut current = base.clone();
                for (index, url) in urls.iter().enumerate() {
                    if removed & (1 << index) != 0 {
                        assert!(current.remove(url));
                    }
                    if added & (1 << index) != 0 {
                        current.record_visit(
                            &format!("https://new{index}.example/"),
                            "new",
                            None,
                            3,
                        );
                    }
                }
                let merged = merge_delta(built, Some(&base), &current);
                let result = merged.as_deref().unwrap_or(&current);
                for (index, url) in urls.iter().enumerate() {
                    assert_eq!(result.get(url).is_none(), removed & (1 << index) != 0);
                }
                for entry in current.entries() {
                    assert!(
                        result
                            .get(&entry.url)
                            .unwrap()
                            .visit_times
                            .contains(&entry.last_visit)
                    );
                }
            }
        }
    }

    #[test]
    fn metadata_updated_during_load_survives_a_timestamp_tie() {
        let url = "https://a.example/";
        let mut base = History::default();
        base.record_visit(url, "Old", Some("old.png"), 20);
        let mut current = base.clone();
        assert!(current.update_visit_metadata(url, "New", Some("new.png")));
        let raw = json!({"entries":[{"u":url, "t":"Engine", "v":[10]}]})
            .to_string()
            .into_bytes();
        let built = build_history(raw, Some(&base)).unwrap();
        let rebased = merge_delta(built, Some(&base), &current).unwrap();
        let entry = rebased.get(url).unwrap();
        assert_eq!(entry.title, "New");
        assert_eq!(entry.favicon.as_deref(), Some("new.png"));
        assert_eq!(entry.visit_times, [10, 20]);
        assert_eq!(entry.last_visit, 20);
    }

    #[test]
    fn a_visit_during_load_is_rebased_without_crossing_profiles() {
        let (app, first, other) = history_app();
        let store = app.store();
        let load = |profile| HistoryLoad::begin(&app, &store.snapshot(), profile).unwrap();
        let initial = load(&first);
        let second = load(&other);
        let expected = store.snapshot().history_of(&first).cloned();
        let raw = json!({"entries":[{"u":"https://a.example/", "t":"old", "v":[10]}, {"u":"https://b.example/","v":[5]}]}).to_string().into_bytes();
        let weak = app.weak();
        let (started, building) = futures::channel::oneshot::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        let pending = initial.apply(
            &weak,
            move |base| {
                started.send(std::thread::current().id()).unwrap();
                paused.recv().unwrap();
                build_history(raw, base)
            },
            expected,
        );
        let visit = async {
            assert_ne!(building.await.unwrap(), std::thread::current().id());
            store
                .dispatch_at(
                    Action::RecordVisit {
                        profile: first.clone(),
                        url: "https://a.example/".into(),
                        title: "new".into(),
                        favicon: None,
                    },
                    20,
                )
                .unwrap();
            assert!(!app.history_ready(&first));
            assert!(HistoryLoad::begin(&app, &store.snapshot(), &first).is_none());
            let result = second
                .apply(
                    &weak,
                    |base| {
                        build_history(
                            json!({"entries":[{"u":"https://work.example/","v":[7]}]})
                                .to_string()
                                .into_bytes(),
                            base,
                        )
                    },
                    None,
                )
                .await;
            second.finish(&app, result);
            assert!(app.history_ready(&other));
            assert!(!app.history_ready(&first));
            resume.send(()).unwrap();
        };
        let (applied, ()) = block_on(async { futures::join!(pending, visit) });
        initial.finish(&app, applied);
        assert!(app.history_ready(&first));
        let state = store.snapshot();
        let personal = state.history_of(&first).unwrap();
        assert_eq!(personal.len(), 2);
        let visited = personal.get("https://a.example/").unwrap();
        assert_eq!(visited.title, "new");
        assert_eq!(visited.visit_times, [10, 20]);
        let work = state.history_of(&other).unwrap();
        assert_eq!(work.len(), 1);
        assert!(work.get("https://work.example/").is_some());
        let before = store.revision();
        app.bridge.lock().history_loaded.remove(&first);
        let replacement = load(&first);
        let stale = block_on(initial.apply(&weak, |_| Ok(Arc::default()), Some(personal.clone())));
        initial.finish(&app, stale);
        assert!(replacement.current(&app));
        assert!(!app.history_ready(&first));
        assert_eq!(store.revision(), before);
    }

    #[test]
    fn a_visit_that_the_engine_lists_again_is_cleared_once() {
        let url = "https://often.example/";
        let mut history = History::default();
        for at in 1..=100 {
            history.record_visit(url, "", None, at);
        }
        history.remove_between(75, 101);
        let visit_times: Vec<i64> = std::iter::once(1).chain(51..=74).collect();
        let read = HistoryEntry {
            visits: 25,
            visit_times,
            earlier_visit: None,
            ..history.get(url).unwrap().clone()
        };
        let merged = merged_history(vec![read], history.entries());
        let mut history = History::from_entries(merged);
        let entry = history.get(url).unwrap();
        assert_eq!((entry.visits, entry.earlier_visit), (74, Some(1)));
        assert_eq!(entry.visit_times.first(), Some(&1));
        history.remove_between(1, 2);
        assert_eq!(history.get(url).unwrap().visits, 73);
    }

    #[test]
    fn newer_app_visits_win_the_merge() {
        let engine = vec![HistoryEntry {
            url: "https://a.example/".into(),
            title: "Old".into(),
            favicon: None,
            visits: 1,
            last_visit: 10,
            visit_times: vec![10],
            earlier_visit: None,
        }];
        let kept = vec![HistoryEntry {
            url: "https://a.example/".into(),
            title: "New".into(),
            favicon: None,
            visits: 2,
            last_visit: 20,
            visit_times: vec![10, 20],
            earlier_visit: None,
        }];
        let merged = merged_history(engine.clone(), &kept);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].title, "New");

        let often = |times: std::ops::RangeInclusive<i64>, earlier_visit| HistoryEntry {
            last_visit: *times.end(),
            visit_times: times.collect(),
            earlier_visit,
            ..engine[0].clone()
        };
        for (engine, kept, earlier) in [
            (often(41..=80, None), often(1..=40, None), Some(1)),
            (often(41..=80, None), often(60..=80, Some(5)), Some(5)),
            (often(41..=80, None), often(60..=80, None), None),
        ] {
            let merged = merged_history(vec![engine], &[kept]);
            assert_eq!(merged[0].earlier_visit, earlier);
            assert_eq!(merged[0].visit_times.last(), Some(&80));
            assert!(merged[0].visit_times.len() <= MAX_VISIT_TIMES);
        }

        let fragment_newer = vec![HistoryEntry {
            url: "https://example.com/docs#intro".into(),
            title: "Intro".into(),
            favicon: None,
            visits: 1,
            last_visit: 30,
            visit_times: vec![30],
            earlier_visit: None,
        }];
        let base_older = vec![HistoryEntry {
            url: "https://example.com/docs".into(),
            title: "Docs".into(),
            favicon: Some("https://example.com/fav.ico".into()),
            visits: 1,
            last_visit: 10,
            visit_times: vec![10],
            earlier_visit: None,
        }];
        let combined = merged_history(fragment_newer.clone(), &base_older);
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].url, "https://example.com/docs#intro");
        assert_eq!(combined[0].title, "Intro");
        assert_eq!(
            combined[0].favicon.as_deref(),
            Some("https://example.com/fav.ico")
        );
        assert_eq!(combined[0].visit_times, vec![10, 30]);
        assert_eq!(combined[0].visits, 2);

        let replaced = merged_history(base_older, &fragment_newer);
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced[0].url, "https://example.com/docs#intro");
        assert_eq!(replaced[0].title, "Intro");
        assert_eq!(
            replaced[0].favicon.as_deref(),
            Some("https://example.com/fav.ico")
        );
        assert_eq!(replaced[0].visit_times, vec![10, 30]);
        assert_eq!(replaced[0].visits, 2);
    }
}
