use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::Value;
use state::ProfileId;
use state::history::{History, HistoryEntry, MAX_ENTRIES};
use state::sync_engine::scope::{ApplyRecords, ExtractContext, Extraction};
use state::sync_engine::{IndexMap, canonical, hlc_wall};
use sync_protocol::history::history_since_ms;

use super::{
    HISTORY, extract_entries, floor_of, history_value, is_web_url, local_value, merged_visit, near,
    record_id,
};
use crate::adapters::AdapterMemory;
use crate::adapters::source_token::{
    history_extract_slot, history_source_slot, history_unions_slot,
};

#[derive(Default)]
struct HistoryExtractAnchor {
    source: std::sync::Weak<History>,
    state: Option<AnchorState>,
    #[cfg(test)]
    incremental_hits: usize,
    #[cfg(test)]
    full_fallbacks: usize,
}

#[derive(Clone)]
struct AnchorState {
    history: Arc<History>,
    day: i64,
    now: i64,
    source: u64,
    twice_live: Arc<HashSet<String>>,
}

#[derive(Clone, Default)]
pub(super) struct Unions(HashMap<String, (String, Vec<i64>)>);

impl Unions {
    fn holds(&self, key: &str, stamp: &str, visits: &[i64]) -> bool {
        self.0
            .get(key)
            .is_some_and(|(at, known)| at == stamp && visits.iter().all(|t| near(known, *t)))
    }
}

pub(super) fn note_accepted<'a>(
    memory: &Mutex<AdapterMemory>,
    profile: &ProfileId,
    records: &ApplyRecords,
    entries: impl Iterator<Item = &'a HistoryEntry>,
) {
    let mut guard = memory.lock();
    let unions = Arc::make_mut(guard.slot::<Arc<Unions>>(&history_unions_slot(profile)));
    unions
        .0
        .retain(|key, (stamp, _)| records.record(key).is_some_and(|r| r.h == *stamp));
    for entry in entries {
        let key = format!("{HISTORY}{}", entry.url);
        let Some(record) = records
            .record(&key)
            .filter(|_| !unions.0.contains_key(&key))
        else {
            continue;
        };
        let visits = local_value(entry).vt;
        if history_value(Some(&record.v))
            .is_some_and(|shared| !visits.iter().all(|t| near(&shared.vt, *t)))
        {
            unions.0.insert(key, (record.h.clone(), visits));
        }
    }
}

pub(super) fn source_of(
    memory: &Mutex<AdapterMemory>,
    profile: &ProfileId,
    history: &Arc<History>,
    day: i64,
) -> u64 {
    let key = history_source_slot(profile);
    memory.lock().source_token(&key, history, day)
}

fn entry_value(
    key: &str,
    entry: &HistoryEntry,
    cx: &ExtractContext,
    outside: &impl Fn(i64) -> bool,
    ignored: &mut HashSet<String>,
    replaced: &mut HashSet<String>,
    unions: &Unions,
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
    if let Some(base) = &known
        && let Some(record) = cx.state().records.get(key)
        && !record.v.is_null()
        && local.last_visit() < hlc_wall(&record.h)
        && near(&local.vt, base.last_visit())
        && unions.holds(key, &record.h, &local.vt)
    {
        replaced.insert(key.to_owned());
    }
    merged_visit(local, known).to_value()
}

fn listed_elsewhere<'a>(
    history: &'a History,
    url: &str,
    known: &Value,
) -> Option<&'a HistoryEntry> {
    let entry = history.get(url).filter(|entry| entry.url != url)?;
    let local = local_value(entry);
    let visits = history_value(Some(known))?.vt;
    visits
        .iter()
        .any(|at| near(&local.vt, *at))
        .then_some(entry)
}

