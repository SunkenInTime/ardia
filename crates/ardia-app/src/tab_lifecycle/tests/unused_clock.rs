use super::*;
use crate::tab_lifecycle::hidden_time::steady_time;

const HOUR_MS: Millis = 60 * MINUTE_MS;
const WINDOW_MS: Millis = HOUR_MS;
const RETRY_STEP_MS: Millis = 3 * UNUSED_SWEEP_MS;
const ENGINE_LAG_MS: Millis = 2_000;
const RECENTLY_VISIBLE: i32 = 7;
const STEADY: SystemState = SystemState {
    on_battery: false,
    battery_level: Some(1.0),
    low_power_mode: false,
    memory_pressure: MemoryPressure::Normal,
    physical_memory: 16 << 30,
    power_unread: false,
};

#[derive(Clone, Copy, Debug)]
enum Step {
    Nothing,
    ClockBack,
    ClockForward,
    Visit,
    Refuse(i32),
    LetGo,
}

const STEPS: [Step; 9] = [
    Step::Nothing,
    Step::ClockBack,
    Step::ClockForward,
    Step::Visit,
    Step::Refuse(6),
    Step::Refuse(26),
    Step::Refuse(104),
    Step::Refuse(RECENTLY_VISIBLE),
    Step::LetGo,
];

struct Model {
    world: World,
    awake: BrowserState,
    window_ms: Millis,
    launched: (Millis, Instant),
    passed: Millis,
    clock_moved: Millis,
    hidden_at: Millis,
    engine_seen_at: Millis,
    keeps: Option<i32>,
    let_go_at: Millis,
    wakeups: u32,
}

impl Model {
    fn new() -> Self {
        let world = World::without_worker(1);
        world
            .engine
            .set_service_handler("ac_memory_saver", |_, _| Ok(json!({})));
        world.engine.set_sleeps_unused_natively(false);
        world.unused_after("1h");
        world.pump();
        Self {
            awake: (*world.app.store().snapshot()).clone(),
            window_ms: WINDOW_MS,
            world,
            launched: (100_000 * HOUR_MS + 10_000, Instant::now()),
            passed: 0,
            clock_moved: 0,
            hidden_at: 0,
            engine_seen_at: 0,
            keeps: None,
            let_go_at: 0,
            wakeups: 0,
        }
    }

    fn now(&self) -> Millis {
        let passed = Duration::from_millis(self.passed as u64);
        steady_time(self.launched, self.launched.1 + passed)
    }

    fn restart(&mut self) {
        (self.passed, self.clock_moved, self.wakeups) = (0, 0, 0);
        self.keeps = None;
        self.wake_unseen();
        {
            let mut bridge = self.world.app.bridge.lock();
            bridge.lifecycle.forget_tab(&self.world.hidden[0]);
            bridge.lifecycle.unused_slot = None;
        }
        self.visit();
        self.tick();
    }

    fn wake_unseen(&self) {
        self.world.app.store().replace(self.awake.clone());
        let mut bridge = self.world.app.bridge.lock();
        let runtime = bridge.runtime_mut(&self.world.hidden[0]);
        runtime.applied_mut().asleep = false;
    }

    fn visit(&mut self) {
        let tab = &self.world.hidden[0];
        let mut state = (*self.world.app.store().snapshot()).clone();
        let listed = Arc::make_mut(&mut state.tabs).get_mut(tab).unwrap();
        Arc::make_mut(listed).last_active_at = self.launched.0 + self.passed + self.clock_moved;
        self.world.app.store().replace(state);
        let now = self.now();
        let mut bridge = self.world.app.bridge.lock();
        bridge.lifecycle.note_on_screen(tab, now);
        bridge.lifecycle.note_off_screen(tab, now);
        self.hidden_at = self.passed;
        self.engine_seen_at = self.passed;
    }

    fn take(&mut self, step: Step) {
        let engine_saw = self.keeps == Some(RECENTLY_VISIBLE);
        if engine_saw && matches!(step, Step::Refuse(_) | Step::LetGo) {
            self.engine_seen_at = self.passed;
        }
        match step {
            Step::Nothing => {}
            Step::ClockBack => self.clock_moved -= 3 * HOUR_MS,
            Step::ClockForward => self.clock_moved += 3 * HOUR_MS,
            Step::Visit => self.visit(),
            Step::Refuse(code) => self.keeps = Some(code),
            Step::LetGo => {
                if self.keeps.take().is_some() {
                    self.let_go_at = self.passed;
                }
            }
        }
    }

    fn engine_hidden_ms(&self) -> Millis {
        if self.keeps == Some(RECENTLY_VISIBLE) {
            return 0;
        }
        (self.passed - self.engine_seen_at - ENGINE_LAG_MS).max(0)
    }

    fn tick(&self) -> usize {
        let page = self.world.engine_tab(&self.world.hidden[0]);
        let engine = &self.world.engine;
        engine.set_hidden_seconds(page, self.engine_hidden_ms() as f64 / 1000.0);
        let keeps = self.keeps.into_iter().chain([RECENTLY_VISIBLE]);
        engine.set_soft_keeps(page, keeps.collect());
        engine.take_calls();
        let app = &self.world.app;
        app.lifecycle_tick_at(STEADY, None, self.now());
        self.world.unused_asks().len()
    }

