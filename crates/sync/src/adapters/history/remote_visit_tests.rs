use std::cell::Cell;

use super::*;
use crate::adapters::data_engine::fake::{self, FakeEngine};
use crate::adapters::tests_support::MemoryTransport;
use state::sync_engine::Clock;
use state::sync_engine::scope::{
    Listing, ScopeOptions, ScopeState, SyncScopeArgs, Transport, TransportError, sync_scope,
};

const START: i64 = 1_750_000_000_000;
const PAGE: &str = "https://a.example/docs";
const ALIAS: &str = "https://a.example/docs/";
const OTHER: &str = "https://a.example/other";
const SCOPE: &str = "p:x";

thread_local! {
    static MONOTONIC: Cell<i64> = const { Cell::new(1000) };
    static FAST: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    pub(super) static WORK: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn note_extraction(cx: &ExtractContext, extraction: &Extraction) {
    WORK.update(|n| n + extraction.values.len());
    if cx.single_apply.is_some()
        && extraction.only_remove.is_some()
        && cx
            .state()
            .extracted(HISTORY)
            .is_some_and(|(_, before, _)| before != cx.state().base_writes(HISTORY))
    {
        let mut hits = FAST.get();
        hits[usize::from(cx.state().applying.is_none())] = true;
        FAST.set(hits);
    }
}

fn edit_history(host: &crate::host::SyncHost, edit: impl Fn(&mut History)) {
    host.update_state(|state| {
        let mut next = state.clone();
        let profile = next.engine_profile(&ProfileId::default_profile());
        let history = Arc::make_mut(&mut next.history).get_mut(&profile).unwrap();
        edit(Arc::make_mut(history));
        (Some(next), ())
    })
    .unwrap();
}

struct Device {
    cx: CycleContext,
    engine: Arc<FakeEngine>,
    state: ScopeState,
    launch: String,
    enabled: bool,
}

impl Device {
    fn new(name: &str, history: History) -> Self {
        let mut state = BrowserState::default();
        let profile = state.engine_profile(&ProfileId::default_profile());
        Arc::make_mut(&mut state.history).insert(profile, Arc::new(history));
        let (cx, engine) = fake::context(state, name);
        Self {
            cx,
            engine,
            state: ScopeState {
                joined: true,
                ..Default::default()
            },
            launch: "start".into(),
            enabled: true,
        }
    }

    fn history(&self) -> Arc<History> {
        self.cx
            .host
            .state()
            .history_of(&ProfileId::default_profile())
            .unwrap()
            .clone()
    }

    fn edit(&self, edit: impl Fn(&mut History)) {
        edit_history(&self.cx.host, edit);
        self.cx.view.refresh();
    }

    fn sync(
        &mut self,
        transport: &dyn Transport,
        now: i64,
        reference: bool,
    ) -> Result<(), TransportError> {
        let device = &self.cx.device_id;
        let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || now);
        let mut stamps = Clock::with_clock(device, None, clock.clone());
        for record in self.state.records.values() {
            stamps.observe(&record.h);
        }
        let profile = ProfileId::default_profile();
        let mut adapter =
            HistoryAdapter::new(self.cx.clone(), profile.clone()).with_clock(clock.clone());
        adapter.reference = reference;
        let mut adapters: Vec<Box<dyn Adapter>> = vec![];
        if self.enabled {
            adapters.push(Box::new(InTodaysNames(adapter)));
        }
        adapters.push(Box::new(InTodaysNames(
            crate::adapters::tabs::DeviceTabsAdapter::new(&self.cx, &profile, false),
        )));
        let mut adapters = crate::adapters::refreshing(&self.cx, Some(&profile), adapters);
        let result = sync_scope(SyncScopeArgs {
            scope: SCOPE,
            state: &mut self.state,
            transport,
            adapters: &mut adapters,
            clock: &mut stamps,
            device,
            now: &*clock,
            options: ScopeOptions {
                expired: Some(&expired),
                persist_applying: Some(Box::new(|_| {
                    self.cx.view.refresh();
                    Ok(())
                })),
                before_apply: Some(Box::new(|| drop(self.cx.view.refresh()))),
                launch: self.launch.clone(),
                monotonic: || MONOTONIC.get() as f64,
                through_sleep: &|| MONOTONIC.get(),
                ..ScopeOptions::default()
            },
        });
        self.cx.view.refresh();
        result.map(|_| ())
    }
}

