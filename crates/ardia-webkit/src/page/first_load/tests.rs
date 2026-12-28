use std::cell::RefCell;
use std::rc::Rc;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Restore(Vec<u8>),
    Load(String),
    Step(Step),
}

#[derive(Default)]
struct Page {
    slot: FirstLoadSlot,
    closed: Cell<bool>,
    navigated: Cell<bool>,
    cleared_generation: Cell<Option<u64>>,
    restores: Cell<bool>,
    calls: RefCell<Vec<Call>>,
    own: RefCell<OwnNavigations<u32>>,
    next_sent: Cell<u32>,
    in_flight: RefCell<Vec<u32>>,
}

impl Page {
    fn restoring() -> Rc<Self> {
        let page = Rc::new(Self::default());
        page.restores.set(true);
        page
    }

    fn navigate(&self, url: &str) {
        self.slot.disarm();
        self.navigated.set(true);
        self.calls.borrow_mut().push(Call::Load(url.to_owned()));
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    fn sent(&self) {
        let id = self.next_sent.get() + 1;
        self.next_sent.set(id);
        self.own.borrow_mut().sent(id);
        self.in_flight.borrow_mut().push(id);
    }

    fn provisional(&self, id: u32) -> bool {
        let by_page = self.own.borrow_mut().started_by_page(|sent| *sent == id);
        if by_page && self.slot.waiting() {
            self.slot.disarm();
        }
        by_page
    }

    fn settle(&self) {
        let started = std::mem::take(&mut *self.in_flight.borrow_mut());
        for id in started {
            assert!(!self.provisional(id), "a gate send counted as page-started");
        }
    }

    fn page_navigates(&self, url: &str) {
        assert!(self.provisional(0));
        self.navigated.set(true);
        self.calls.borrow_mut().push(Call::Load(url.to_owned()));
    }
}

struct Live(Rc<Page>);

impl StepTarget for Live {
    fn step(&self, step: Step) {
        self.0.calls.borrow_mut().push(Call::Step(step));
        self.0.sent();
    }
}

impl FirstLoadTarget for Live {
    fn owned(&self) -> bool {
        !self.0.closed.get()
    }
    fn armed(&self, ticket: u64) -> bool {
        self.0.slot.holds(ticket)
    }
    fn idle(&self) -> bool {
        !self.0.navigated.get() && self.0.calls.borrow().is_empty()
    }
    fn disarm(&self) {
        self.0.slot.disarm();
    }
    fn history_current(&self, generation: u64) -> bool {
        self.0.cleared_generation.get() != Some(generation)
    }
    fn restore(&self, state: &[u8]) -> bool {
        self.0
            .calls
            .borrow_mut()
            .push(Call::Restore(state.to_vec()));
        self.0.restores.get()
    }
    fn load(&self, url: &str) {
        self.0.calls.borrow_mut().push(Call::Load(url.to_owned()));
        self.0.sent();
    }
}

type Gate = Rc<RefCell<Vec<Box<dyn FnOnce()>>>>;
type Outcomes = Rc<RefCell<Vec<FirstLoadOutcome>>>;

fn restored_plan() -> FirstLoad {
    FirstLoad {
        url: "https://example.com/a".into(),
        history: Some(SavedHistory {
            state: [1, 2, 3].into(),
            generation: 7,
        }),
    }
}

fn begin(page: &Rc<Page>, plan: FirstLoad, gate: &Gate, outcomes: &Outcomes) -> u64 {
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(page);
    let held = gate.clone();
    let seen = outcomes.clone();
    begin_first_load(
        ticket,
        plan,
        move || weak.upgrade().map(Live),
        move |run| held.borrow_mut().push(run),
        move |outcome| seen.borrow_mut().push(outcome),
    );
    ticket
}

fn release(gate: &Gate) {
    let waiting = std::mem::take(&mut *gate.borrow_mut());
    for run in waiting {
        run();
    }
}

#[test]
fn restored_history_waits_for_the_content_rules_before_touching_the_page() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    assert!(page.calls().is_empty());
    assert!(outcomes.borrow().is_empty());
    release(&gate);
    assert_eq!(page.calls(), vec![Call::Restore(vec![1, 2, 3])]);
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Restored]);
}

#[test]
fn a_restore_that_leaves_no_current_item_loads_the_url_only_after_the_rules() {
    let page = Rc::new(Page::default());
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    assert!(page.calls().is_empty());
    release(&gate);
    assert_eq!(
        page.calls(),
        vec![
            Call::Restore(vec![1, 2, 3]),
            Call::Load("https://example.com/a".into())
        ]
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::RestoreFellBack]);
}

#[test]
fn a_plain_first_load_waits_for_the_content_rules() {
    let page = Rc::new(Page::default());
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    let plan = FirstLoad {
        url: "https://example.com/b".into(),
        history: None,
    };
    begin(&page, plan, &gate, &outcomes);
    assert!(page.calls().is_empty());
    release(&gate);
    assert_eq!(
        page.calls(),
        vec![Call::Load("https://example.com/b".into())]
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Loaded]);
}

