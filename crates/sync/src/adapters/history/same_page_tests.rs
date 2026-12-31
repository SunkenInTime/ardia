use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Value, json};
use state::closed::ClosedTab;
use state::history::{History, HistoryEntry};
use state::omnibox::typed_redirects::RedirectVisit;
use state::sync::ProfileLink;
use state::sync_engine::scope::{
    Adapter, ScopeOptions, ScopeState, SyncScopeArgs, is_applied, sync_scope,
};
use state::sync_engine::{Clock, IndexMap, IndexSet, hlc_wall};
use state::{BrowserState, ProfileId};

use super::HistoryAdapter;
use super::before_18490::Before18490;
use super::{merge, plan_apply};
use crate::adapters::CycleContext;
use crate::adapters::data_engine::fake;
use crate::adapters::tests_support::MemoryTransport;

pub(super) const START: i64 = 1_750_000_000_000;
pub(super) const STEP: i64 = 600_000;
const PAGES: [&str; 2] = ["https://a.example/docs", "https://a.example/docs/"];
const DEVICES: [&str; 2] = ["AAAA", "BBBB"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Act {
    Visit(usize, usize),
    Delete(usize),
    Sync(usize),
}

const ACTS: [Act; 8] = [
    Act::Visit(0, 0),
    Act::Visit(0, 1),
    Act::Visit(1, 0),
    Act::Visit(1, 1),
    Act::Delete(0),
    Act::Delete(1),
    Act::Sync(0),
    Act::Sync(1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Version {
    Before,
    Now,
}

pub(super) struct Device {
    version: Version,
    name: &'static str,
    pub(super) cx: CycleContext,
    scope: ScopeState,
}

impl Device {
    fn new(name: &'static str, version: Version, entries: Vec<HistoryEntry>) -> Self {
        let mut state = BrowserState::default();
        let engine = state.engine_profile(&ProfileId::default_profile());
        Arc::make_mut(&mut state.history).insert(engine, Arc::new(History::from_entries(entries)));
        let scope = ScopeState {
            joined: true,
            ..ScopeState::default()
        };
        Device {
            version,
            name,
            cx: fake::context(state, name).0,
            scope,
        }
    }

    pub(super) fn edit(&self, change: impl Fn(&mut History)) {
        let profile = ProfileId::default_profile();
        self.cx.host.update_state(|state| {
            let mut next = state.clone();
            let engine = next.engine_profile(&profile);
            let mut history = (**next.history.get(&engine).unwrap()).clone();
            change(&mut history);
            Arc::make_mut(&mut next.history).insert(engine, Arc::new(history));
            (Some(next), ())
        });
        self.cx.view.refresh();
    }

    pub(super) fn sync(&mut self, transport: &MemoryTransport, at: i64) {
        let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || at);
        let adapter: Box<dyn Adapter> = match self.version {
            Version::Now => Box::new(
                HistoryAdapter::new(self.cx.clone(), ProfileId::default_profile())
                    .with_clock(clock.clone()),
            ),
            Version::Before => Box::new(Before18490 {
                cx: self.cx.clone(),
                now: at,
            }),
        };
        let mut stamps = Clock::with_clock(self.name, None, clock.clone());
        for record in self.scope.records.values() {
            stamps.observe(&record.h);
        }
        sync_scope(SyncScopeArgs {
            scope: "p:x",
            state: &mut self.scope,
            transport,
            adapters: &mut [adapter],
            clock: &mut stamps,
            device: self.name,
            now: &*clock,
            options: ScopeOptions::default(),
        })
        .expect("the sync runs");
        self.cx.view.refresh();
    }

    fn visits(&self) -> Option<Vec<i64>> {
        let state = self.cx.host.state();
        let history = state.history_of(&ProfileId::default_profile())?;
        let mut times = history.get(PAGES[0])?.visit_times.clone();
        times.sort_unstable();
        Some(times)
    }
}

struct End {
    lost: BTreeSet<(usize, i64)>,
    back: BTreeSet<(usize, i64)>,
    remaining: usize,
}

fn run(acts: &[Act], versions: [Version; 2]) -> End {
    let transport = MemoryTransport::default();
    let first = HistoryEntry {
        url: PAGES[1].into(),
        title: "Docs".into(),
        favicon: None,
        visits: 1,
        last_visit: START,
        visit_times: vec![START],
        earlier_visit: None,
    };
    let mut devices = [0, 1].map(|at| Device::new(DEVICES[at], versions[at], vec![first.clone()]));
    let mut now = START;
    let mut all = BTreeSet::from([START]);
    let mut deleted = BTreeSet::new();
    let mut tick = || {
        now += STEP;
        now
    };
    for device in [0, 1, 0, 1] {
        devices[device].sync(&transport, tick());
    }
    for act in acts {
        let at = tick();
        match *act {
            Act::Visit(device, page) => {
                all.insert(at);
                devices[device].edit(|history| history.record_visit(PAGES[page], "Docs", None, at));
            }
            Act::Delete(device) => {
                if let Some(visits) = devices[device].visits() {
                    deleted.extend(visits);
                    let scope = &devices[device].scope;
                    for (key, peer) in &devices[1 - device].scope.records {
                        if is_applied(scope, (&peer.o.0, peer.o.1))
                            && scope.records.get(key).is_some_and(|r| !r.v.is_null())
                            && let Some(shared) = super::history_value(Some(&peer.v))
                        {
                            deleted.extend(shared.vt);
                        }
                    }
                }
                devices[device].edit(|history| {
                    history.remove(PAGES[0]);
                });
            }
            Act::Sync(device) => devices[device].sync(&transport, at),
        }
    }
    for device in [0, 1].repeat(5) {
        devices[device].sync(&transport, tick());
    }
    let mut end = End {
        lost: BTreeSet::new(),
        back: BTreeSet::new(),
        remaining: 0,
    };
    for (at, device) in devices.iter().enumerate() {
        let left: BTreeSet<i64> = device.visits().unwrap_or_default().into_iter().collect();
        end.remaining += left.len();
        end.lost.extend(
            all.difference(&deleted)
                .filter(|v| !left.contains(v))
                .map(|v| (at, *v)),
        );
        end.back
            .extend(deleted.intersection(&left).map(|v| (at, *v)));
    }
    end
}

#[test]
fn a_pending_union_of_visits_does_not_undo_a_deletion() {
    use Act::{Delete, Sync, Visit};
    for a in 0..2 {
        let b = 1 - a;
        for first in 0..2 {
            for settled in [false, true] {
                let mut acts = vec![
                    Visit(first, 1),
                    Visit(1 - first, 1),
                    Sync(a),
                    Sync(b),
                    Sync(a),
                ];
                if settled {
                    acts.extend([Sync(a), Sync(b)]);
                }
                acts.extend([Delete(b), Sync(b)]);
                let end = run(&acts, [Version::Now; 2]);
                assert_eq!(end.remaining, 0, "{acts:?} restored {:?}", end.back);
            }
        }
    }
}

#[test]
fn moving_to_a_new_address_keeps_visits_the_peer_did_not_merge() {
    use Act::{Delete, Sync, Visit};
    use Version::{Before, Now};
    for (versions, acts) in [
        (
            [Now, Now],
            vec![Visit(0, 0), Visit(1, 0), Sync(1), Delete(1)],
        ),
        (
            [Before, Now],
            vec![Visit(1, 0), Visit(0, 0), Sync(0), Delete(0), Sync(1)],
        ),
        (
            [Now, Before],
            vec![Visit(0, 1), Sync(0), Visit(1, 0), Sync(1), Delete(1)],
        ),
    ] {
        let end = run(&acts, versions);
        assert!(end.lost.is_empty(), "{acts:?} lost {:?}", end.lost);
    }
}

#[test]
fn only_a_new_visit_beats_a_deletion_while_a_merge_is_pending() {
    for delay in [STEP, 20 * 86_400_000] {
        for revisit in [false, true] {
            let transport = MemoryTransport::default();
            let mut device = Device::new("AAAA", Version::Now, vec![docs_at(START)]);
            device.sync(&transport, START + STEP);
            let visited = START + 2 * STEP;
            let at = visited + STEP;
            let (key, other) = visits_of(PAGES[1], &[visited]);
            transport.inject_at("p:x", "BBBB", at, vec![(&key, other)]);
            device.sync(&transport, at + STEP);
            assert_eq!(device.visits(), Some(vec![START, visited]));
            let deleted = at + 2 * STEP;
            transport.inject_at("p:x", "BBBB", deleted, vec![(&key, Value::Null)]);
            let later = deleted + delay;
            if revisit {
                device.edit(|history| history.record_visit(PAGES[1], "Docs", None, later));
            }
            device.sync(&transport, later + STEP);
            assert_eq!(device.scope.records[&key].v.is_null(), !revisit);
            assert_eq!(
                device.visits().map(|v| *v.last().unwrap()),
                revisit.then_some(later)
            );
        }
    }
}

#[test]
fn a_visit_made_after_a_record_was_accepted_beats_an_earlier_stamped_deletion() {
    for from_peer in [true, false] {
        for revisit in [true, false] {
            let transport = MemoryTransport::default();
            let mut device = Device::new("AAAA", Version::Now, vec![docs_at(START)]);
            device.sync(&transport, START + STEP);
            let ahead = START + 8 * STEP;
            let shared = START + 2 * STEP;
            let (key, record) = visits_of(PAGES[1], &[shared]);
            if from_peer {
                transport.inject_at("p:x", "BBBB", ahead, vec![(&key, record)]);
                device.sync(&transport, shared + STEP);
            } else {
                device.edit(|history| history.record_visit(PAGES[1], "Docs", None, shared));
                device.sync(&transport, ahead);
            }
            let later = START + 5 * STEP;
            if revisit {
                device.edit(|history| history.record_visit(PAGES[1], "Docs", None, later));
            }
            let deleted = ahead + STEP;
            transport.inject_at("p:x", "BBBB", deleted, vec![(&key, Value::Null)]);
            device.sync(&transport, deleted + STEP);
            let case = format!("from peer {from_peer}, revisit {revisit}");
            assert_eq!(device.scope.records[&key].v.is_null(), !revisit, "{case}");
            assert_eq!(
                device.visits().is_some_and(|v| v.contains(&later)),
                revisit,
                "{case}"
            );
        }
    }
}

fn orders(length: usize) -> Vec<Vec<Act>> {
    (0..length).fold(vec![Vec::new()], |orders, _| {
        orders
            .iter()
            .flat_map(|order| ACTS.map(|act| [order.as_slice(), &[act]].concat()))
            .collect()
    })
}

type Found = BTreeMap<String, (usize, Vec<Vec<Act>>)>;

fn note(found: &mut Found, what: &str, order: &[Act]) {
    let nobody = !order.iter().any(|act| matches!(act, Act::Delete(_)));
    let what = [what, if nobody { ", nobody deleted" } else { "" }].concat();
    let (count, first) = found.entry(what).or_default();
    *count += 1;
    if first.len() < 4 {
        first.push(order.to_vec());
    }
}

fn look(order: &[Act], found: &mut Found) {
    use Version::{Before, Now};
    let before = run(order, [Before, Before]);
    for (what, now) in [
        (["now+now lost", "now+now back"], [Now, Now]),
        (["now+before lost", "now+before back"], [Now, Before]),
        (["before+now lost", "before+now back"], [Before, Now]),
    ] {
        let now = run(order, now);
        if !now.lost.is_subset(&before.lost) {
            note(found, what[0], order);
        }
        if !now.back.is_subset(&before.back) {
            note(found, what[1], order);
            if before.lost.is_empty() && before.back.is_empty() {
                note(found, &[what[1], " where before was right"].concat(), order);
            }
        }
        if what[0] == "now+now lost" && !now.lost.is_empty() {
            note(found, "still lost with now+now", order);
        }
    }
    if !before.lost.is_empty() {
        note(found, "(lost before)", order);
    }
    if !before.back.is_empty() {
        note(found, "(back before)", order);
    }
}

#[test]
fn no_order_of_visits_deletions_and_syncs_loses_a_page_at_its_other_address() {
    let longest = std::env::var("SAME_PAGE_STEPS").map_or(5, |steps| steps.parse().unwrap());
    let orders: Vec<Vec<Act>> = (1..=longest).flat_map(orders).collect();
    let workers = std::thread::available_parallelism().map_or(4, usize::from);
    let found = std::thread::scope(|scope| {
        let parts: Vec<_> = orders
            .chunks(orders.len().div_ceil(workers))
            .map(|part| {
                scope.spawn(move || {
                    let mut found = Found::new();
                    for order in part {
                        look(order, &mut found);
                    }
                    found
                })
            })
            .collect();
        let mut all = Found::new();
        for part in parts {
            for (what, (count, mut first)) in part.join().unwrap() {
                let entry = all.entry(what).or_default();
                entry.0 += count;
                entry.1.append(&mut first);
            }
        }
        all
    });
    let report: Vec<String> = found
        .iter()
        .map(|(what, (count, first))| {
            let shortest = first.iter().min_by_key(|order| order.len());
            format!("{what}: {count} of {}, such as {shortest:?}", orders.len())
        })
        .collect();
    let report = report.join("\n");
    if longest > 5 {
        eprintln!("{report}");
    }
    let count = |what: &str| found.get(what).map_or(0, |(count, _)| *count);
    let unwanted = [
        "still lost with now+now, nobody deleted",
        "now+now lost, nobody deleted",
        "now+before lost, nobody deleted",
        "before+now lost, nobody deleted",
        "now+now lost",
    ];
    for what in unwanted {
        assert_eq!(count(what), 0, "{what}\n{report}");
    }
    if longest <= 5 {
        assert_eq!(count("now+before lost"), 0, "{report}");
        assert_eq!(count("before+now lost"), 0, "{report}");
        let returned = |pair: &str| count(&format!("{pair} back where before was right"));
        let returned = ["now+now", "now+before", "before+now"].map(returned);
        for (count, limit) in returned.into_iter().zip([3, 3, 0]) {
            assert!(count <= limit, "{returned:?}\n{report}");
        }
    }
    assert!(count("(lost before), nobody deleted") > 0, "{report}");
}

#[test]
fn deleting_a_page_with_two_live_addresses_and_opening_another_deletes_both() {
    let transport = MemoryTransport::default();
    let page = |url: String| HistoryEntry {
        url,
        title: "Docs".into(),
        favicon: None,
        visits: 1,
        last_visit: START,
        visit_times: vec![START],
        earlier_visit: None,
    };
    let others = (0..600).map(|at| format!("https://other{at}.example/"));
    let pages: Vec<_> = [PAGES[1].to_owned()]
        .into_iter()
        .chain(others)
        .map(page)
        .collect();
    let mut devices = DEVICES.map(|name| Device::new(name, Version::Now, pages.clone()));
    let mut now = START;
    let mut tick = || {
        now += STEP;
        now
    };
    for device in [0, 1, 0, 1] {
        devices[device].sync(&transport, tick());
    }
    for (device, page) in [(0, 0), (1, 1)] {
        let at = tick();
        devices[device].edit(|history| history.record_visit(PAGES[page], "Docs", None, at));
    }
    for device in [1, 0, 1, 0, 1, 0] {
        devices[device].sync(&transport, tick());
    }
    let is_live = |device: &Device, page: &str| {
        let record = device.scope.records.get(&format!("h:{page}"));
        record.is_some_and(|record| !record.v.is_null())
    };
    assert!(PAGES.iter().all(|page| is_live(&devices[0], page)));
    let elsewhere = tick();
    devices[0].edit(|history| history.record_visit("https://b.example/", "B", None, elsewhere));
    devices[0].sync(&transport, tick());
    let elsewhere = tick();
    devices[0].edit(|history| {
        history.remove(PAGES[0]);
        history.record_visit("https://c.example/", "C", None, elsewhere);
    });
    devices[0].sync(&transport, tick());
    assert!(!PAGES.iter().any(|page| is_live(&devices[0], page)));
    devices[1].sync(&transport, tick());
    assert_eq!(devices.map(|device| device.visits()), [None, None]);
}

fn visits_of(url: &str, times: &[i64]) -> (String, Value) {
    let value = json!({ "t": "Docs", "n": times.len(), "vt": times });
    (format!("h:{url}"), value)
}

#[test]
fn the_oldest_of_three_addresses_is_listed_in_whatever_order_they_arrive() {
    let addresses = [PAGES[0], PAGES[1], "https://a.example/docs#part"];
    let records = [100, 300, 200].map(|minutes| START + minutes);
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        for together in [true, false] {
            let mut history = History::default();
            let mut visible = IndexMap::new();
            let mut changed = IndexSet::new();
            for at in order {
                let (key, value) = visits_of(addresses[at], &[records[at]]);
                visible.insert(key.clone(), value);
                changed.insert(key);
                if !together || changed.len() == 3 {
                    let plan = plan_apply(&history, &visible, &changed, START + STEP).unwrap();
                    history = merge::merged_history(&history, &plan.updates).unwrap_or(history);
                    changed.clear();
                }
            }
            let listed = history.get(PAGES[0]).unwrap();
            assert_eq!(listed.url, PAGES[0], "{order:?} {together}");
            assert_eq!(listed.visit_times, [100, 200, 300].map(|at| START + at));
        }
    }
}

pub(super) type Engine = Arc<fake::FakeEngine>;

const REDIRECTS: [(&str, &str); 4] = [
    ("https://to-slash.example/", PAGES[1]),
    ("https://to-plain.example/", PAGES[0]),
    (PAGES[1], "https://landed.example/"),
    ("https://other.example/", "https://unrelated.example/"),
];

pub(super) fn type_redirect(state: &mut BrowserState, url: &str, target_url: &str) {
    let engine = state.engine_profile(&ProfileId::default_profile());
    let visit = RedirectVisit {
        url,
        target_url,
        title: "",
        favicon: None,
        at: START,
        counts_visit: true,
    };
    assert!(Arc::make_mut(&mut state.typed_redirects).upsert(&engine, visit));
}

pub(super) fn redirects(device: &Device) -> BTreeSet<String> {
    let state = device.cx.host.state();
    let shown = state.suggestion_redirects(&ProfileId::default_profile());
    shown.iter().map(|row| row.url.clone()).collect()
}

pub(super) fn all_redirects() -> BTreeSet<String> {
    REDIRECTS.map(|(url, _)| url.to_owned()).into()
}

fn unrelated_redirects() -> BTreeSet<String> {
    BTreeSet::from([REDIRECTS[3].0.to_owned()])
}

pub(super) fn closed_tab(url: &str) -> ClosedTab {
    let tab = json!({ "url": url, "profileId": "default" });
    let closed = json!({ "id": url, "closedAt": START, "tab": tab });
    serde_json::from_value(closed).unwrap()
}

pub(super) fn with_closed_tabs(entries: Vec<HistoryEntry>) -> (Device, Engine) {
    let mut device = Device::new("AAAA", Version::Now, Vec::new());
    let profile = ProfileId::default_profile();
    let mut state = BrowserState::default();
    let engine_profile = state.engine_profile(&profile);
    let closed = entries.iter().map(|entry| closed_tab(&entry.url));
    Arc::make_mut(&mut state.closed).tabs = closed.collect::<Vec<_>>().into();
    let history = History::from_entries(entries);
    Arc::make_mut(&mut state.history).insert(engine_profile, Arc::new(history));
    for (url, target_url) in REDIRECTS {
        type_redirect(&mut state, url, target_url);
    }
    let (cx, engine) = fake::context(state, "AAAA");
    let link = ProfileLink {
        sync_id: "default".into(),
        enabled: true,
        extra: Default::default(),
    };
    cx.doc.lock().profiles.insert("default".into(), link);
    cx.doc.lock().types.insert("tabs".into(), true);
    device.cx = cx;
    (device, engine)
}

fn docs_at(at: i64) -> HistoryEntry {
    HistoryEntry {
        url: PAGES[1].into(),
        title: "Docs".into(),
        favicon: None,
        visits: 1,
        last_visit: at,
        visit_times: vec![at],
        earlier_visit: None,
    }
}

fn deleted_in(engine: &Engine) -> BTreeSet<String> {
    let calls = engine.calls.lock();
    let urls = calls
        .iter()
        .filter(|(name, _)| name == "ac_history_delete_urls")
        .flat_map(|(_, args)| args["urls"].as_array().unwrap().clone());
    urls.map(|url| url.as_str().unwrap().to_owned()).collect()
}

#[test]
fn only_a_page_that_a_person_deleted_leaves_the_closed_tabs_and_typed_redirects() {
    let later = START + 2 * STEP;
    let moved = visits_of(PAGES[0], &[START, later]);
    let revisited = visits_of(PAGES[0], &[later]);
    let slashed = format!("h:{}", PAGES[1]);
    let cases = [
        ("moved in one file", &moved, ["BBBB", "BBBB"], true, 1),
        ("moved in two files", &moved, ["BBBB", "BBBB"], false, 1),
        (
            "deleted and visited again",
            &revisited,
            ["BBBB", "BBBB"],
            true,
            0,
        ),
        (
            "deleted on a third device",
            &moved,
            ["BBBB", "CCCC"],
            false,
            0,
        ),
    ];
    for (what, (docs, value), [visitor, deleter], one_file, closed) in cases {
        let (mut device, engine) = with_closed_tabs(vec![docs_at(START)]);
        let transport = MemoryTransport::default();
        device.sync(&transport, START + STEP);
        let at = START + 3 * STEP;
        let visit = (docs.as_str(), value.clone());
        let deletion = (slashed.as_str(), Value::Null);
        if one_file {
            transport.inject_at("p:x", visitor, at, vec![visit, deletion]);
        } else {
            transport.inject_at("p:x", visitor, at, vec![visit]);
            transport.inject_at("p:x", deleter, at + 1, vec![deletion]);
        }
        device.sync(&transport, at + STEP);
        let state = device.cx.host.state();
        assert_eq!(state.closed.tabs.len(), closed, "{what}");
        let left = [unrelated_redirects(), all_redirects()];
        assert_eq!(redirects(&device), left[closed], "{what}");
        assert!(device.visits().is_some(), "{what}");
        assert!(deleted_in(&engine).is_empty(), "{what}");
    }
}

#[test]
fn typed_redirects_go_exactly_when_the_closed_tab_goes_in_every_order() {
    let (mut kept, mut gone) = (0, 0);
    for order in (1..=4).flat_map(orders) {
        let transport = MemoryTransport::default();
        let (listening, _engine) = with_closed_tabs(vec![docs_at(START)]);
        let acting = Device::new(DEVICES[1], Version::Now, vec![docs_at(START)]);
        let mut devices = [listening, acting];
        let mut now = START;
        let sync = |devices: &mut [Device; 2], device: usize, now: &mut i64| {
            *now += STEP;
            devices[device].sync(&transport, *now);
            let tabs = devices[0].cx.host.state().closed.tabs.len();
            let left = [unrelated_redirects(), all_redirects()];
            assert_eq!(redirects(&devices[0]), left[tabs], "{order:?}");
            tabs
        };
        for device in [0, 1, 0, 1] {
            sync(&mut devices, device, &mut now);
        }
        for act in &order {
            now += STEP;
            match *act {
                Act::Visit(device, page) => {
                    devices[device]
                        .edit(|history| history.record_visit(PAGES[page], "Docs", None, now));
                }
                Act::Delete(device) => devices[device].edit(|history| {
                    history.remove(PAGES[0]);
                }),
                Act::Sync(device) => {
                    sync(&mut devices, device, &mut now);
                }
            }
        }
        sync(&mut devices, 1, &mut now);
        match sync(&mut devices, 0, &mut now) {
            0 => gone += 1,
            _ => kept += 1,
        }
    }
    assert!(kept > 100 && gone > 100, "{kept} kept, {gone} gone");
}

#[test]
fn a_deleted_page_leaves_the_engine_at_every_address_even_without_the_old_record() {
    for forgets_the_record in [false, true] {
        let (mut device, engine) = with_closed_tabs(vec![docs_at(START)]);
        let transport = MemoryTransport::default();
        device.sync(&transport, START + STEP);
        let (docs, moved) = visits_of(PAGES[0], &[START, START + 2 * STEP]);
        let slashed = format!("h:{}", PAGES[1]);
        let at = START + 3 * STEP;
        let ops = vec![(docs.as_str(), moved), (slashed.as_str(), Value::Null)];
        transport.inject_at("p:x", "BBBB", at, ops);
        device.sync(&transport, at + STEP);
        if forgets_the_record {
            device.scope.drop_record(&slashed);
        }
        let at = at + 2 * STEP;
        transport.inject_at("p:x", "BBBB", at, vec![(&docs, Value::Null)]);
        device.sync(&transport, at + STEP);
        assert!(device.visits().is_none());
        assert!(device.cx.host.state().closed.tabs.is_empty());
        assert_eq!(redirects(&device), unrelated_redirects());
        assert_eq!(deleted_in(&engine), PAGES.map(str::to_owned).into());
    }
}

#[test]
fn the_deletion_of_an_address_unused_for_long_is_kept_as_long_as_any_other() {
    const DAY: i64 = 86_400_000;
    for (days, is_dated_back) in [(10, true), (20, false)] {
        let mut device = Device::new("AAAA", Version::Now, vec![docs_at(START)]);
        let transport = MemoryTransport::default();
        device.sync(&transport, START + STEP);
        let at = START + days * DAY;
        device.edit(|history| history.record_visit(PAGES[0], "Docs", None, at));
        device.sync(&transport, at + STEP);
        let deletion = &device.scope.records[&format!("h:{}", PAGES[1])];
        assert!(deletion.v.is_null());
        assert_eq!(hlc_wall(&deletion.h) < at, is_dated_back, "{days} days");
    }
}