#[test]
fn consecutive_remote_visits_touch_only_the_changed_rows() {
    let mut history = History::default();
    for i in 0..256 {
        history.record_visit(&format!("https://example.org/{i}"), "Seed", None, START);
    }
    let mut device = Device::new("AAAA", history);
    let folder = MemoryTransport::default();
    device.sync(&folder, START, false).unwrap();
    WORK.set(0);
    for i in 1..=3 {
        let now = START + i * 600_000;
        let url = format!("https://remote.example/{i}");
        let key = format!("{HISTORY}{url}");
        folder.inject_at(
            SCOPE,
            "BBBB",
            now,
            vec![
                (&key, json!({"t":"New","n":1,"vt":[now]})),
                ("tabs:BBBB", json!({"n":"B","tabs":[{"u":url,"t":"New"}]})),
            ],
        );
        device.sync(&folder, now, false).unwrap();
        assert_eq!(
            device.state.base_value("tabs:BBBB").unwrap()["tabs"][0]["u"],
            url
        );
    }
    device.sync(&folder, START + 2_000_000, false).unwrap();
    assert_eq!(device.history().len(), 259);
    assert_eq!(WORK.get(), 6);
}

#[derive(Default)]
struct Folder {
    files: MemoryTransport,
    fail: bool,
    reorder: bool,
}

impl Transport for Folder {
    fn write(&self, scope: &str, payload: &str) -> Result<String, TransportError> {
        if self.fail {
            return Err(TransportError::Failed("disk full".into()));
        }
        self.files.write(scope, payload)
    }

    fn read(&self, scope: &str, known: &[String]) -> Result<Listing, TransportError> {
        let mut listing = self.files.read(scope, known)?;
        if self.reorder {
            listing.files.reverse();
            listing.files.extend_from_within(..);
        }
        Ok(listing)
    }

    fn remove(&self, scope: &str, ids: &[String]) -> Result<(), TransportError> {
        self.files.remove(scope, ids)
    }
}

fn compare(steps: &[u8], history: History) {
    for tick in [0, 31_000] {
        compare_with_clock(steps, &history, tick);
    }
}

fn compare_with_clock(steps: &[u8], history: &History, tick: i64) {
    MONOTONIC.set(1000);
    let mut worlds = [false, true].map(|reference| {
        let devices = ["AAAA", "BBBB"].map(|name| Device::new(name, history.clone()));
        (reference, devices, Folder::default())
    });
    let mut now = START;
    for (i, &step) in steps.iter().enumerate() {
        MONOTONIC.update(|t| t + tick);
        let op = step / 2;
        now += match op {
            14 => -3_600_000,
            20 => 86_400_000,
            21 => HISTORY_KEPT_MS,
            _ => 600_000,
        };
        let outcomes = worlds.each_mut().map(|(reference, devices, folder)| {
            let d = &mut devices[usize::from(step % 2)];
            folder.fail = op == 11;
            folder.reorder = op == 12;
            d.engine.failing.lock().clear();
            match op {
                0..=2 => d.edit(|h| {
                    h.record_visit([PAGE, ALIAS, OTHER][usize::from(op)], "Doc", None, now)
                }),
                3 => d.edit(|h| {
                    h.set_title(PAGE, "Renamed");
                }),
                4 => d.edit(|h| {
                    h.remove(PAGE);
                }),
                5 => d.edit(|h| {
                    h.remove(PAGE);
                    h.remove(OTHER);
                }),
                6 => d.edit(|h| {
                    h.remove_between(now - 1_500_000, now);
                }),
                7 => d.edit(History::clear),
                8 => d.enabled = !d.enabled,
                9 => {
                    d.launch = format!("boot-{i}");
                    d.cx.memory.lock().clear();
                    crate::adapters::data_engine::install(&d.cx, d.engine.clone());
                    d.state = ScopeState::from_value(&d.state.to_value()).unwrap();
                }
                10 => d.engine.failing.lock().push("ac_history_add".into()),
                11 => d.edit(|h| h.record_visit("https://b.example/", "B", None, now)),
                13 => d.state.rebase = Some(vec![]),
                22 | 23 => d.edit(|h| {
                    let url = ["https://q.example?x=1", "https://q.example/?x=1"];
                    h.record_visit(url[usize::from(op - 22)], "Query", None, now);
                }),
                16..=19 => {
                    let host = d.cx.host.clone();
                    d.engine.answer(move |name, _| {
                        if name == "ac_history_add" {
                            edit_history(&host, |h| match op {
                                16 => h.record_visit("https://local.example/", "Local", None, now),
                                17 => h.record_visit(PAGE, "Local", None, now),
                                18 => {
                                    assert!(h.remove(OTHER));
                                }
                                _ => h.clear(),
                            });
                        }
                        None
                    });
                }
                _ => {}
            }
            let calls = d.engine.calls.lock().len();
            let result = d.sync(folder, now, *reference);
            if (16..=19).contains(&op) {
                d.engine.answer.lock().take();
                assert!(
                    d.engine.calls.lock()[calls..]
                        .iter()
                        .any(|(name, _)| name == "ac_history_add")
                );
            }
            result
        });
        let [(_, a, left), (_, b, right)] = &worlds;
        assert_eq!(outcomes[0], outcomes[1], "{steps:?} at {i}");
        assert_eq!(
            left.files.read(SCOPE, &[]),
            right.files.read(SCOPE, &[]),
            "{steps:?} at {i}"
        );
        for (x, y) in a.iter().zip(b) {
            assert_eq!(x.history(), y.history(), "{steps:?} at {i}");
            assert_eq!(*x.engine.calls.lock(), *y.engine.calls.lock());
            assert_eq!(x.state.visible(HISTORY), y.state.visible(HISTORY));
            assert_eq!(x.state.to_value(), y.state.to_value(), "{steps:?} at {i}");
        }
    }
}