#[test]
fn a_gate_that_is_already_open_restores_at_once() {
    let page = Page::restoring();
    let outcomes: Outcomes = Rc::default();
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(&page);
    let seen = outcomes.clone();
    begin_first_load(
        ticket,
        restored_plan(),
        move || weak.upgrade().map(Live),
        |run| run(),
        move |outcome| seen.borrow_mut().push(outcome),
    );
    assert_eq!(page.calls(), vec![Call::Restore(vec![1, 2, 3])]);
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Restored]);
    assert!(!page.slot.holds(ticket));
}

#[test]
fn closing_the_page_before_the_rules_drops_the_queued_restore() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    page.closed.set(true);
    release(&gate);
    assert!(page.calls().is_empty());
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Closed]);
}

#[test]
fn a_page_freed_before_the_rules_is_never_touched() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    let weak = Rc::downgrade(&page);
    drop(page);
    assert!(weak.upgrade().is_none());
    release(&gate);
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Closed]);
}

#[test]
fn a_newer_navigation_wins_over_the_queued_restore() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    page.navigate("https://example.com/newer");
    release(&gate);
    assert_eq!(
        page.calls(),
        vec![Call::Load("https://example.com/newer".into())]
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Superseded]);
}

#[test]
fn stop_before_the_rules_cancels_the_queued_restore() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    page.slot.disarm();
    release(&gate);
    assert!(page.calls().is_empty());
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Superseded]);
}

#[test]
fn a_rearmed_page_ignores_the_older_queued_restore() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    let older: Vec<Box<dyn FnOnce()>> = std::mem::take(&mut *gate.borrow_mut());
    let newer_plan = FirstLoad {
        url: "https://example.com/newer".into(),
        history: None,
    };
    begin(&page, newer_plan, &gate, &outcomes);
    for run in older {
        run();
    }
    assert!(page.calls().is_empty());
    release(&gate);
    assert_eq!(
        page.calls(),
        vec![Call::Load("https://example.com/newer".into())]
    );
    assert_eq!(
        *outcomes.borrow(),
        vec![FirstLoadOutcome::Superseded, FirstLoadOutcome::Loaded]
    );
}

#[test]
fn history_cleared_while_waiting_loads_the_url_without_the_old_history() {
    let page = Page::restoring();
    let gate: Gate = Rc::default();
    let outcomes: Outcomes = Rc::default();
    begin(&page, restored_plan(), &gate, &outcomes);
    page.cleared_generation.set(Some(7));
    release(&gate);
    assert_eq!(
        page.calls(),
        vec![Call::Load("https://example.com/a".into())]
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::HistoryCleared]);
}

#[test]
fn the_gate_runs_a_queued_first_load_at_most_once() {
    let page = Page::restoring();
    let outcomes: Outcomes = Rc::default();
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(&page);
    let seen = outcomes.clone();
    let mut kept: Option<Box<dyn FnOnce()>> = None;
    begin_first_load(
        ticket,
        restored_plan(),
        move || weak.upgrade().map(Live),
        |run| kept = Some(run),
        move |outcome| seen.borrow_mut().push(outcome),
    );
    let run = kept.expect("queued");
    run();
    let again = finish_first_load(&Live(page.clone()), ticket, restored_plan());
    assert_eq!(page.calls(), vec![Call::Restore(vec![1, 2, 3])]);
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Restored]);
    assert_eq!(again, FirstLoadOutcome::Superseded);
}

#[test]
fn every_interleaving_of_close_navigation_stop_and_the_rules_settles_on_one_owner() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Rules,
        Close,
        Navigate,
        Stop,
        ClearHistory,
    }
    let steps = [
        Step::Rules,
        Step::Close,
        Step::Navigate,
        Step::Stop,
        Step::ClearHistory,
    ];
    let mut explored = 0;
    for order in permutations(&steps) {
        for restores in [false, true] {
            let page = Rc::new(Page::default());
            page.restores.set(restores);
            let gate: Gate = Rc::default();
            let outcomes: Outcomes = Rc::default();
            let ticket = begin(&page, restored_plan(), &gate, &outcomes);
            let mut before_rules = Vec::new();
            for step in &order {
                match step {
                    Step::Rules => {
                        assert!(page.calls().is_empty() || page.navigated.get());
                        release(&gate);
                        break;
                    }
                    Step::Close => page.closed.set(true),
                    Step::Navigate if !page.closed.get() => page.navigate("https://example.com/n"),
                    Step::Navigate => {}
                    Step::Stop => page.slot.disarm(),
                    Step::ClearHistory => page.cleared_generation.set(Some(7)),
                }
                before_rules.push(*step);
            }
            let outcome = outcomes.borrow()[0];
            let closed = before_rules.iter().any(|s| matches!(s, Step::Close));
            let superseded = before_rules
                .iter()
                .any(|s| matches!(s, Step::Navigate | Step::Stop));
            let cleared = before_rules.iter().any(|s| matches!(s, Step::ClearHistory));
            let expected = if closed {
                FirstLoadOutcome::Closed
            } else if superseded {
                FirstLoadOutcome::Superseded
            } else if cleared {
                FirstLoadOutcome::HistoryCleared
            } else if restores {
                FirstLoadOutcome::Restored
            } else {
                FirstLoadOutcome::RestoreFellBack
            };
            assert_eq!(outcome, expected, "{order:?} restores={restores}");
            let restored = page
                .calls()
                .iter()
                .any(|call| matches!(call, Call::Restore(_)));
            assert_eq!(
                restored,
                matches!(
                    outcome,
                    FirstLoadOutcome::Restored | FirstLoadOutcome::RestoreFellBack
                )
            );
            assert!(!page.slot.holds(ticket) || outcome == FirstLoadOutcome::Closed);
            explored += 1;
        }
    }
    assert_eq!(explored, 240);
}