pub(super) fn extract_full(
    history: &History,
    now: i64,
    cx: &ExtractContext,
    unions: &Unions,
) -> (Extraction, HashSet<String>) {
    let since = history_since_ms(now);
    let floor = floor_of(history);
    let outside = |last| last < since || floor.is_some_and(|f| last <= f);
    let mut ignored = HashSet::new();
    let mut replaced = HashSet::new();
    let (mut values, older) = extract_entries(history, now, |key, entry| {
        entry_value(
            key,
            entry,
            cx,
            &outside,
            &mut ignored,
            &mut replaced,
            unions,
        )
    });
    let mut twice_live = HashSet::new();
    for key in cx.base_keys(HISTORY) {
        if values.contains_key(&key) || older.contains(&key) {
            continue;
        }
        let Some(known) = cx.base(&key) else {
            continue;
        };
        if history_value(Some(&known)).is_some_and(|v| outside(v.last_visit())) {
            ignored.insert(key);
            continue;
        }
        let Some(entry) = listed_elsewhere(history, record_id(HISTORY, &key), &known) else {
            continue;
        };
        if cx.base_json(&format!("{HISTORY}{}", entry.url)).is_none() {
            replaced.insert(key);
            continue;
        }
        twice_live.insert(entry.url.clone());
        values.insert(key, known);
    }
    let extraction = Extraction::of(values)
        .replacing(move |key| replaced.contains(key))
        .ignoring(move |key| {
            older.contains(key) || ignored.contains(key) || !is_web_url(record_id(HISTORY, key))
        });
    (extraction, twice_live)
}

fn try_incremental(
    prev: &AnchorState,
    history: &History,
    now: i64,
    day: i64,
    cx: &ExtractContext,
    unions: &Unions,
) -> Option<Extraction> {
    let state = cx.state();
    let writes = state.base_writes(HISTORY);
    let (source, before, joined) = state.extracted(HISTORY)?;
    if source != prev.source || !joined {
        return None;
    }
    if prev.day != day
        || now < prev.now
        || prev.history.len() >= MAX_ENTRIES
        || history.len() >= MAX_ENTRIES
    {
        return None;
    }
    let delta = history.changed_since(&prev.history)?;
    if writes != before || state.applying.is_some() {
        let [entry] = delta.changed.as_slice() else {
            return None;
        };
        if !delta.removed.is_empty()
            || before.checked_add(1) != Some(writes)
            || cx.single_apply?.strip_prefix(HISTORY)? != entry.url
        {
            return None;
        }
    }
    if delta.changed.iter().any(|entry| {
        prev.history
            .get(&entry.url)
            .is_some_and(|old| old.url != entry.url)
    }) {
        return None;
    }
    let touched = delta.changed.iter().map(|entry| entry.url.as_str());
    if touched
        .chain(delta.removed.iter().copied())
        .any(|url| prev.twice_live.contains(url))
    {
        return None;
    }
    let since = history_since_ms(now);
    let outside = |last| last < since;
    let mut values = IndexMap::with_capacity(delta.changed.len());
    let mut older = HashSet::new();
    let mut ignored = HashSet::new();
    let mut replaced = HashSet::new();
    for entry in delta.changed {
        if !is_web_url(&entry.url) {
            continue;
        }
        let key = format!("{HISTORY}{}", entry.url);
        if entry.last_visit < since {
            older.insert(key);
            continue;
        }
        let visit = entry_value(
            &key,
            entry,
            cx,
            &outside,
            &mut ignored,
            &mut replaced,
            unions,
        );
        values.insert(key, visit);
    }
    let mut removed = Vec::with_capacity(delta.removed.len());
    for url in delta.removed {
        if !is_web_url(url) {
            continue;
        }
        let key = format!("{HISTORY}{url}");
        if values.contains_key(&key) || older.contains(&key) {
            continue;
        }
        if history_value(cx.base(&key).as_ref()).is_some_and(|v| outside(v.last_visit())) {
            ignored.insert(key);
        } else {
            removed.push(key);
        }
    }
    Some(
        Extraction::of(values)
            .replacing(move |key| replaced.contains(key))
            .only_removing(removed)
            .ignoring(move |key| {
                older.contains(key) || ignored.contains(key) || !is_web_url(record_id(HISTORY, key))
            }),
    )
}