#[test]
fn edits_during_remote_add_match_full_views() {
    for edit in [33, 35, 37, 39] {
        let mut history = History::default();
        history.record_visit("https://kept.example/", "Kept", None, START);
        compare(&[4, 31, 30, 0, edit, 31, 30, 31], history);
    }
}

#[test]
fn a_page_cleared_while_its_twin_arrives_is_deleted_everywhere() {
    for (kept, arriving) in [(45, 46), (47, 44)] {
        compare(&[kept, arriving, 39, 31, 30, 31], History::default());
    }
}

#[test]
fn remote_visits_across_days_match_full_views() {
    for jump in 40..=43 {
        for visit in [0, 2, 4] {
            compare(
                &[
                    4, 31, visit, 31, jump, 31, visit, 31, 30, visit, jump, 30, 31,
                ],
                History::default(),
            );
        }
    }
}

#[test]
fn remote_visits_match_full_views() {
    FAST.set([false; 2]);
    for mut n in 0..8usize.pow(4) {
        let actions = [0, 1, 2, 3, 8, 9, 30, 31];
        let steps: [u8; 4] = std::array::from_fn(|_| {
            let op = actions[n % 8];
            n /= 8;
            op
        });
        compare(&steps, History::default());
    }
    for seed in 0..2048 {
        let mut rng = 0x5eed_cafe_1234_5678u64 + seed;
        let mut steps = vec![0, 31, 4, 31, 0, 31];
        for _ in 0..20 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            steps.push((rng >> 59) as u8);
        }
        steps.extend([30, 31, 30]);
        compare(&steps, History::default());
    }
    assert_eq!(FAST.get(), [true, true]);
}

#[test]
fn remote_visit_at_capacity_matches_full_views() {
    let history = History::from_entries((1..MAX_ENTRIES).map(|i| {
        let kept = if i < 4 { 0 } else { HISTORY_KEPT_MS };
        let at = START - kept - 1 - i as i64;
        HistoryEntry {
            url: format!("https://old.example/{i}"),
            title: String::new(),
            favicon: None,
            visits: 1,
            last_visit: at,
            visit_times: vec![at],
            earlier_visit: None,
        }
    }));
    compare(&[0, 31, 31, 5, 30], history);
}

#[test]
fn edits_while_sync_is_disabled_are_published_after_reenabling() {
    let mut device = Device::new("AAAA", History::default());
    let folder = MemoryTransport::default();
    device.state.rebase = Some(Vec::new());
    device.sync(&folder, START, false).unwrap();
    let source = device.history();
    assert!(Arc::weak_count(&source) > 0);
    drop(source);
    device.enabled = false;
    device.edit(|h| h.record_visit(PAGE, "A", None, START + 1));
    device.sync(&folder, START + 2, false).unwrap();
    device.edit(|h| h.record_visit(OTHER, "B", None, START + 3));
    device.enabled = true;
    device.sync(&folder, START + 4, false).unwrap();
    assert_eq!(
        folder
            .all_ops()
            .iter()
            .filter(|(k, _)| k.starts_with(HISTORY))
            .count(),
        2
    );
}

#[test]
fn a_second_history_write_since_the_last_look_takes_the_full_path() {
    for second in [false, true] {
        let mut device = Device::new("AAAA", History::default());
        let folder = MemoryTransport::default();
        device.edit(|h| h.record_visit(OTHER, "Other", None, START));
        device.sync(&folder, START, false).unwrap();
        let (now, applied) = (START + 1_000, format!("{HISTORY}{PAGE}"));
        let visit = json!({"t": "New", "n": 1, "vt": [now]});
        folder.inject_at(SCOPE, "BBBB", now, vec![(&applied, visit)]);
        device.sync(&folder, now, false).unwrap();
        if second {
            let other = format!("{HISTORY}{OTHER}");
            device.state.put_base(&other, "1".into());
        }
        let mut cx = ExtractContext::new(&device.state, now);
        cx.single_apply = Some(&applied);
        let profile = ProfileId::default_profile();
        let memory = &device.cx.memory;
        let found = extract::extract_for_adapter(memory, &profile, device.history(), now, &cx);
        assert_eq!(found.only_remove.is_some(), !second);
    }
}