    fn wait(&self) -> Millis {
        let state = self.world.app.store().snapshot();
        let bridge = self.world.app.bridge.lock();
        let (now, at) = (self.now(), Instant::now());
        AppCoordinator::next_lifecycle_wait_locked(&bridge, &state, STEADY, now, at, false, true)
            .expect("a hidden page always has a next check")
            .as_millis() as Millis
    }

    fn needs_main(&self) -> bool {
        let state = self.world.app.store().snapshot();
        self.world
            .app
            .lifecycle_needs_main(&state, STEADY, self.now())
    }

    fn run_until(&mut self, end: Millis, path: &[Step]) -> Option<Millis> {
        loop {
            let wait = self.wait();
            if self.passed + wait > end {
                self.passed = end;
                return None;
            }
            assert!(wait > 0, "a loop without a pause, {path:?}");
            assert!(wait <= self.window_ms, "more than a full wait, {path:?}");
            self.passed += wait - 1;
            assert!(!self.needs_main(), "due before the timer, {path:?}");
            self.passed += 1;
            assert!(self.needs_main(), "the timer rang too early, {path:?}");
            self.wakeups += 1;
            assert_eq!(self.tick(), 1, "a wakeup that asks nothing, {path:?}");
            let hidden = self.passed - self.hidden_at;
            assert!(
                hidden >= self.window_ms,
                "asked after {hidden} ms, {path:?}"
            );
            let lets_go = self.keeps.is_none() && self.engine_hidden_ms() >= self.window_ms;
            let tab = &self.world.hidden[0];
            assert_eq!(self.world.asleep(tab), lets_go, "{path:?}");
            if lets_go {
                let bridge = self.world.app.bridge.lock();
                assert!(!bridge.lifecycle.unused_refused.contains_key(tab));
                return Some(self.passed);
            }
        }
    }

    fn check(&mut self, path: &[Step]) {
        self.restart();
        for step in path {
            self.take(*step);
            if self.run_until(self.passed + 25 * MINUTE_MS, path).is_some() {
                return;
            }
        }
        self.take(Step::LetGo);
        let could_sleep = self
            .let_go_at
            .max(self.engine_seen_at + WINDOW_MS + ENGINE_LAG_MS);
        let engine_saw = |step: &Step| matches!(step, Step::Refuse(RECENTLY_VISIBLE));
        let full_wait = if path.iter().any(engine_saw) {
            WINDOW_MS
        } else {
            0
        };
        let slept = self.run_until(could_sleep + full_wait + RETRY_STEP_MS, path);
        assert!(slept.is_some(), "still awake a retry step later, {path:?}");
    }

    fn sleeps_on_time_after_the_setting_goes_to_four_hours(&mut self, first: i32) {
        self.restart();
        self.keeps = Some(first);
        self.run_until(WINDOW_MS + MINUTE_MS, &[]);
        assert_eq!(self.wakeups, 1, "refused once at the old setting");
        self.world.unused_after("4h");
        self.window_ms = 4 * HOUR_MS;
        self.keeps = None;
        let slept = self.run_until(self.window_ms + 2 * UNUSED_SWEEP_MS, &[]);
        assert!(slept.is_some(), "a new full wait after code {first}");
    }

    fn next_try(&mut self) -> Millis {
        let wait = self.wait();
        self.passed += wait;
        assert_eq!(self.tick(), 1);
        wait
    }

    fn set_window(&mut self, value: &str, window_ms: Millis) {
        self.world.unused_after(value);
        self.window_ms = window_ms;
    }

    fn confirmed(value: &str, window_ms: Millis) -> Self {
        let mut model = Self::new();
        model.restart();
        model.set_window(value, window_ms);
        model.keeps = Some(RECENTLY_VISIBLE);
        assert_eq!(model.next_try(), window_ms);
        assert_eq!(model.next_try(), UNUSED_SWEEP_MS);
        model
    }

    fn tries_again_soon(&mut self, after: &str) {
        self.keeps = Some(RECENTLY_VISIBLE);
        self.next_try();
        assert_eq!(self.wait(), UNUSED_SWEEP_MS, "after {after}");
    }

    fn wakeups_in_a_day(&mut self, code: i32) -> u32 {
        self.restart();
        self.keeps = Some(code);
        self.run_until(WINDOW_MS + 24 * HOUR_MS - 1, &[]);
        self.wakeups
    }
}

#[test]
fn every_order_of_clock_changes_visits_and_refusals_sleeps_the_tab_on_time() {
    let mut model = Model::new();
    for path in 0..STEPS.len().pow(4) {
        let step = |at: u32| STEPS[path / STEPS.len().pow(at) % STEPS.len()];
        model.check(&[step(0), step(1), step(2), step(3)]);
    }
}