#[derive(Default)]
struct Rules {
    attached: Cell<bool>,
    waiting: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl Rules {
    fn when_ready(&self, run: Box<dyn FnOnce()>) {
        if self.attached.get() {
            run();
        } else {
            self.waiting.borrow_mut().push(run);
        }
    }

    fn attach(&self) {
        self.attached.set(true);
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        for run in waiting {
            run();
        }
    }
}

fn open_waiting(page: &Rc<Page>, url: &str, rules: &Rc<Rules>, outcomes: &Outcomes) {
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(page);
    let gate = rules.clone();
    let seen = outcomes.clone();
    let plan = FirstLoad {
        url: url.into(),
        history: None,
    };
    begin_first_load(
        ticket,
        plan,
        move || weak.upgrade().map(Live),
        move |run| gate.when_ready(run),
        move |outcome| seen.borrow_mut().push(outcome),
    );
}

fn load(page: &Rc<Page>, url: &str, rules: &Rc<Rules>, outcomes: &Outcomes) {
    if page.closed.get() {
        return;
    }
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(page);
    let gate = rules.clone();
    let seen = outcomes.clone();
    begin_navigation(
        ticket,
        url.into(),
        move || weak.upgrade().map(Live),
        move |run| gate.when_ready(run),
        move |outcome| seen.borrow_mut().push(outcome),
    );
}

fn loads(urls: &[&str]) -> Vec<Call> {
    urls.iter().map(|url| Call::Load((*url).into())).collect()
}

#[test]
fn a_typed_url_waits_for_the_content_rules_and_replaces_the_queued_first_load() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    open_waiting(&page, "https://example.com/first", &rules, &outcomes);
    load(&page, "https://example.com/typed", &rules, &outcomes);
    assert!(page.calls().is_empty());
    rules.attach();
    assert_eq!(page.calls(), loads(&["https://example.com/typed"]));
    assert_eq!(
        *outcomes.borrow(),
        vec![FirstLoadOutcome::Superseded, FirstLoadOutcome::Loaded]
    );
}

#[test]
fn the_newest_typed_url_wins_once_the_rules_attach() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    load(&page, "https://example.com/older", &rules, &outcomes);
    load(&page, "https://example.com/newer", &rules, &outcomes);
    rules.attach();
    assert_eq!(page.calls(), loads(&["https://example.com/newer"]));
    assert_eq!(
        *outcomes.borrow(),
        vec![FirstLoadOutcome::Superseded, FirstLoadOutcome::Loaded]
    );
}

#[test]
fn closing_the_page_drops_a_typed_url_waiting_for_the_rules() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    load(&page, "https://example.com/typed", &rules, &outcomes);
    page.closed.set(true);
    rules.attach();
    assert!(page.calls().is_empty());
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Closed]);
}

#[test]
fn a_typed_url_on_a_page_already_showing_a_site_still_loads_after_the_rules() {
    let page = Rc::new(Page::default());
    page.navigate("https://example.com/shown");
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    load(&page, "https://example.com/typed", &rules, &outcomes);
    assert_eq!(page.calls(), loads(&["https://example.com/shown"]));
    rules.attach();
    assert_eq!(
        page.calls(),
        loads(&["https://example.com/shown", "https://example.com/typed"])
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Loaded]);
}

#[test]
fn a_typed_url_loads_at_once_when_the_rules_are_already_attached() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    rules.attach();
    let outcomes: Outcomes = Rc::default();
    load(&page, "https://example.com/typed", &rules, &outcomes);
    assert_eq!(page.calls(), loads(&["https://example.com/typed"]));
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Loaded]);
}

#[test]
fn typed_urls_in_any_order_send_only_the_newest_request_once_the_rules_attach() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Rules,
        Close,
        Type(&'static str),
        Stop,
        Back,
    }
    const FIRST: &str = "https://example.com/first";
    const BACK: &str = "https://example.com/back";
    let steps = [
        Step::Rules,
        Step::Close,
        Step::Type("https://example.com/a"),
        Step::Type("https://example.com/b"),
        Step::Stop,
        Step::Back,
    ];
    let mut explored = 0;
    for order in permutations(&steps) {
        let page = Rc::new(Page::default());
        let rules = Rc::new(Rules::default());
        let outcomes: Outcomes = Rc::default();
        open_waiting(&page, FIRST, &rules, &outcomes);
        let mut queued = 1;
        let mut expected: Vec<&str> = Vec::new();
        let mut pending = Some(FIRST);
        let mut attached = false;
        let mut closed = false;
        for step in &order {
            match step {
                Step::Rules => {
                    rules.attach();
                    if !closed && let Some(url) = pending.take() {
                        expected.push(url);
                    }
                    pending = None;
                    attached = true;
                }
                Step::Close => {
                    page.closed.set(true);
                    closed = true;
                }
                Step::Type(url) => {
                    load(&page, url, &rules, &outcomes);
                    if !closed {
                        queued += 1;
                        if attached {
                            expected.push(url);
                        } else {
                            pending = Some(url);
                        }
                    }
                }
                Step::Stop if !closed => {
                    page.slot.disarm();
                    pending = None;
                }
                Step::Back if !closed => {
                    page.navigate(BACK);
                    pending = None;
                    expected.push(BACK);
                }
                Step::Stop | Step::Back => {}
            }
            if !attached {
                assert!(
                    page.calls()
                        .iter()
                        .all(|call| *call == Call::Load(BACK.into())),
                    "{order:?} sent a typed or first request before the rules attached"
                );
            }
        }
        assert_eq!(page.calls(), loads(&expected), "{order:?}");
        assert_eq!(outcomes.borrow().len(), queued, "{order:?}");
        let ran = outcomes
            .borrow()
            .iter()
            .filter(|outcome| **outcome == FirstLoadOutcome::Loaded)
            .count();
        assert_eq!(
            ran,
            expected.iter().filter(|url| **url != BACK).count(),
            "{order:?}"
        );
        explored += 1;
    }
    assert_eq!(explored, 720);
}

