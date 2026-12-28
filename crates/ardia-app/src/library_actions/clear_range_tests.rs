use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_state::history::{History, HistoryEntry};
use ardia_state::ids::IdGen;
use futures::channel::oneshot;
use futures::executor::LocalPool;
use futures::task::LocalSpawnExt;
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::coordinator::{AppCoordinator, CoordinatorConfig};
use crate::history_sync::{HELD_WORK, HistoryLoadState, engine_entries};

const BEFORE_AND_IN: &str = "https://before-and-in.example/";
const ONLY_IN: &str = "https://only-in.example/";
const ONLY_BEFORE: &str = "https://only-before.example/";
const AROUND: &str = "https://around.example/";
const NOT_IN_ENGINE: &str = "https://not-in-engine.example/";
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

fn not_in_engine() -> HistoryEntry {
    HistoryEntry {
        url: NOT_IN_ENGINE.into(),
        title: String::new(),
        favicon: None,
        visits: 2,
        last_visit: 30,
        visit_times: vec![10, 30],
    }
}

struct World {
    app: Arc<AppCoordinator>,
    engine: Arc<ardia_engine::MockBrowserEngine>,
    pool: RefCell<LocalPool>,
    answers: Arc<Mutex<Value>>,
    home: ardia_state::ProfileId,
    cleared: Option<oneshot::Receiver<bool>>,
    held_carry: RefCell<Option<std::sync::mpsc::Sender<()>>>,
}

impl World {
    fn new(a_page_leaves: bool) -> Self {
        let store = crate::test_fixtures::fresh_store(IdGen::with_launch("clear-range"));
        let engine = Arc::new(ardia_engine::MockBrowserEngine::started());
        let config = CoordinatorConfig {
            scratch: true,
            ..Default::default()
        };
        let app = AppCoordinator::new(Arc::new(store), engine.clone(), config);
        let answers = Arc::new(Mutex::new(rows(VISITED, a_page_leaves)));
        let told = answers.clone();
        engine.set_service_handler("ac_history_query", move |_, _| Ok(told.lock().clone()));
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
        };
        world.app.reload_engine_history(&world.home);
        world.settle();
        assert_eq!(world.visits(AROUND), Some(vec![10, 30, 50]));
        assert_eq!(world.visits(NOT_IN_ENGINE), Some(vec![10, 30]));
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
        let bridge = self.app.bridge.lock();
        match bridge.history_loaded.get(&self.home) {
            Some(HistoryLoadState::Pending(_)) => self.holds("ac_history_query").is_empty(),
            Some(HistoryLoadState::Carrying { .. }) => self.held_carry.borrow().is_none(),
            _ => false,
        }
    }

    fn carry(&self, a_page_leaves: bool) {
        let mut previous = engine_entries(&rows(VISITED, a_page_leaves));
        previous.push(not_in_engine());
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
        Some(entry.visit_times.clone())
    }

    fn clear(&mut self, site_data: bool) {
        let request = ardia_ui::ClearBrowsingData {
            history: true,
            site_data,
            since: Some(SINCE),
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
            Step::EngineReports => {
                self.app
                    .engine_history_changed(&ardia_engine::ServiceEvent {
                        topic: "history.changed".into(),
                        profile: Some("Default".into()),
                        off_the_record: false,
                        payload: json!({ "changes": [{ "kind": "deleted", "all": true }] }),
                    });
            }
        }
        self.settle();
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
                    let mut world = World::new(a_page_leaves);
                    let case = format!(
                        "{order:?}, reads {reads:b}, already {already:?}, a page leaves {a_page_leaves}"
                    );
                    world
                        .engine
                        .gate()
                        .hold_services(&["clearBrowsingData", "ac_history_query"]);
                    match already {
                        Already::Idle => {}
                        Already::Reading => {
                            world.app.reload_engine_history(&world.home);
                            world.settle();
                        }
                        Already::Carrying => world.carry(a_page_leaves),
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
                    }
                    if reads & 1 << order.len() != 0 {
                        world.answer_history_reads();
                        kept(&world, "at the end");
                    }
                    world.engine.gate().stop_holding();
                    world.answer_history_reads();
                    for (url, visits) in LEFT {
                        assert_eq!(world.visits(url).as_deref(), Some(*visits), "{url}: {case}");
                    }
                    assert_eq!(world.visits(NOT_IN_ENGINE), Some(vec![10]), "{case}");
                    assert_eq!(world.visits(ONLY_IN), None, "{case}");
                    assert!(world.finished_well(), "{case}");
                    walked += 1;
                }
            }
        }
    }
    assert_eq!(walked, 6 * (2 * 16 + 8 * 32));
}
