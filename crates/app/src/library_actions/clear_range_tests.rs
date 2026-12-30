use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use futures::executor::LocalPool;
use futures::task::LocalSpawnExt;
use parking_lot::Mutex;
use serde_json::{Value, json};
use state::history::{History, HistoryEntry, MAX_VISIT_TIMES};
use state::ids::IdGen;

use crate::coordinator::{AppCoordinator, CoordinatorConfig};
use crate::history_sync::{HELD_WORK, HistoryLoadState, RUNNING_WORK, engine_entries};

const BEFORE_AND_IN: &str = "https://before-and-in.example/";
const ONLY_IN: &str = "https://only-in.example/";
const ONLY_BEFORE: &str = "https://only-before.example/";
const AROUND: &str = "https://around.example/";
const NOT_IN_ENGINE: &str = "https://not-in-engine.example/";
const CARRIED: &str = "https://carried.example/";
const CARRIED_IN: &str = "https://carried-in.example/";
const AFTER_THE_CLEAR: &str = "https://after-the-clear.example/";
const SINCE: i64 = 20;
const STARTED_AT: i64 = 40;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    EngineForgets,
    HistoryAnswers,
    SiteDataAnswers,
    EngineReports,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Already {
    Idle,
    Reading,
    Carrying,
}

type Visits = [(&'static str, &'static [i64])];

const VISITED: &Visits = &[
    (BEFORE_AND_IN, &[10, 30]),
    (ONLY_IN, &[30]),
    (ONLY_BEFORE, &[10]),
    (AROUND, &[10, 30, 50]),
];
const LEFT: &Visits = &[
    (BEFORE_AND_IN, &[10]),
    (ONLY_BEFORE, &[10]),
    (AROUND, &[10, 50]),
];

fn rows(visits: &Visits, a_page_leaves: bool) -> Value {
    let rows: Vec<Value> = visits
        .iter()
        .filter(|(url, _)| a_page_leaves || *url != ONLY_IN)
        .map(|(url, at)| json!({ "u": url, "t": "", "n": at.len(), "v": at }))
        .collect();
    json!({ "entries": rows })
}

fn page(url: &str, visit_times: &[i64]) -> HistoryEntry {
    HistoryEntry {
        url: url.into(),
        title: String::new(),
        favicon: None,
        visits: visit_times.len() as u32,
        last_visit: *visit_times.last().unwrap(),
        visit_times: visit_times.to_vec(),
        earlier_visit: None,
    }
}

fn not_in_engine() -> HistoryEntry {
    HistoryEntry {
        visits: 80,
        earlier_visit: Some(10),
        ..page(NOT_IN_ENGINE, &[30; MAX_VISIT_TIMES])
    }
}

fn only_carried() -> [HistoryEntry; 2] {
    [page(CARRIED, &[10, 30]), page(CARRIED_IN, &[30])]
}

struct World {
    app: Arc<AppCoordinator>,
    engine: Arc<engine::MockBrowserEngine>,
    pool: RefCell<LocalPool>,
    answers: Arc<Mutex<Value>>,
    home: state::ProfileId,
    cleared: Option<oneshot::Receiver<bool>>,
    held_carry: RefCell<Option<std::sync::mpsc::Sender<()>>>,
    now: Arc<Mutex<Instant>>,
}

impl World {
    fn new(a_page_leaves: bool) -> Self {
        let store = crate::test_fixtures::fresh_store(IdGen::with_launch("clear-range"));
        let engine = Arc::new(engine::MockBrowserEngine::started());
        let config = CoordinatorConfig {
            scratch: true,
            ..Default::default()
        };
        let app = AppCoordinator::new(Arc::new(store), engine.clone(), config);
        let answers = Arc::new(Mutex::new(rows(VISITED, a_page_leaves)));
        let told = answers.clone();
        engine.set_service_handler("ac_history_query", move |_, _| Ok(told.lock().clone()));
        let now = Arc::new(Mutex::new(Instant::now()));
        let clock = now.clone();
        app.set_clock(move || *clock.lock());
        app.set_waker(|| {});
        app.start();
        let pool = LocalPool::new();
        let spawner = pool.spawner();
        app.attach_spawner(move |task| spawner.spawn_local(task).unwrap());
        let home = app.store().snapshot().profile_order[0].clone();
        let seen = History::from_entries([not_in_engine()]);
        let name = app.store().snapshot().engine_profile(&home);
        app.store()
            .commit_histories(|histories| histories.load(name, Arc::new(seen)));
        let world = World {
            app,
            engine,
            pool: RefCell::new(pool),
            answers,
            home,
            cleared: None,
            held_carry: RefCell::new(None),
            now,
        };
        world.app.reload_engine_history(&world.home);
        world.settle();
        assert_eq!(world.visits(AROUND), Some(vec![10, 30, 50]));
        let often = [vec![10], vec![30; MAX_VISIT_TIMES]].concat();
        assert_eq!(world.visits(NOT_IN_ENGINE), Some(often));
        world
    }