#[derive(Default)]
struct Worker {
    slot: FirstLoadSlot,
    closed: Cell<bool>,
    touched_after_close: Cell<usize>,
    loads: RefCell<Vec<String>>,
}

impl Worker {
    fn touch(&self) {
        if self.closed.get() {
            self.touched_after_close
                .set(self.touched_after_close.get() + 1);
        }
    }
}

struct HeldWorker(Rc<Worker>);

impl FirstLoadTarget for HeldWorker {
    fn owned(&self) -> bool {
        !self.0.closed.get()
    }
    fn armed(&self, ticket: u64) -> bool {
        self.0.touch();
        self.0.slot.holds(ticket)
    }
    fn idle(&self) -> bool {
        self.0.touch();
        self.0.loads.borrow().is_empty()
    }
    fn disarm(&self) {
        self.0.touch();
        self.0.slot.disarm();
    }
    fn history_current(&self, _generation: u64) -> bool {
        self.0.touch();
        false
    }
    fn restore(&self, _state: &[u8]) -> bool {
        self.0.touch();
        false
    }
    fn load(&self, url: &str) {
        self.0.touch();
        self.0.loads.borrow_mut().push(url.to_owned());
    }
}

type Answers = Rc<RefCell<Vec<(FirstLoadOutcome, bool)>>>;

const WORKER_URL: &str = "https://example.com/inbox";

fn open_worker(worker: &Rc<Worker>, rules: &Rc<Rules>, answers: &Answers) -> u64 {
    let ticket = worker.slot.arm();
    let weak = Rc::downgrade(worker);
    let gate = rules.clone();
    let seen = answers.clone();
    begin_worker_load(
        ticket,
        WORKER_URL.into(),
        move || weak.upgrade().map(HeldWorker),
        move |run| gate.when_ready(run),
        move |outcome, started| seen.borrow_mut().push((outcome, started.is_some())),
    );
    ticket
}

#[test]
fn a_worker_page_waits_for_the_content_rules_before_loading() {
    let worker = Rc::new(Worker::default());
    let rules = Rc::new(Rules::default());
    let answers: Answers = Rc::default();
    let ticket = open_worker(&worker, &rules, &answers);
    assert!(worker.loads.borrow().is_empty());
    assert!(answers.borrow().is_empty());
    rules.attach();
    assert_eq!(*worker.loads.borrow(), vec![WORKER_URL.to_owned()]);
    assert_eq!(*answers.borrow(), vec![(FirstLoadOutcome::Loaded, true)]);
    assert!(!worker.slot.holds(ticket));
}

#[test]
fn a_worker_page_loads_at_once_when_the_rules_are_already_attached() {
    let worker = Rc::new(Worker::default());
    let rules = Rc::new(Rules::default());
    rules.attach();
    let answers: Answers = Rc::default();
    open_worker(&worker, &rules, &answers);
    assert_eq!(*worker.loads.borrow(), vec![WORKER_URL.to_owned()]);
    assert_eq!(*answers.borrow(), vec![(FirstLoadOutcome::Loaded, true)]);
}

#[test]
fn a_worker_page_closed_before_the_rules_is_never_touched_and_answers_no_window() {
    let worker = Rc::new(Worker::default());
    let rules = Rc::new(Rules::default());
    let answers: Answers = Rc::default();
    open_worker(&worker, &rules, &answers);
    worker.closed.set(true);
    rules.attach();
    assert!(worker.loads.borrow().is_empty());
    assert_eq!(worker.touched_after_close.get(), 0);
    assert_eq!(*answers.borrow(), vec![(FirstLoadOutcome::Closed, false)]);
}

#[test]
fn a_worker_page_freed_before_the_rules_still_answers_no_window_once() {
    let worker = Rc::new(Worker::default());
    let rules = Rc::new(Rules::default());
    let answers: Answers = Rc::default();
    open_worker(&worker, &rules, &answers);
    let weak = Rc::downgrade(&worker);
    drop(worker);
    assert!(weak.upgrade().is_none());
    rules.attach();
    assert_eq!(*answers.borrow(), vec![(FirstLoadOutcome::Closed, false)]);
}