#[test]
fn a_tab_the_engine_keeps_all_day_wakes_the_app_less_than_every_ten_minutes() {
    let mut model = Model::new();
    let wakeups = [6, 26, 104, RECENTLY_VISIBLE].map(|code| model.wakeups_in_a_day(code));
    assert_eq!(wakeups, [98, 97, 97, 25]);
}

#[test]
fn a_refusal_at_an_older_setting_never_starts_a_new_full_wait() {
    for first in [26, RECENTLY_VISIBLE] {
        Model::new().sleeps_on_time_after_the_setting_goes_to_four_hours(first);
    }
}

#[test]
fn a_confirmed_refusal_repeats_the_full_wait_without_a_retry_in_between() {
    let mut model = Model::confirmed("1h", HOUR_MS);
    for _ in 0..3 {
        assert_eq!(model.next_try(), HOUR_MS);
    }
}

#[test]
fn a_confirmed_refusal_waits_no_longer_than_a_shorter_setting() {
    let mut model = Model::confirmed("4h", 4 * HOUR_MS);
    model.set_window("1h", HOUR_MS);
    assert_eq!(model.wait(), HOUR_MS);
    model.tries_again_soon("a shorter setting");
}

#[test]
fn a_confirmed_refusal_ends_with_whatever_breaks_the_row() {
    type Break = fn(&mut Model);
    let breaks: [(&str, Break); 7] = [
        ("typed text", |model| {
            model.keeps = Some(26);
            model.next_try();
        }),
        ("a longer setting", |model| {
            model.set_window("4h", 4 * HOUR_MS)
        }),
        ("a visit", Model::visit),
        ("a sleep", |model| {
            model.world.app.mark_slept(&model.world.hidden[0]);
            model.wake_unseen();
        }),
        ("a sleep over the budget", |model| {
            let (tab, now) = (&model.world.hidden[0], model.now());
            let mut bridge = model.world.app.bridge.lock();
            let book = &mut bridge.lifecycle;
            book.note_slept_over_budget(tab, now, MemoryPressure::Normal, None);
        }),
        ("closing", |model| {
            let mut bridge = model.world.app.bridge.lock();
            bridge.lifecycle.forget_tab(&model.world.hidden[0]);
        }),
        ("a late answer", |model| {
            model.passed += HOUR_MS + UNUSED_SWEEP_MS
        }),
    ];
    for (name, end) in breaks {
        let mut model = Model::confirmed("1h", HOUR_MS);
        end(&mut model);
        model.tries_again_soon(name);
    }
}

#[test]
fn a_page_opened_before_the_clock_went_back_still_counts_from_its_opening() {
    let world = World::new(1);
    let tab = &world.hidden[0];
    let mut state = (*world.app.store().snapshot()).clone();
    let now = lifecycle_now();
    let listed = Arc::make_mut(&mut state.tabs).get_mut(tab).unwrap();
    Arc::make_mut(listed).last_active_at = now + 3 * HOUR_MS;
    let later = now + WINDOW_MS;
    let facts = world
        .app
        .unused_facts(&state, &state.tabs[tab], &HashSet::new(), later);
    assert_eq!(
        unused_tabs_to_sleep(&[facts], later, WINDOW_MS).sleep,
        std::slice::from_ref(tab)
    );
}

#[test]
fn a_refusal_for_being_seen_moves_neither_sweeps_wait_to_a_full_one() {
    let (calm, critical) = (MemoryPressure::Normal, MemoryPressure::Critical);
    check_the_wait_after_a_refusal(calm, HOUR_MS, UNUSED_SWEEP_MS);
    check_the_wait_after_a_refusal(critical, 2 * MINUTE_MS, 2 * MINUTE_MS);
}

fn check_the_wait_after_a_refusal(then: MemoryPressure, hidden_ms: Millis, wait: Millis) {
    let world = World::without_worker(2);
    let tab = &world.hidden[0];
    world.engine.set_sleeps_unused_natively(false);
    world.unused_after("4h");
    let now = lifecycle_now() + 16 * HOUR_MS;
    let page = world.engine_tab(tab);
    world.engine.set_soft_keeps(page, vec![RECENTLY_VISIBLE]);
    let rules = |pressure, hidden_ms| SleepRules {
        tabs: 0,
        hidden_ms,
        pressure,
        per_tick: 4,
        every_ms: MINUTE_MS,
    };
    let sweep = |rules: &SleepRules, at: Millis| {
        let state = world.app.store().snapshot();
        let awake = world.app.awake_engine_tabs(&state);
        world.app.sweep(&state, &awake, rules, at, None);
    };
    sweep(&rules(MemoryPressure::Normal, HOUR_MS), now);
    assert!(!world.asleep(tab));
    assert!(!world.app.sleep_unused_tabs(now).contains(tab));
    world.engine.set_soft_keeps(page, Vec::new());
    let rules = rules(then, hidden_ms);
    sweep(&rules, now + wait - 1);
    assert!(!world.asleep(tab));
    sweep(&rules, now + wait);
    assert!(world.asleep(tab), "asked again after {wait} ms");
}