    fn holds(&self, service: &str) -> Vec<u64> {
        let held = self.engine.gate().held();
        held.iter()
            .filter(|held| held.kind.service_name() == Some(service))
            .map(|held| held.id)
            .collect()
    }

    fn waits(&self) -> bool {
        let held = isize::from(self.held_carry.borrow().is_some());
        let bridge = self.app.bridge.lock();
        let load = bridge.history_loaded.get(&self.home);
        let reads = matches!(load, Some(HistoryLoadState::Pending(_)));
        RUNNING_WORK.get() > held || reads && self.holds("ac_history_query").is_empty()
    }

    fn carry(&self, previous: impl IntoIterator<Item = HistoryEntry>) {
        let (resume, held) = std::sync::mpsc::channel();
        HELD_WORK.set(Some(held));
        *self.held_carry.borrow_mut() = Some(resume);
        self.app.bridge.lock().history_loaded.remove(&self.home);
        self.app.carry_alias_history(
            &self.app.store().snapshot(),
            &self.home,
            Arc::new(History::from_entries(previous)),
        );
        self.settle();
        assert!(HELD_WORK.take().is_none(), "a worker has the carry");
    }

    fn settle(&self) {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            self.pool.borrow_mut().run_until_stalled();
            let quiet = self.app.pump().rounds == 0;
            self.pool.borrow_mut().run_until_stalled();
            if quiet && !self.waits() {
                return;
            }
            assert!(Instant::now() < limit, "the app never came to rest");
            std::thread::yield_now();
        }
    }

    fn visits(&self, url: &str) -> Option<Vec<i64>> {
        let state = self.app.store().snapshot();
        let entry = state.history_of(&self.home)?.get(url)?;
        assert_eq!(entry.visit_times.iter().max(), Some(&entry.last_visit));
        let known = entry.earlier_visit.iter().chain(&entry.visit_times);
        Some(known.copied().collect())
    }

    fn saved(&self, url: &str) -> Option<Vec<i64>> {
        let state = self.app.store().snapshot();
        let saved = state.history.settled(&state.engine_profile(&self.home))?;
        Some(saved.get(url)?.visit_times.clone())
    }

    fn clear(&mut self, site_data: bool) {
        self.clear_since(Some(SINCE), site_data);
    }

    fn pass(&self, time: Duration) {
        *self.now.lock() += time;
        self.app.clock().moved();
        self.settle();
    }

    fn come_to_rest(&self) {
        self.engine.gate().stop_holding();
        for id in self.holds("clearBrowsingData") {
            self.engine.gate().release(id);
        }
        self.answer_history_reads();
        self.pass(Duration::from_secs(1));
    }

    fn clear_since(&mut self, since: Option<i64>, site_data: bool) {
        let request = ui::ClearBrowsingData {
            history: true,
            site_data,
            since,
            started_at: STARTED_AT,
        };
        let answer = self.app.clear_browsing_data_for(self.home.clone(), request);
        self.cleared = Some(answer);
    }

    fn answer_history_reads(&self) {
        for id in self.holds("ac_history_query") {
            self.engine.gate().release(id);
        }
        if let Some(resume) = self.held_carry.borrow_mut().take() {
            let _ = resume.send(());
        }
        self.settle();
    }

    fn finished_well(&mut self) -> bool {
        let mut cleared = self.cleared.take().unwrap();
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            self.settle();
            if let Some(complete) = cleared.try_recv().unwrap() {
                return complete;
            }
            assert!(Instant::now() < limit, "the clear never finished");
            std::thread::yield_now();
        }
    }

    fn take(&self, step: Step, clears: &[u64]) {
        match step {
            Step::EngineForgets => *self.answers.lock() = rows(LEFT, false),
            Step::HistoryAnswers => assert!(self.engine.gate().release(clears[0])),
            Step::SiteDataAnswers => assert!(self.engine.gate().release(clears[1])),
            Step::EngineReports => self.report_range(),
        }
        self.settle();
    }

    fn report_range(&self) {
        self.engine_reports(vec![json!({"kind":"deleted","since":SINCE})]);
    }

    fn report_wipe(&self) {
        self.engine_reports(vec![json!({"kind":"deleted","all":true})]);
    }

    fn engine_reports(&self, reports: Vec<Value>) {
        self.app.engine_history_changed(&engine::ServiceEvent {
            topic: "history.changed".into(),
            profile: Some("Default".into()),
            off_the_record: false,
            payload: json!({ "changes": reports }),
        });
    }

    fn holding_clears(a_page_leaves: bool) -> Self {
        let world = Self::new(a_page_leaves);
        let held = ["clearBrowsingData", "ac_history_query"];
        world.engine.gate().hold_services(&held);
        world
    }
}