#[test]
fn a_typed_url_on_an_adopted_worker_page_wins_over_its_queued_load() {
    let worker = Rc::new(Worker::default());
    let rules = Rc::new(Rules::default());
    let answers: Answers = Rc::default();
    let ticket = open_worker(&worker, &rules, &answers);
    let newer = worker.slot.arm();
    assert_ne!(newer, ticket);
    rules.attach();
    assert!(worker.loads.borrow().is_empty());
    assert_eq!(
        *answers.borrow(),
        vec![(FirstLoadOutcome::Superseded, false)]
    );
    assert!(worker.slot.holds(newer));
}

#[test]
fn every_interleaving_of_worker_close_free_supersede_and_the_rules_answers_once() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Rules,
        Close,
        Free,
        Type,
        Back,
    }
    let steps = [Step::Rules, Step::Close, Step::Free, Step::Type, Step::Back];
    let mut explored = 0;
    for order in permutations(&steps) {
        for attached_at_start in [false, true] {
            let worker = Rc::new(Worker::default());
            let probe = Rc::downgrade(&worker);
            let rules = Rc::new(Rules::default());
            if attached_at_start {
                rules.attach();
            }
            let answers: Answers = Rc::default();
            open_worker(&worker, &rules, &answers);
            let mut held = Some(worker);
            let mut attached = attached_at_start;
            let mut closed = false;
            let mut freed = false;
            let mut superseded = false;
            let mut gone_before_rules = false;
            for step in &order {
                if !attached {
                    assert!(
                        answers.borrow().is_empty(),
                        "{order:?} answered before the rules"
                    );
                    if let Some(worker) = &held {
                        assert!(
                            worker.loads.borrow().is_empty(),
                            "{order:?} loaded before the rules"
                        );
                    }
                }
                match step {
                    Step::Rules if !attached => {
                        gone_before_rules = closed || freed;
                        rules.attach();
                        attached = true;
                    }
                    Step::Rules => {}
                    Step::Close => {
                        if let Some(worker) = &held {
                            worker.closed.set(true);
                        }
                        closed = true;
                    }
                    Step::Free => {
                        held = None;
                        freed = true;
                    }
                    Step::Type | Step::Back if !attached && !closed && !freed => {
                        if let Some(worker) = &held {
                            if matches!(step, Step::Type) {
                                worker.slot.arm();
                            } else {
                                worker.slot.disarm();
                            }
                        }
                        superseded = true;
                    }
                    Step::Type | Step::Back => {}
                }
            }
            assert!(
                held.is_some() || probe.upgrade().is_none(),
                "{order:?} kept a freed worker page alive"
            );
            let answers = answers.borrow();
            assert_eq!(answers.len(), 1, "{order:?} attached={attached_at_start}");
            let (outcome, started) = answers[0];
            let expected = if attached_at_start {
                FirstLoadOutcome::Loaded
            } else if gone_before_rules {
                FirstLoadOutcome::Closed
            } else if superseded {
                FirstLoadOutcome::Superseded
            } else {
                FirstLoadOutcome::Loaded
            };
            assert_eq!(outcome, expected, "{order:?} attached={attached_at_start}");
            assert_eq!(started, outcome == FirstLoadOutcome::Loaded);
            if let Some(worker) = &held {
                let loaded = worker.loads.borrow().len();
                assert_eq!(loaded, usize::from(started), "{order:?}");
                assert_eq!(worker.touched_after_close.get(), 0, "{order:?}");
            }
            explored += 1;
        }
    }
    assert_eq!(explored, 240);
}

pub(super) fn permutations<T: Copy>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for (index, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(index);
        for mut tail in permutations(&rest) {
            tail.insert(0, *first);
            all.push(tail);
        }
    }
    all
}

fn step(page: &Rc<Page>, step: Step, rules: &Rc<Rules>, outcomes: &Outcomes) {
    if page.closed.get() {
        return;
    }
    let ticket = page.slot.arm();
    let weak = Rc::downgrade(page);
    let gate = rules.clone();
    let seen = outcomes.clone();
    begin_step(
        ticket,
        step,
        move || weak.upgrade().map(Live),
        move |run| gate.when_ready(run),
        move |outcome| seen.borrow_mut().push(outcome),
    );
}

const RELOAD: Step = Step::Reload { from_origin: false };

#[test]
fn a_reload_waits_for_the_content_rules_before_sending_its_request() {
    let page = Rc::new(Page::default());
    page.navigate("https://example.com/shown");
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    step(&page, RELOAD, &rules, &outcomes);
    assert_eq!(page.calls(), loads(&["https://example.com/shown"]));
    assert!(outcomes.borrow().is_empty());
    rules.attach();
    assert_eq!(
        page.calls(),
        vec![
            Call::Load("https://example.com/shown".into()),
            Call::Step(RELOAD)
        ]
    );
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Loaded]);
}

#[test]
fn every_history_and_error_page_step_runs_at_once_when_the_rules_are_attached() {
    for request in [
        Step::Back,
        Step::Forward,
        Step::Reload { from_origin: true },
        RELOAD,
        Step::LeaveError,
        Step::ProceedThroughError,
        Step::ReachMissedEntry,
        Step::RepeatLost,
    ] {
        let page = Rc::new(Page::default());
        let rules = Rc::new(Rules::default());
        rules.attach();
        let outcomes: Outcomes = Rc::default();
        step(&page, request, &rules, &outcomes);
        assert_eq!(page.calls(), vec![Call::Step(request)], "{request:?}");
        assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Loaded]);
    }
}