pub(super) fn extract_for_adapter(
    memory: &Mutex<AdapterMemory>,
    profile: &ProfileId,
    history: Arc<History>,
    now: i64,
    cx: &ExtractContext,
) -> Extraction {
    let slot_key = history_extract_slot(profile);
    let state = cx.state();
    let can_anchor = state.joined
        && (state.applying.is_none() || cx.single_apply.is_some())
        && state.rebase.is_none()
        && !cx.has_overrides();
    let day = now / 86_400_000;
    let source = source_of(memory, profile, &history, day);
    let prev = if can_anchor {
        memory
            .lock()
            .slot::<HistoryExtractAnchor>(&slot_key)
            .state
            .clone()
    } else {
        None
    };
    let unions = memory
        .lock()
        .slot::<Arc<Unions>>(&history_unions_slot(profile))
        .clone();
    let mut used_incremental = false;
    let (extraction, twice_live) = prev
        .as_ref()
        .and_then(|anchor| {
            let res = try_incremental(anchor, &history, now, day, cx, &unions)?;
            used_incremental = true;
            Some((res, anchor.twice_live.clone()))
        })
        .unwrap_or_else(|| {
            let (extraction, twice_live) = extract_full(&history, now, cx, &unions);
            (extraction, Arc::new(twice_live))
        });
    let mut guard = memory.lock();
    let slot = guard.slot::<HistoryExtractAnchor>(&slot_key);
    #[cfg(test)]
    if used_incremental {
        slot.incremental_hits += 1;
    } else if prev.is_some() {
        slot.full_fallbacks += 1;
    }
    #[cfg(not(test))]
    let _ = used_incremental;
    slot.source = Arc::downgrade(&history);
    slot.state = can_anchor.then_some(AnchorState {
        history,
        day,
        now,
        source,
        twice_live,
    });
    extraction
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_engine::fake;
    use crate::adapters::history::tests::entry;
    use crate::adapters::history::{HISTORY_KEPT_MS, HistoryAdapter};
    use crate::adapters::tests_support::{
        MemoryTransport, joined, run_cycle, run_cycle_with_clock,
    };
    use state::BrowserState;
    use state::sync_engine::scope::{Adapter, ScopeState};

    fn state_with(history: History) -> BrowserState {
        let mut state = BrowserState::default();
        let engine = state.engine_profile(&ProfileId::default_profile());
        Arc::make_mut(&mut state.history).insert(engine, Arc::new(history));
        state
    }

    fn step_rng(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed
    }

    #[test]
    fn incremental_history_extraction_matches_full_extraction_across_random_sequences() {
        let base_now = state::store::now_ms();
        let profile = ProfileId::default_profile();
        let mut seed = 0x5eed_cafe_1234_5678u64;
        let urls: Vec<String> = (0..30)
            .map(|i| match i {
                0 => "https://root.example".into(),
                1 => "https://root.example/".into(),
                2 => "ardia://settings".into(),
                3 => "chrome://version".into(),
                _ => format!("https://site-{i}.example/p/{i}"),
            })
            .collect();

        let initial: Vec<HistoryEntry> = (4..16)
            .map(|i| {
                let at = if i % 4 == 0 {
                    base_now - HISTORY_KEPT_MS - 10_000
                } else {
                    base_now - (i as i64) * 1_000
                };
                entry(&urls[i], &format!("Init {i}"), &[at])
            })
            .collect();

        let (cx_inc, _) = fake::context(state_with(History::from_entries(initial.clone())), "AAAA");
        let (cx_full, _) = fake::context(state_with(History::from_entries(initial)), "AAAA");
        let transport_inc = MemoryTransport::default();
        let transport_full = MemoryTransport::default();
        let mut scope_inc = joined();
        let mut scope_full = joined();

        let sync_both = |s_inc: &mut ScopeState, s_full: &mut ScopeState| {
            cx_full.memory.lock().clear();
            run_cycle(
                &transport_inc,
                "p:x",
                s_inc,
                "AAAA",
                vec![Box::new(HistoryAdapter::new(
                    cx_inc.clone(),
                    profile.clone(),
                ))],
            );
            run_cycle(
                &transport_full,
                "p:x",
                s_full,
                "AAAA",
                vec![Box::new(HistoryAdapter::new(
                    cx_full.clone(),
                    profile.clone(),
                ))],
            );
            assert_eq!(s_inc.base, s_full.base);
            assert_eq!(s_inc.records.len(), s_full.records.len());
            for (k, rec) in &s_inc.records {
                let other = s_full.records.get(k).expect("matching key");
                assert_eq!(rec.v, other.v, "value mismatch for {k}");
            }
        };

        sync_both(&mut scope_inc, &mut scope_full);

        for step in 0..200 {
            let r = step_rng(&mut seed);
            let op = r % 8;
            let u_idx = ((r >> 8) as usize) % urls.len();
            let u_idx2 = ((r >> 16) as usize) % urls.len();
            let at = base_now + (step as i64) * 5;
            let mutate = |h: &mut History| match op {
                0..=2 => {
                    h.record_visit(&urls[u_idx], &format!("T-{step}"), None, at);
                }
                3 => {
                    h.set_title(&urls[u_idx], &format!("Renamed-{step}"));
                }
                4 => {
                    h.remove(&urls[u_idx]);
                }
                5 => {
                    h.remove(&urls[u_idx]);
                    h.record_visit(
                        &format!("https://fresh-{step}.example/"),
                        &format!("Fresh-{step}"),
                        None,
                        at,
                    );
                }
                6 => {
                    h.upsert(entry(
                        &urls[u_idx2],
                        &format!("Old-{step}"),
                        &[base_now - HISTORY_KEPT_MS - 50_000],
                    ));
                }
                _ => {
                    h.record_visit(&urls[0], "NoSlash", None, at);
                    h.record_visit(&urls[1], "WithSlash", None, at + 1);
                }
            };
            for cx in [&cx_inc, &cx_full] {
                cx.host.update_state(|state| {
                    let mut next = state.clone();
                    let engine = next.engine_profile(&profile);
                    let mut hist = next
                        .history
                        .get(&engine)
                        .map(|h| (**h).clone())
                        .unwrap_or_default();
                    mutate(&mut hist);
                    Arc::make_mut(&mut next.history).insert(engine, Arc::new(hist));
                    (Some(next), ())
                });
                cx.view.refresh();
            }
            sync_both(&mut scope_inc, &mut scope_full);
        }
    }

    #[test]
    fn incremental_extract_actually_uses_partial_path_for_single_visit() {
        let now = state::store::now_ms();
        let profile = ProfileId::default_profile();
        let entries: Vec<HistoryEntry> = (0..100)
            .map(|i| entry(&format!("https://p{i}.example/"), "P", &[now - 10_000 + i]))
            .collect();
        let (cx, _) = fake::context(state_with(History::from_entries(entries)), "AAAA");
        let transport = MemoryTransport::default();
        let mut scope = joined();
        run_cycle(
            &transport,
            "p:x",
            &mut scope,
            "AAAA",
            vec![Box::new(HistoryAdapter::new(cx.clone(), profile.clone()))],
        );

        cx.host.update_state(|state| {
            let mut next = state.clone();
            let engine = next.engine_profile(&profile);
            let mut hist = (**next.history.get(&engine).unwrap()).clone();
            hist.record_visit("https://brand-new.example/", "New", None, now);
            Arc::make_mut(&mut next.history).insert(engine, Arc::new(hist));
            (Some(next), ())
        });
        cx.view.refresh();

        let extract_cx = ExtractContext::new(&scope, now);
        let mut adapter = HistoryAdapter::new(cx, profile);
        let extracted = adapter.extract(&extract_cx).expect("extraction");
        assert!(extracted.only_remove.is_some());
        assert_eq!(extracted.values.len(), 1);
        assert!(
            extracted
                .values
                .contains_key("h:https://brand-new.example/")
        );
    }

    #[test]
    fn bench_incremental_vs_full_history_extract_50k() {
        if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
            return;
        }
        let now = state::store::now_ms();
        let profile = ProfileId::default_profile();
        let entries: Vec<HistoryEntry> = (0..50_000)
            .map(|i| {
                entry(
                    &format!("https://bench-{i}.example/path/{i}"),
                    "Bench Page Title",
                    &[now - 100_000 + i],
                )
            })
            .collect();
        let (cx, _) = fake::context(state_with(History::from_entries(entries)), "AAAA");
        let transport = MemoryTransport::default();
        let mut scope = joined();
        run_cycle(
            &transport,
            "p:x",
            &mut scope,
            "AAAA",
            vec![Box::new(HistoryAdapter::new(cx.clone(), profile.clone()))],
        );

        let mut full_ms = Vec::new();
        let mut inc_ms = Vec::new();
        for i in 0..5 {
            cx.host.update_state(|state| {
                let mut next = state.clone();
                let engine = next.engine_profile(&profile);
                let mut hist = (**next.history.get(&engine).unwrap()).clone();
                hist.record_visit(
                    &format!("https://visit-{i}.example/"),
                    "Visit",
                    None,
                    now + i + 1,
                );
                Arc::make_mut(&mut next.history).insert(engine, Arc::new(hist));
                (Some(next), ())
            });
            cx.view.refresh();

            let mut scope_full = scope.clone();
            scope_full.runtime = Default::default();
            let t0 = std::time::Instant::now();
            let full_cx = ExtractContext::new(&scope_full, now + i + 1);
            let h = cx.view.state().history_of(&profile).unwrap().clone();
            let _ = extract_full(&h, now + i + 1, &full_cx, &Unions::default());
            full_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = std::time::Instant::now();
            run_cycle(
                &transport,
                "p:x",
                &mut scope,
                "AAAA",
                vec![Box::new(HistoryAdapter::new(cx.clone(), profile.clone()))],
            );
            inc_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "BENCH #7 history extract 50k (ms): full={full_ms:?} incremental_cycle={inc_ms:?}"
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum ExhaustiveOp {
        VisitA,
        VisitANoSlash,
        VisitOldA,
        RemoveA,
        VisitNonWeb,
        NextDay,
        ClockBack,
        RemoteWriteB,
        Rebase,
    }

    #[test]
    fn incremental_history_extraction_exhaustive_state_space_matches_full() {
        const OPS: [ExhaustiveOp; 9] = [
            ExhaustiveOp::VisitA,
            ExhaustiveOp::VisitANoSlash,
            ExhaustiveOp::VisitOldA,
            ExhaustiveOp::RemoveA,
            ExhaustiveOp::VisitNonWeb,
            ExhaustiveOp::NextDay,
            ExhaustiveOp::ClockBack,
            ExhaustiveOp::RemoteWriteB,
            ExhaustiveOp::Rebase,
        ];
        let profile = ProfileId::default_profile();
        let base_now = 1_750_000_000_000i64;
        let initial = History::from_entries(vec![
            entry("https://a.example/", "InitA", &[base_now - 2_000]),
            entry(
                "https://old.example/",
                "InitOld",
                &[base_now - HISTORY_KEPT_MS - 10_000],
            ),
        ]);

        let mut total_steps = 0usize;
        let mut published_local = 0usize;
        let mut incremental_hits = 0usize;
        let mut full_fallbacks = 0usize;
        let slot_key = history_extract_slot(&profile);
        for &op0 in &OPS {
            for &op1 in &OPS {
                for &op2 in &OPS {
                    let (cx_inc, _) = fake::context(state_with(initial.clone()), "AAAA");
                    let (cx_full, _) = fake::context(state_with(initial.clone()), "AAAA");
                    let t_inc = MemoryTransport::default();
                    let t_full = MemoryTransport::default();
                    let mut s_inc = joined();
                    let mut s_full = joined();
                    let mut now = base_now;

                    let sync_step = |s_inc: &mut ScopeState, s_full: &mut ScopeState, at: i64| {
                        let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || at);
                        let clock_ref = clock.clone();
                        cx_full
                            .memory
                            .lock()
                            .slot::<HistoryExtractAnchor>(&slot_key)
                            .state = None;
                        run_cycle_with_clock(
                            &t_inc,
                            "p:x",
                            s_inc,
                            "AAAA",
                            vec![Box::new(
                                HistoryAdapter::new(cx_inc.clone(), profile.clone())
                                    .with_clock(clock.clone()),
                            )],
                            &*clock_ref,
                        );
                        run_cycle_with_clock(
                            &t_full,
                            "p:x",
                            s_full,
                            "AAAA",
                            vec![Box::new(
                                HistoryAdapter::new(cx_full.clone(), profile.clone())
                                    .with_clock(clock),
                            )],
                            &*clock_ref,
                        );
                        cx_inc.view.refresh();
                        cx_full.view.refresh();
                        assert_eq!(
                            s_inc.base, s_full.base,
                            "base mismatch for [{op0:?}, {op1:?}, {op2:?}]"
                        );
                        assert_eq!(
                            s_inc.records.len(),
                            s_full.records.len(),
                            "record count mismatch for [{op0:?}, {op1:?}, {op2:?}]"
                        );
                        for (k, rec) in &s_inc.records {
                            let other = s_full.records.get(k).expect("matching key");
                            assert_eq!(
                                rec.v, other.v,
                                "value mismatch for {k} in [{op0:?}, {op1:?}, {op2:?}]"
                            );
                        }
                    };

                    sync_step(&mut s_inc, &mut s_full, now);
                    if s_inc.records.contains_key("h:https://a.example/") {
                        published_local += 1;
                    }

                    for (step, op) in [op0, op1, op2].into_iter().enumerate() {
                        total_steps += 1;
                        let tag = format!("S{step}");
                        match op {
                            ExhaustiveOp::VisitA => {
                                now += 100;
                                for cx in [&cx_inc, &cx_full] {
                                    cx.host.update_state(|state| {
                                        let mut next = state.clone();
                                        let engine = next.engine_profile(&profile);
                                        let mut hist = next
                                            .history
                                            .get(&engine)
                                            .map(|h| (**h).clone())
                                            .unwrap_or_default();
                                        hist.record_visit("https://a.example/", &tag, None, now);
                                        Arc::make_mut(&mut next.history)
                                            .insert(engine, Arc::new(hist));
                                        (Some(next), ())
                                    });
                                    cx.view.refresh();
                                }
                            }
                            ExhaustiveOp::VisitANoSlash => {
                                now += 100;
                                for cx in [&cx_inc, &cx_full] {
                                    cx.host.update_state(|state| {
                                        let mut next = state.clone();
                                        let engine = next.engine_profile(&profile);
                                        let mut hist = next
                                            .history
                                            .get(&engine)
                                            .map(|h| (**h).clone())
                                            .unwrap_or_default();
                                        hist.record_visit("https://a.example", &tag, None, now);
                                        Arc::make_mut(&mut next.history)
                                            .insert(engine, Arc::new(hist));
                                        (Some(next), ())
                                    });
                                    cx.view.refresh();
                                }
                            }
                            ExhaustiveOp::VisitOldA => {
                                now += 100;
                                let old_at = now - HISTORY_KEPT_MS - 20_000;
                                for cx in [&cx_inc, &cx_full] {
                                    cx.host.update_state(|state| {
                                        let mut next = state.clone();
                                        let engine = next.engine_profile(&profile);
                                        let mut hist = next
                                            .history
                                            .get(&engine)
                                            .map(|h| (**h).clone())
                                            .unwrap_or_default();
                                        hist.upsert(entry("https://a.example/", &tag, &[old_at]));
                                        Arc::make_mut(&mut next.history)
                                            .insert(engine, Arc::new(hist));
                                        (Some(next), ())
                                    });
                                    cx.view.refresh();
                                }
                            }
                            ExhaustiveOp::RemoveA => {
                                now += 100;
                                for cx in [&cx_inc, &cx_full] {
                                    cx.host.update_state(|state| {
                                        let mut next = state.clone();
                                        let engine = next.engine_profile(&profile);
                                        let mut hist = next
                                            .history
                                            .get(&engine)
                                            .map(|h| (**h).clone())
                                            .unwrap_or_default();
                                        hist.remove("https://a.example/");
                                        Arc::make_mut(&mut next.history)
                                            .insert(engine, Arc::new(hist));
                                        (Some(next), ())
                                    });
                                    cx.view.refresh();
                                }
                            }
                            ExhaustiveOp::VisitNonWeb => {
                                now += 100;
                                for cx in [&cx_inc, &cx_full] {
                                    cx.host.update_state(|state| {
                                        let mut next = state.clone();
                                        let engine = next.engine_profile(&profile);
                                        let mut hist = next
                                            .history
                                            .get(&engine)
                                            .map(|h| (**h).clone())
                                            .unwrap_or_default();
                                        hist.record_visit("ardia://settings", &tag, None, now);
                                        Arc::make_mut(&mut next.history)
                                            .insert(engine, Arc::new(hist));
                                        (Some(next), ())
                                    });
                                    cx.view.refresh();
                                }
                            }
                            ExhaustiveOp::NextDay => {
                                now += 86_400_000;
                            }
                            ExhaustiveOp::ClockBack => {
                                now -= 5_000;
                            }
                            ExhaustiveOp::RemoteWriteB => {
                                now += 100;
                                let val = serde_json::json!({
                                    "t": tag,
                                    "n": 1,
                                    "vt": [now],
                                });
                                t_inc.inject_at(
                                    "p:x",
                                    "BBBB",
                                    now,
                                    vec![("h:https://b.example/", val.clone())],
                                );
                                t_full.inject_at(
                                    "p:x",
                                    "BBBB",
                                    now,
                                    vec![("h:https://b.example/", val)],
                                );
                            }
                            ExhaustiveOp::Rebase => {
                                now += 100;
                                s_inc.rebase = Some(Vec::new());
                                s_full.rebase = Some(Vec::new());
                            }
                        }
                        sync_step(&mut s_inc, &mut s_full, now);
                    }
                    let mut guard = cx_inc.memory.lock();
                    let slot = guard.slot::<HistoryExtractAnchor>(&slot_key);
                    incremental_hits += slot.incremental_hits;
                    full_fallbacks += slot.full_fallbacks;
                }
            }
        }
        assert_eq!(total_steps, 9 * 9 * 9 * 3);
        assert_eq!(published_local, 9 * 9 * 9);
        assert!(incremental_hits > 0);
        assert!(full_fallbacks > 0);
    }
}