fn orders(steps: &[Step]) -> Vec<Vec<Step>> {
    if steps.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for (at, first) in steps.iter().enumerate() {
        let mut rest = steps.to_vec();
        rest.remove(at);
        for mut order in orders(&rest) {
            order.insert(0, *first);
            all.push(order);
        }
    }
    all
}

fn possible(order: &[Step]) -> bool {
    let at = |step| order.iter().position(|taken| *taken == step);
    at(Step::EngineForgets) < at(Step::HistoryAnswers)
        && at(Step::EngineForgets) < at(Step::EngineReports)
}

#[test]
fn a_cleared_range_takes_only_its_own_visits_in_every_order() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let mut walked = 0;
    for site_data in [false, true] {
        let mut steps = vec![
            Step::EngineForgets,
            Step::HistoryAnswers,
            Step::EngineReports,
        ];
        steps.extend(site_data.then_some(Step::SiteDataAnswers));
        for order in orders(&steps).into_iter().filter(|order| possible(order)) {
            for reads in 0..1_u32 << (order.len() + 1) {
                for (already, a_page_leaves) in [
                    (Already::Idle, false),
                    (Already::Idle, true),
                    (Already::Reading, false),
                    (Already::Reading, true),
                    (Already::Carrying, false),
                    (Already::Carrying, true),
                ] {
                    let mut world = World::holding_clears(a_page_leaves);
                    let case = format!(
                        "{order:?}, reads {reads:b}, already {already:?}, a page leaves {a_page_leaves}"
                    );
                    match already {
                        Already::Idle => {}
                        Already::Reading => {
                            world.app.reload_engine_history(&world.home);
                            world.settle();
                        }
                        Already::Carrying => {
                            let listed = engine_entries(&rows(VISITED, a_page_leaves));
                            let unlisted = only_carried().into_iter().chain([not_in_engine()]);
                            world.carry(listed.into_iter().chain(unlisted));
                        }
                    }
                    world.clear(site_data);
                    world.settle();
                    let clears = world.holds("clearBrowsingData");
                    assert_eq!(clears.len(), 1 + usize::from(site_data), "{case}");
                    let kept = |world: &World, when: &str| {
                        for url in [BEFORE_AND_IN, ONLY_BEFORE, AROUND, NOT_IN_ENGINE] {
                            let visits = world.visits(url).unwrap_or_default();
                            assert!(visits.contains(&10), "{url} {when}: {case}");
                        }
                    };
                    for (at, step) in order.iter().enumerate() {
                        if reads & 1 << at != 0 {
                            world.answer_history_reads();
                        }
                        world.take(*step, &clears);
                        kept(&world, &format!("after {step:?}"));
                        if *step == Step::EngineReports {
                            assert_eq!(world.saved(NOT_IN_ENGINE), Some(vec![10]), "{case}");
                            assert_eq!(world.saved(ONLY_IN), None, "{case}");
                        }
                    }
                    if reads & 1 << order.len() != 0 {
                        world.answer_history_reads();
                        kept(&world, "at the end");
                    }
                    world.come_to_rest();
                    for (url, visits) in LEFT {
                        assert_eq!(world.visits(url).as_deref(), Some(*visits), "{url}: {case}");
                    }
                    assert_eq!(world.visits(NOT_IN_ENGINE), Some(vec![10]), "{case}");
                    assert_eq!(world.visits(ONLY_IN), None, "{case}");
                    let carried = (already == Already::Carrying).then(|| vec![10]);
                    assert_eq!(world.visits(CARRIED), carried, "{case}");
                    assert_eq!(world.saved(CARRIED), carried, "{case}");
                    assert_eq!(world.visits(CARRIED_IN), None, "{case}");
                    assert!(world.finished_well(), "{case}");
                    walked += 1;
                }
            }
        }
    }
    assert_eq!(walked, 6 * (2 * 16 + 8 * 32));
}