#[test]
fn a_typed_url_after_a_waiting_back_wins_and_the_back_never_runs() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    step(&page, Step::Back, &rules, &outcomes);
    load(&page, "https://example.com/typed", &rules, &outcomes);
    rules.attach();
    assert_eq!(page.calls(), loads(&["https://example.com/typed"]));
    assert_eq!(
        *outcomes.borrow(),
        vec![FirstLoadOutcome::Superseded, FirstLoadOutcome::Loaded]
    );
}

#[test]
fn stopping_drops_a_waiting_proceed() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    step(&page, Step::ProceedThroughError, &rules, &outcomes);
    page.slot.disarm();
    rules.attach();
    assert!(page.calls().is_empty());
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Superseded]);
}

#[test]
fn closing_the_page_drops_a_waiting_reload() {
    let page = Rc::new(Page::default());
    page.navigate("https://example.com/shown");
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    step(&page, RELOAD, &rules, &outcomes);
    page.closed.set(true);
    rules.attach();
    assert_eq!(page.calls(), loads(&["https://example.com/shown"]));
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Closed]);
}

#[test]
fn a_dropped_page_never_runs_a_waiting_step() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    let outcomes: Outcomes = Rc::default();
    step(&page, Step::LeaveError, &rules, &outcomes);
    drop(page);
    rules.attach();
    assert_eq!(*outcomes.borrow(), vec![FirstLoadOutcome::Closed]);
}

