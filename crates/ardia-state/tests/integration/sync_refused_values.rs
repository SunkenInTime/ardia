use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ardia_state::sync_engine::apply_batches::{batches_from_rest, rest_with_applying};
use ardia_state::sync_engine::scope::{
    Adapter, ApplyRecords, ExtractContext, Extraction, Listing, ScopeOptions, ScopeState,
    SyncRecord, SyncScopeArgs, Transport, TransportError, sync_scope,
};
use ardia_state::sync_engine::{Clock, IndexMap, IndexSet, canonical};
use serde_json::{Value, json};

const KEY: &str = "kv:page";
const SAVE_MS: i64 = 30_000;
const START: i64 = 1_795_000_000_000;

thread_local! {
    static AT: Cell<i64> = const { Cell::new(START) };
}

fn now() -> i64 {
    AT.with(Cell::get)
}

fn steady() -> f64 {
    (now() - START) as f64
}

struct Empty;

impl Transport for Empty {
    fn write(&self, _scope: &str, _payload: &str) -> Result<String, TransportError> {
        Ok("zzzzzzzzzzzzzzzzzzzzzzzzzz".into())
    }
    fn read(&self, _scope: &str, _known: &[String]) -> Result<Listing, TransportError> {
        Ok(Listing::default())
    }
    fn remove(&self, _scope: &str, _ids: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

struct Refusing {
    local: Value,
    source: Option<u64>,
    refused: Rc<RefCell<Vec<Value>>>,
}

impl Adapter for Refusing {
    fn prefix(&self) -> &str {
        "kv:"
    }

    fn extract(&mut self, _cx: &ExtractContext) -> Option<Extraction> {
        let values = IndexMap::from_iter([(KEY.to_owned(), self.local.clone())]);
        Some(Extraction::of(values))
    }

    fn extracts_only_from(&self) -> Option<u64> {
        self.source
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        _records: &ApplyRecords,
    ) -> bool {
        let tried = changed.iter().filter_map(|key| visible.get(key).cloned());
        self.refused.borrow_mut().extend(tried);
        false
    }
}

#[derive(Clone)]
struct Computer {
    state: ScopeState,
    clock: String,
    launch: u32,
    memory: Value,
    disk: Value,
    unsaved_since: Option<i64>,
    can_land: Vec<(Value, i64)>,
    remotes: usize,
    edits: usize,
    same_source: bool,
}

impl Computer {
    fn new() -> Computer {
        let old = json!("old");
        let mut state = ScopeState {
            joined: true,
            ..ScopeState::default()
        };
        state.put_base(KEY, canonical(&old));
        Computer {
            state,
            clock: Clock::with_now("ME", None, now).last(),
            launch: 1,
            memory: old.clone(),
            disk: old,
            unsaved_since: None,
            can_land: Vec::new(),
            remotes: 0,
            edits: 0,
            same_source: false,
        }
    }

    fn round(&mut self) {
        let refused = Rc::new(RefCell::new(Vec::new()));
        let mut adapters: Vec<Box<dyn Adapter>> = vec![Box::new(Refusing {
            local: self.memory.clone(),
            source: self.same_source.then_some(1),
            refused: refused.clone(),
        })];
        let mut clock = Clock::with_now("ME", Some(&self.clock), now);
        sync_scope(SyncScopeArgs {
            scope: "app",
            state: &mut self.state,
            transport: &Empty,
            adapters: &mut adapters,
            clock: &mut clock,
            device: "ME",
            now: &now,
            options: ScopeOptions {
                persist_applying: Some(Box::new(|_| Ok(()))),
                launch: format!("launch {}", self.launch),
                monotonic: steady,
                native_save_ms: SAVE_MS as f64,
                ..ScopeOptions::default()
            },
        })
        .unwrap();
        self.clock = clock.last();
        for value in refused.borrow_mut().drain(..) {
            self.can_land.retain(|(earlier, _)| *earlier != value);
            self.can_land.push((value, now()));
        }
    }

    fn arrives(&mut self, value: Value) {
        self.remotes += 1;
        let h = Clock::with_now("REMOTE", Some(&self.clock), now).tick();
        let record = SyncRecord {
            h: h.clone(),
            v: value,
            o: ("REMOTE".into(), self.remotes as u64),
        };
        self.clock = h;
        self.state.put_record(KEY, record);
        if !self.state.unapplied.iter().any(|key| key == KEY) {
            self.state.unapplied.push(KEY.to_owned());
        }
        self.round();
    }

    fn becomes(&mut self, value: Value) {
        self.memory = value;
        if self.memory == self.disk {
            self.unsaved_since = None;
        } else {
            self.unsaved_since.get_or_insert(now());
        }
    }

    fn save_when_due(&mut self) {
        if self.unsaved_since.is_some_and(|at| now() - at >= SAVE_MS) {
            self.save();
        }
    }

    fn save(&mut self) {
        self.disk = self.memory.clone();
        self.unsaved_since = None;
    }

    fn lands(&mut self, which: usize) {
        let (value, _) = self.can_land.remove(which);
        self.becomes(value);
    }

    fn passes(&mut self, ms: i64) {
        AT.with(|at| at.set(at.get() + ms));
        self.can_land.retain(|(_, at)| now() - at < SAVE_MS);
        self.save_when_due();
    }

    fn relaunches(&mut self) {
        let mut rest = serde_json::Map::new();
        rest_with_applying(&self.state, &mut rest);
        self.state.applying = batches_from_rest(&rest, self.state.applying.as_ref());
        for batch in self.state.applying.iter_mut().flatten() {
            batch.done = None;
            batch.settled.clear();
            batch.superseded.clear();
            batch.elsewhere.clear();
        }
        self.state = self.state.clone();
        self.launch += 1;
        self.memory = self.disk.clone();
        self.unsaved_since = None;
        self.can_land.clear();
        self.round();
    }

    fn forgets_nothing(&mut self) {
        for batch in self.state.applying.iter_mut().flatten() {
            batch.elsewhere.clear();
        }
    }

    fn held(&self) -> usize {
        self.state
            .applying
            .iter()
            .flatten()
            .map(|b| b.k.len())
            .sum()
    }

    fn synced(&self) -> &Value {
        &self.state.records[KEY].v
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Arrives,
    Edits,
    Lands(usize),
    Saves,
    Waits,
    LandsWhileWaiting(usize),
    Relaunches,
}

const EVENTS: [Event; 9] = [
    Event::Arrives,
    Event::Edits,
    Event::Lands(0),
    Event::Lands(1),
    Event::Saves,
    Event::Waits,
    Event::LandsWhileWaiting(0),
    Event::LandsWhileWaiting(1),
    Event::Relaunches,
];

fn possible(event: Event, computer: &Computer) -> bool {
    match event {
        Event::Lands(which) | Event::LandsWhileWaiting(which) => which < computer.can_land.len(),
        Event::Saves => computer.unsaved_since.is_some(),
        Event::Relaunches => computer.held() > 0,
        _ => true,
    }
}

fn happens(event: Event, computer: &mut Computer) {
    match event {
        Event::Arrives => {
            let value = ["a", "b", "a", "c"][computer.remotes % 4];
            computer.arrives(json!(value));
        }
        Event::Edits => {
            computer.edits += 1;
            computer.becomes(json!(format!("edit {}", computer.edits)));
            computer.round();
        }
        Event::Lands(which) => computer.lands(which),
        Event::Saves => computer.save(),
        Event::Waits => {
            computer.passes(SAVE_MS);
            computer.round();
        }
        Event::LandsWhileWaiting(which) => {
            computer.passes(SAVE_MS / 2);
            computer.lands(which);
            computer.passes(SAVE_MS / 2);
            computer.round();
        }
        Event::Relaunches => computer.relaunches(),
    }
}

#[derive(Default)]
struct Tried {
    states: usize,
    forgot: usize,
}

fn try_all(
    forgetting: &Computer,
    remembering: &Computer,
    so_far: &mut Vec<Event>,
    left: usize,
    tried: &mut Tried,
) {
    tried.states += 1;
    tried.forgot += usize::from(forgetting.held() < remembering.held());
    if left == 0 || so_far.last() == Some(&Event::Relaunches) {
        return;
    }
    let at = now();
    for event in EVENTS {
        if !possible(event, forgetting) {
            continue;
        }
        let mut forgetting = forgetting.clone();
        happens(event, &mut forgetting);
        AT.with(|clock| clock.set(at));
        let mut remembering = remembering.clone();
        remembering.forgets_nothing();
        happens(event, &mut remembering);
        so_far.push(event);
        assert_eq!(
            forgetting.synced(),
            remembering.synced(),
            "after {so_far:?} a forgotten value changed what syncs"
        );
        try_all(&forgetting, &remembering, so_far, left - 1, tried);
        so_far.pop();
        AT.with(|clock| clock.set(at));
    }
}

#[test]
fn forgetting_old_refused_values_never_changes_what_syncs() {
    let mut computer = Computer::new();
    happens(Event::Arrives, &mut computer);
    let mut tried = Tried::default();
    try_all(
        &computer,
        &computer,
        &mut vec![Event::Arrives],
        7,
        &mut tried,
    );
    assert!(
        tried.states > 5_000 && tried.forgot > 20,
        "tried {} states, {} with a forgotten value",
        tried.states,
        tried.forgot
    );
}

fn most_held(mut computer: Computer, rounds: usize, value: impl Fn(usize) -> Value) -> usize {
    let mut most = 0;
    for n in 0..rounds {
        computer.passes(SAVE_MS);
        computer.arrives(value(n));
        most = most.max(computer.held());
    }
    most
}

#[test]
fn a_refused_change_whose_value_keeps_changing_does_not_pile_up() {
    assert!(most_held(Computer::new(), 200, |n| json!(n)) <= 4);
}

#[test]
fn it_does_not_pile_up_while_nothing_changes_on_this_computer_either() {
    let mut computer = Computer::new();
    computer.same_source = true;
    assert!(most_held(computer, 200, |n| json!(n)) <= 4);
}

#[test]
fn a_refused_value_that_landed_is_kept_once_however_often_it_returns() {
    let mut computer = Computer::new();
    computer.arrives(json!("a"));
    computer.lands(0);
    let most = most_held(computer.clone(), 200, |n| json!(["b", "a"][n % 2]));
    assert!(most <= 6, "{most}");

    for n in 0..200 {
        computer.passes(SAVE_MS);
        computer.arrives(json!(n));
        assert_eq!(*computer.synced(), json!(n), "round {n}");
        assert!(computer.held() <= 5, "round {n}");
    }
}

#[test]
fn a_value_tried_again_is_kept_as_long_as_if_it_were_new() {
    let mut computer = Computer::new();
    computer.arrives(json!("a"));
    computer.arrives(json!("b"));
    for _ in 0..2 {
        computer.passes(SAVE_MS);
        computer.round();
    }
    computer.passes(10);
    computer.state.applying.as_mut().unwrap().pop();
    computer.arrives(json!("a"));
    computer.arrives(json!("c"));
    computer.passes(SAVE_MS - 5);
    computer.round();
    let again = computer.can_land.iter().position(|(v, _)| *v == json!("a"));
    computer.lands(again.unwrap());
    computer.round();
    assert_eq!(*computer.synced(), json!("c"));
}