#[test]
fn sharing_that_starts_at_any_point_of_a_clear_keeps_what_the_clear_leaves() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let mut walked = 0;
    for site_data in [false, true] {
        let mut steps = vec![
            Step::EngineForgets,
            Step::HistoryAnswers,
            Step::EngineReports,
        ];
        steps.extend(site_data.then_some(Step::SiteDataAnswers));
        for order in orders(&steps).into_iter().filter(|order| possible(order)) {
            let answered =
                |step: &Step| matches!(step, Step::HistoryAnswers | Step::SiteDataAnswers);
            let cleared_at = order.iter().rposition(answered).unwrap();
            for shares_at in 0..=order.len() {
                for lands_at in shares_at..=order.len() {
                    let case = format!("{order:?}, shares at {shares_at}, lands at {lands_at}");
                    let mut world = World::holding_clears(false);
                    world.clear(site_data);
                    world.settle();
                    let clears = world.holds("clearBrowsingData");
                    for at in 0..=order.len() {
                        if at == shares_at {
                            world.carry(only_carried());
                        }
                        if at == lands_at {
                            world.answer_history_reads();
                        }
                        if let Some(step) = order.get(at) {
                            world.take(*step, &clears);
                        }
                    }
                    world.come_to_rest();
                    let shared_after = shares_at > cleared_at;
                    let carried = if shared_after { vec![10, 30] } else { vec![10] };
                    assert_eq!(world.visits(CARRIED), Some(carried), "{case}");
                    let carried_in = shared_after.then(|| vec![30]);
                    assert_eq!(world.visits(CARRIED_IN), carried_in, "{case}");
                    assert_eq!(world.visits(NOT_IN_ENGINE), Some(vec![10]), "{case}");
                    assert!(world.finished_well(), "{case}");
                    walked += 1;
                }
            }
        }
    }
    assert_eq!(walked, 2 * 10 + 8 * 15);
}

#[test]
fn a_copy_goes_on_through_ranges_but_never_through_a_wipe() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let cases: [(usize, &[usize], bool); 9] = [
        (0, &[], true),
        (0, &[1], false),
        (1, &[1], true),
        (1, &[2], false),
        (1, &[1, 1], false),
        (2, &[2], true),
        (2, &[1, 1], true),
        (2, &[3], false),
        (2, &[2, 1], false),
    ];
    for (clears, batches, stays) in cases {
        let mut world = World::holding_clears(false);
        for _ in 0..clears {
            world.clear(false);
            world.settle();
        }
        world.carry(only_carried());
        let mut pending = clears;
        for reports in batches {
            let changes = (0..*reports).map(|_| {
                if pending > 0 {
                    pending -= 1;
                    json!({"kind":"deleted","since":SINCE})
                } else {
                    json!({"kind":"deleted","all":true})
                }
            });
            world.engine_reports(changes.collect());
        }
        world.come_to_rest();
        let left = if clears > 0 { vec![10] } else { vec![10, 30] };
        let case = format!("{clears} range clears, reports {batches:?}");
        assert_eq!(world.visits(CARRIED), stays.then_some(left), "{case}");
    }
}

#[test]
fn a_late_range_still_preserves_visits_before_its_start() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for (refused, late_ms) in [(false, 0), (false, 999), (false, 1_000), (true, 0)] {
        let mut world = World::holding_clears(false);
        world.clear(true);
        world.settle();
        world.carry(only_carried());
        let clears = world.holds("clearBrowsingData");
        if refused {
            assert!(world.engine.gate().cancel(clears[0]));
            world.settle();
        } else {
            world.take(Step::HistoryAnswers, &clears);
        }
        world.pass(Duration::from_millis(late_ms));
        world.report_range();
        world.take(Step::SiteDataAnswers, &clears);
        world.come_to_rest();
        let case = format!("refused {refused}, {late_ms} ms late");
        assert_eq!(world.visits(CARRIED), Some(vec![10]), "{case}");
    }
}