#[test]
fn queued_steps_in_any_order_send_only_the_newest_request_after_the_rules() {
    #[derive(Clone, Copy, Debug)]
    enum Action {
        Rules,
        Close,
        Stop,
        Type(&'static str),
        Go(Step),
        PageNavigates,
        Settle,
    }
    const FIRST: &str = "https://example.com/first";
    const LINK: &str = "https://example.com/link";
    let actions = [
        Action::Rules,
        Action::Close,
        Action::Stop,
        Action::Type("https://example.com/typed"),
        Action::Go(RELOAD),
        Action::Go(Step::Back),
        Action::Go(Step::ProceedThroughError),
        Action::PageNavigates,
        Action::Settle,
    ];
    let mut explored = 0;
    for order in permutations(&actions) {
        let page = Rc::new(Page::default());
        let rules = Rc::new(Rules::default());
        let outcomes: Outcomes = Rc::default();
        open_waiting(&page, FIRST, &rules, &outcomes);
        let mut queued = 1;
        let mut expected: Vec<Call> = Vec::new();
        let mut pending = Some(Call::Load(FIRST.into()));
        let mut attached = false;
        let mut closed = false;
        for action in &order {
            let request = match action {
                Action::Rules => {
                    rules.attach();
                    if !closed && let Some(call) = pending.take() {
                        expected.push(call);
                    }
                    pending = None;
                    attached = true;
                    None
                }
                Action::Close => {
                    page.closed.set(true);
                    closed = true;
                    None
                }
                Action::Stop => {
                    if !closed {
                        page.slot.disarm();
                        pending = None;
                    }
                    None
                }
                Action::Type(url) => {
                    load(&page, url, &rules, &outcomes);
                    Some(Call::Load((*url).into()))
                }
                Action::Go(request) => {
                    step(&page, *request, &rules, &outcomes);
                    Some(Call::Step(*request))
                }
                Action::PageNavigates => {
                    if !closed {
                        page.page_navigates(LINK);
                        expected.push(Call::Load(LINK.into()));
                        pending = None;
                    }
                    None
                }
                Action::Settle => {
                    page.settle();
                    None
                }
            };
            if let Some(call) = request.filter(|_| !closed) {
                queued += 1;
                if attached {
                    expected.push(call);
                } else {
                    pending = Some(call);
                }
            }
            if !attached {
                assert!(
                    page.calls()
                        .iter()
                        .all(|call| *call == Call::Load(LINK.into())),
                    "{order:?} sent a request before the rules attached"
                );
            } else if !closed {
                assert!(!page.slot.waiting(), "{order:?} left a ticket armed");
            }
        }
        assert_eq!(page.calls(), expected, "{order:?}");
        assert_eq!(outcomes.borrow().len(), queued, "{order:?}");
        let ran = outcomes
            .borrow()
            .iter()
            .filter(|outcome| **outcome == FirstLoadOutcome::Loaded)
            .count();
        let link = usize::from(expected.contains(&Call::Load(LINK.into())));
        assert_eq!(ran + link, expected.len(), "{order:?}");
        explored += 1;
    }
    assert_eq!(explored, 362_880);
}

#[test]
fn a_page_started_navigation_drops_a_waiting_back_but_the_gates_own_send_does_not() {
    let page = Rc::new(Page::default());
    let rules = Rc::new(Rules::default());
    rules.attach();
    let outcomes: Outcomes = Rc::default();
    load(&page, "https://example.com/shown", &rules, &outcomes);
    let waiting = Rc::new(Rules::default());
    step(&page, Step::Back, &waiting, &outcomes);
    page.settle();
    assert!(page.slot.waiting());
    page.page_navigates("https://example.com/link");
    assert!(!page.slot.waiting());
    waiting.attach();
    assert_eq!(
        page.calls(),
        loads(&["https://example.com/shown", "https://example.com/link"])
    );
    assert_eq!(
        *outcomes.borrow(),
        vec![FirstLoadOutcome::Loaded, FirstLoadOutcome::Superseded]
    );
}

#[test]
fn a_restore_counts_its_own_start_once_and_the_next_unknown_start_is_the_page() {
    let mut own = OwnNavigations::<u32>::default();
    own.sent(1);
    own.restoring();
    assert!(!own.started_by_page(|sent| *sent == 1));
    assert!(!own.started_by_page(|sent| *sent == 9));
    assert!(own.started_by_page(|sent| *sent == 9));
    assert!(own.started_by_page(|sent| *sent == 1));
}

#[test]
fn a_stop_before_a_restore_starts_is_passed_on_once_unless_a_newer_load_was_sent() {
    let mut loads = Loads::default();
    loads.restore();
    assert!(loads.early.hold(true));
    assert!(loads.start(RESTORED));
    assert!(!loads.start(RESTORED));
    loads.restore();
    assert!(loads.early.hold(true));
    loads.send(1);
    assert!(!loads.start(RESTORED));
    assert!(!loads.start(1));
}

#[test]
fn a_stopped_restore_waits_for_its_own_start_and_is_never_refused() {
    let mut loads = Loads::with(&[1]);
    loads.restore();
    assert!(loads.early.hold(true));
    assert!(!loads.refused(RESTORED));
    assert!(!loads.refused(1));
    assert!(!loads.start(1));
    assert!(loads.start(RESTORED));
}

#[test]
fn a_newer_load_keeps_its_own_stop_when_the_restore_starts_late() {
    let mut loads = Loads::default();
    loads.restore();
    loads.send(1);
    assert!(loads.early.hold(true));
    assert!(!loads.start(RESTORED));
    assert!(loads.start(1));
}

#[test]
fn a_crashed_page_forgets_a_held_stop() {
    let mut restored = Loads::default();
    restored.restore();
    for (mut loads, id) in [(Loads::with(&[1]), 1), (restored, RESTORED)] {
        assert!(loads.early.hold(true));
        loads.early.process_gone();
        assert!(!loads.refused(id));
        assert!(!loads.start(id));
        assert!(!loads.early.hold(true));
    }
}

#[test]
fn own_navigations_hold_only_the_newest_sends() {
    let mut own = OwnNavigations::<usize>::default();
    for id in 0..=OWN_NAVIGATIONS_HELD {
        own.sent(id);
    }
    assert!(own.started_by_page(|sent| *sent == 0));
    for id in 1..=OWN_NAVIGATIONS_HELD {
        assert!(!own.started_by_page(|sent| *sent == id), "{id}");
    }
}

#[test]
fn a_proceed_runs_only_while_its_warning_is_still_showing() {
    const WARNING: &str = "https://expired.example/";
    assert!(proceed_still_warning(true, Some(WARNING), WARNING));
    assert!(!proceed_still_warning(false, Some(WARNING), WARNING));
    assert!(!proceed_still_warning(
        true,
        Some("https://other.example/"),
        WARNING
    ));
    assert!(!proceed_still_warning(true, None, WARNING));
}

const PAGE: usize = usize::MAX;
const RESTORED: usize = PAGE - 1;

#[derive(Default)]
struct Loads {
    own: OwnNavigations<usize>,
    early: EarlyStop<usize>,
}

impl Loads {
    fn with(sent: &[usize]) -> Self {
        let mut loads = Self::default();
        for id in sent {
            loads.send(*id);
        }
        loads
    }

    fn send(&mut self, id: usize) {
        self.own.sent(id);
        self.early.sent(id);
    }

    fn restore(&mut self) {
        self.own.restoring();
        self.early.restoring();
    }

    fn start(&mut self, id: usize) -> bool {
        let by = self.own.started(|sent| *sent == id);
        self.early.started(by, |sent| *sent == id)
    }

    fn refused(&mut self, id: usize) -> bool {
        self.early.refuse(|sent| *sent == id)
    }
}

#[test]
fn a_held_stop_refuses_its_load_when_webkit_asks_and_is_used_up() {
    let mut loads = Loads::with(&[1]);
    assert!(loads.early.hold(true));
    assert!(loads.refused(1));
    assert!(!loads.refused(1));
    assert!(!loads.start(1));
    assert!(!loads.early.hold(true));
}

#[test]
fn a_load_nobody_stopped_is_never_refused() {
    let mut loads = Loads::with(&[1]);
    assert!(!loads.refused(1));
    assert!(loads.early.hold(true));
    assert!(loads.start(1));
}

#[test]
fn a_question_about_another_load_is_allowed_and_keeps_the_stop() {
    let mut loads = Loads::with(&[1, 2]);
    assert!(loads.early.hold(true));
    assert!(!loads.refused(1));
    assert!(!loads.refused(PAGE));
    assert!(loads.refused(2));
}

#[test]
fn an_address_opened_after_the_stop_is_never_refused() {
    let mut loads = Loads::with(&[1]);
    assert!(loads.early.hold(true));
    loads.send(2);
    assert!(!loads.refused(1));
    assert!(!loads.refused(2));
}

#[test]
fn a_stop_before_the_start_is_passed_on_once_when_that_load_starts() {
    let mut loads = Loads::with(&[1]);
    assert!(loads.early.hold(true));
    assert!(loads.early.hold(true));
    assert!(loads.early.holding());
    assert!(loads.start(1));
    assert!(!loads.early.holding());
    assert!(!loads.start(PAGE));
}

#[test]
fn a_load_nobody_stopped_starts_untouched() {
    let mut loads = Loads::with(&[1]);
    assert!(!loads.start(1));
}

#[test]
fn a_newer_load_cancels_a_held_stop() {
    let mut loads = Loads::with(&[1]);
    assert!(loads.early.hold(true));
    loads.send(2);
    assert!(!loads.start(1));
    assert!(!loads.start(2));
}

#[test]
fn a_load_the_page_starts_cancels_a_held_stop() {
    let mut loads = Loads::with(&[1]);
    assert!(loads.early.hold(true));
    assert!(!loads.start(PAGE));
    assert!(!loads.start(1));
}

#[test]
fn an_older_load_that_starts_late_leaves_the_stop_to_the_newer_one() {
    let mut loads = Loads::with(&[1, 2]);
    assert!(loads.early.hold(true));
    assert!(!loads.start(1));
    assert!(loads.start(2));
}

#[test]
fn a_stop_after_the_start_goes_out_at_once() {
    let mut loads = Loads::with(&[1]);
    assert!(!loads.start(1));
    assert!(!loads.early.hold(true));
    let mut loads = Loads::with(&[1]);
    assert!(!loads.start(PAGE));
    assert!(!loads.early.hold(true));
}

#[test]
fn a_stop_goes_out_at_once_when_the_load_ended_without_starting() {
    let mut loads = Loads::with(&[1]);
    assert!(!loads.early.hold(false));
    assert!(!loads.early.hold(true));
}

#[test]
fn a_stop_with_no_load_of_ours_waiting_goes_out_at_once() {
    assert!(!Loads::default().early.hold(true));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    Send,
    Restore,
    OldestStarts,
    NewestStarts,
    PageStarts,
    OldestAsked,
    NewestAsked,
    PageAsked,
    Refused,
    Stop,
    StopAfterItEnded,
    ProcessGone,
}

#[test]
fn an_early_stop_reaches_only_the_load_it_was_pressed_for_in_every_order() {
    use Moment::*;
    const LENGTH: u32 = 6;
    let moments = [
        Send,
        Restore,
        OldestStarts,
        NewestStarts,
        PageStarts,
        OldestAsked,
        NewestAsked,
        PageAsked,
        Stop,
        StopAfterItEnded,
        ProcessGone,
    ];
    let mut explored = 0;
    'orders: for order in 0..moments.len().pow(LENGTH) {
        let mut loads = Loads::default();
        let mut log: Vec<Moment> = Vec::new();
        let mut unstarted: Vec<usize> = Vec::new();
        let mut restore_expected = false;
        let mut rest = order;
        for id in 0..LENGTH as usize {
            let mut moment = moments[rest % moments.len()];
            rest /= moments.len();
            let since_send = log
                .iter()
                .rposition(|past| matches!(past, Send | Restore))
                .map(|sent| &log[sent + 1..]);
            let waiting = since_send.is_some_and(|since| {
                !since.iter().any(|past| {
                    matches!(
                        past,
                        NewestStarts | PageStarts | Refused | StopAfterItEnded | ProcessGone
                    )
                })
            });
            let is_newest = since_send.is_some_and(|since| {
                !since
                    .iter()
                    .any(|past| matches!(past, NewestStarts | Refused))
            });
            let stopped = waiting && since_send.is_some_and(|since| since.contains(&Stop));
            match moment {
                Send => {
                    loads.send(id);
                    unstarted.push(id);
                }
                Restore if !log.contains(&Restore) => {
                    loads.restore();
                    unstarted.push(RESTORED);
                    restore_expected = true;
                }
                OldestStarts if unstarted.len() > 1 => {
                    let oldest = unstarted.remove(0);
                    restore_expected &= oldest != RESTORED;
                    assert!(!loads.start(oldest), "{log:?} {moment:?}");
                }
                NewestStarts if !unstarted.is_empty() => {
                    let newest = unstarted.pop().expect("an unstarted load");
                    restore_expected &= newest != RESTORED;
                    let passed = loads.start(newest);
                    assert_eq!(passed, stopped && is_newest, "{log:?} {moment:?}");
                }
                OldestAsked if unstarted.len() > 1 => {
                    assert!(!loads.refused(unstarted[0]), "{log:?} {moment:?}");
                }
                NewestAsked if !unstarted.is_empty() => {
                    let newest = unstarted[unstarted.len() - 1];
                    let refused = loads.refused(newest);
                    let expected = stopped && is_newest && newest != RESTORED;
                    assert_eq!(refused, expected, "{log:?} {moment:?}");
                    if refused {
                        unstarted.pop();
                        moment = Refused;
                    }
                }
                PageAsked => assert!(!loads.refused(PAGE), "{log:?} {moment:?}"),
                PageStarts if !restore_expected => {
                    assert!(!loads.start(PAGE), "{log:?} {moment:?}");
                }
                Stop => assert_eq!(loads.early.hold(true), waiting, "{log:?} {moment:?}"),
                StopAfterItEnded => assert!(!loads.early.hold(false), "{log:?} {moment:?}"),
                ProcessGone => {
                    loads.early.process_gone();
                    unstarted.clear();
                }
                _ => continue 'orders,
            }
            log.push(moment);
        }
        explored += 1;
    }
    assert_eq!(explored, 178_937);
}