#[test]
fn clearing_everything_leaves_nothing_of_a_running_copy() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for reports_first in [false, true] {
        for after_a_range in [false, true] {
            let mut world = World::holding_clears(false);
            if after_a_range {
                world.clear(false);
            }
            let clock_was_ahead = page(AFTER_THE_CLEAR, &[STARTED_AT + 20]);
            world.carry(only_carried().into_iter().chain([clock_was_ahead]));
            world.clear_since(None, false);
            world.settle();
            let clears = world.holds("clearBrowsingData");
            *world.answers.lock() = json!({ "entries": [] });
            if reports_first {
                world.report_wipe();
            }
            for id in clears {
                assert!(world.engine.gate().release(id));
            }
            world.settle();
            world.come_to_rest();
            let case = format!("reports first {reports_first}, after a range {after_a_range}");
            for url in [CARRIED, CARRIED_IN, AFTER_THE_CLEAR, NOT_IN_ENGINE] {
                assert_eq!(world.visits(url), None, "{url}: {case}");
            }
        }
    }
}

#[test]
fn a_wipe_before_the_engine_is_asked_to_clear_a_range_ends_the_copy() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let mut world = World::holding_clears(false);
    world.carry(only_carried());
    world.clear(false);
    assert!(world.holds("clearBrowsingData").is_empty());
    world.report_wipe();
    world.come_to_rest();
    assert!(world.finished_well());
    assert_eq!(world.visits(CARRIED), None);
}

#[test]
fn a_copy_never_shows_visits_from_before_a_wipe_that_reports_before_the_range() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for answered_at in 0..=2 {
        for lands_at in 0..=2 {
            for refused in [false, true] {
                let lands_with_no_clear_left = refused && (answered_at, lands_at) == (0, 0);
                if lands_with_no_clear_left {
                    continue;
                }
                let case = format!("answered {answered_at}, lands {lands_at}, refused {refused}");
                let mut world = World::holding_clears(false);
                world.clear(true);
                world.settle();
                world.carry(only_carried());
                let clear = world.holds("clearBrowsingData")[0];
                for at in 0..=2 {
                    if at == answered_at && refused {
                        assert!(world.engine.gate().cancel(clear));
                    } else if at == answered_at {
                        assert!(world.engine.gate().release(clear));
                    }
                    world.settle();
                    if at == lands_at {
                        world.answer_history_reads();
                    }
                    if at < 2 {
                        assert_eq!(world.visits(CARRIED), None, "before report {at}: {case}");
                        if at == 0 {
                            world.report_wipe();
                        } else {
                            world.report_range();
                        }
                        world.pass(Duration::from_millis(400));
                        assert_eq!(world.visits(CARRIED), None, "after report {at}: {case}");
                    }
                }
                world.come_to_rest();
                assert_eq!(world.visits(CARRIED), None, "{case}");
                assert_eq!(world.saved(CARRIED), None, "{case}");
            }
        }
    }
}

#[test]
fn chromium_deletions_leave_no_stale_visits_in_either_live_history() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for all in [false, true] {
        for reading in [false, true] {
            for clearing in [false, true] {
                let mut world = World::holding_clears(true);
                if reading {
                    world.app.reload_engine_history(&world.home);
                    world.settle();
                }
                if clearing {
                    world.clear(false);
                    world.settle();
                }
                let store = world.app.store();
                store
                    .dispatch_at(
                        state::Action::RecordTypedRedirect {
                            profile: world.home.clone(),
                            url: "https://typed.example/".into(),
                            target_url: ONLY_IN.into(),
                            title: String::new(),
                            favicon: None,
                            counts_visit: true,
                        },
                        30,
                    )
                    .unwrap();
                assert_eq!(store.snapshot().suggestion_redirects(&world.home).len(), 1);
                let deleted = if all {
                    *world.answers.lock() = json!({"entries":[]});
                    json!({"kind":"deleted","all":true})
                } else {
                    *world.answers.lock() = rows(LEFT, false);
                    json!({"kind":"deleted","since":30.0,"before":50.0})
                };
                world.engine_reports(vec![deleted]);
                let check = |world: &World| {
                    let state = world.app.store().snapshot();
                    let case = format!("all {all}, reading {reading}, clearing {clearing}");
                    for history in [
                        state.history_of(&world.home),
                        state.suggestion_history(&world.home),
                    ] {
                        let history = history.unwrap();
                        assert!(history.get(ONLY_IN).is_none(), "{case}");
                        if all {
                            assert!(history.is_empty(), "{case}");
                        } else {
                            assert_eq!(
                                history.get(AROUND).unwrap().visit_times,
                                [10, 50],
                                "{case}"
                            );
                            assert_eq!(
                                history.get(NOT_IN_ENGINE).unwrap().visit_times,
                                [10],
                                "{case}"
                            );
                        }
                    }
                    assert!(state.suggestion_redirects(&world.home).is_empty(), "{case}");
                };
                check(&world);
                world.come_to_rest();
                check(&world);
            }
        }
    }
}
