use std::cell::Cell;

use futures::channel::oneshot;
use futures::executor::block_on;

use super::*;
use crate::control_ops::devtools::{inspection_events, route, watch_inspection, with_inspecting};
use crate::control_scope::ControlScope;

const MIB: usize = 1024 * 1024;

thread_local! {
    static GATE: Cell<Option<oneshot::Receiver<()>>> = const { Cell::new(None) };
}

pub fn gate_next_parse() -> oneshot::Sender<()> {
    let (open, gate) = oneshot::channel();
    GATE.set(Some(gate));
    open
}

pub fn gated(job: impl FnOnce() + Send + 'static) -> impl FnOnce() + Send + 'static {
    let gate = GATE.take();
    move || {
        if let Some(gate) = gate {
            let _ = block_on(gate);
        }
        job();
    }
}

fn sheet(session: i64, bytes: usize) -> Value {
    json!({ "session": session, "method": "CSS.styleSheetAdded", "params": { "text": "x".repeat(bytes) } })
}

fn told_lost(events: &[(String, Value)]) -> Option<&Value> {
    let mut told = events.iter().filter(|(m, _)| m == TRANSPORT_LOSS);
    let lost = told.next().map(|(_, params)| &params["dropped"]);
    assert!(told.next().is_none(), "a loss is told once");
    lost
}

fn read(session: i64) -> Events {
    block_on(inspection_events(session)).expect("still open")
}

fn held_bytes(session: i64) -> usize {
    with_inspecting(|book| {
        let held = &book[&session].events;
        let kept: usize = held
            .events
            .iter()
            .map(|e| std::mem::size_of::<HeldEvent>() + e.method.len() + e.params.len())
            .sum();
        assert_eq!(kept, held.bytes, "the count matches what is really kept");
        kept
    })
}

#[test]
fn large_events_stay_under_the_byte_limit_and_the_reader_learns_some_were_dropped() {
    let _scope = ControlScope::isolated();
    watch_inspection(1, "", "o");
    watch_inspection(2, "", "o");
    let large = sheet(1, 15 * MIB);
    for _ in 0..12 {
        route(&large);
        assert!(held_bytes(1) <= INSPECTION.bytes);
    }
    route(&sheet(2, 10));
    route(&json!({ "session": 1, "method": TRACE_DONE, "params": { "dataLossOccurred": false } }));
    let events = read(1);
    let sheets = events
        .iter()
        .filter(|(m, _)| m == "CSS.styleSheetAdded")
        .count();
    assert_eq!(sheets, 4, "what fits is kept");
    assert!(
        events.iter().any(|(m, _)| m == TRACE_DONE),
        "a full inspection still hears that its trace ended"
    );
    assert_eq!(told_lost(&events), Some(&json!(8)));
    let other = read(2);
    assert_eq!(other.len(), 1, "another inspection keeps its own events");
    assert_eq!(told_lost(&other), None);
    route(&sheet(1, 10));
    let next = read(1);
    assert_eq!(next.len(), 1, "reading frees the room again");
    assert_eq!(told_lost(&next), None);
}

#[test]
fn the_event_count_limit_reports_what_it_drops() {
    let _scope = ControlScope::isolated();
    watch_inspection(1, "", "o");
    let small = json!({ "session": 1, "method": "Debugger.scriptParsed", "params": {} });
    for _ in 0..INSPECTION.events + 5 {
        route(&small);
    }
    route(&json!({ "session": 1, "method": TRACE_DONE }));
    let events = read(1);
    assert_eq!(events.len(), INSPECTION.events + 1);
    assert!(events.iter().any(|(m, _)| m == TRACE_DONE));
    assert_eq!(told_lost(&events), Some(&json!(6)));
}

#[test]
fn a_full_queue_of_trace_events_from_the_engine_fits_twice() {
    let event = json!({
        "args": { "beginData": { "frame": "7F2C4E3B9A1D", "stackTrace": [{ "functionName": "r", "url": "https://www.example.com/static/js/main.js", "lineNumber": 1, "columnNumber": 233 }] } },
        "cat": "devtools.timeline", "dur": 133, "name": "UpdateLayoutTree", "ph": "X", "pid": 4242, "tid": 259, "ts": 88_123_456_789_u64
    });
    let chunk = json!({ "value": vec![event; 4_000] });
    let size = chunk.to_string().len();
    let mut held = HeldEvents::default();
    for _ in 0..(2 * ardia_engine::events::DEFAULT_EVENT_BYTES).div_ceil(size) {
        held.hold("Tracing.dataCollected", &chunk);
    }
    let events = block_on(held.take().read());
    assert_eq!(told_lost(&events), None);
    assert_eq!(events[0].1, chunk, "a trace chunk comes back unchanged");
}

#[test]
fn every_short_run_stays_within_both_limits_and_never_drops_in_silence() {
    const LIMITS: Limits = Limits {
        events: 4,
        bytes: 260,
        kept_for_trace_end: 60,
    };
    const STEPS: [&str; 7] = [
        "small",
        "medium",
        "huge",
        TRACE_DONE,
        "engine dropped 2",
        "unknown loss",
        "take",
    ];
    const LENGTH: u32 = 5;
    for run in 0..STEPS.len().pow(LENGTH) {
        let mut held = HeldEvents::within(LIMITS);
        let (mut offered, mut engine, mut unknown, mut done) = (Vec::new(), 0, false, false);
        let steps = (0..LENGTH).map(|at| STEPS[run / STEPS.len().pow(at) % STEPS.len()]);
        for step in steps.chain(["take"]) {
            match step {
                "engine dropped 2" => {
                    held.lose(2);
                    engine += 2;
                }
                "unknown loss" => {
                    held.lose_uncounted();
                    unknown = true;
                }
                "take" => {
                    let mut events = parsed(held.take().0);
                    let told = told_lost(&events).cloned();
                    events.retain(|(method, _)| method != TRANSPORT_LOSS);
                    let mut left = offered.iter();
                    assert!(
                        events.iter().all(|event| left.any(|sent| sent == event)),
                        "run {run} kept the order"
                    );
                    let dropped = engine + offered.len() - events.len();
                    let want = if unknown {
                        Some(Value::Null)
                    } else {
                        (dropped > 0).then(|| json!(dropped))
                    };
                    assert_eq!(told, want, "run {run}: {events:?}");
                    assert_eq!((held.bytes, held.events.len()), (0, 0));
                    (offered, engine, unknown, done) = (Vec::new(), 0, false, false);
                }
                method => {
                    if method == TRACE_DONE && std::mem::replace(&mut done, true) {
                        continue;
                    }
                    let bytes = match method {
                        "medium" => 60,
                        "huge" => 400,
                        _ => 1,
                    };
                    let params = json!("x".repeat(bytes));
                    held.hold(method, &params);
                    offered.push((method.to_owned(), params));
                    if method == TRACE_DONE {
                        assert_eq!(&*held.events.last().expect("kept").method, TRACE_DONE);
                    }
                }
            }
            assert!(held.bytes <= LIMITS.bytes && held.events.len() <= LIMITS.events);
        }
    }
}

#[test]
fn held_events_are_parsed_on_another_thread_with_the_inspection_free_to_take_more() {
    fn whereabouts(held: HeldEvents) -> Events {
        let thread = format!("{:?}", std::thread::current().id());
        vec![(thread, json!(held.events.len()))]
    }
    let _scope = ControlScope::isolated();
    watch_inspection(1, "", "o");
    route(&sheet(1, 10));
    let taken = with_inspecting(|book| book.get_mut(&1).map(|w| w.events.take())).expect("open");
    route(&sheet(1, 10));
    let parsed_there = block_on(taken.read_with(whereabouts));
    let here = format!("{:?}", std::thread::current().id());
    assert_ne!(
        parsed_there[0].0, here,
        "parsing must not hold up the main thread"
    );
    assert_eq!(parsed_there[0].1, 1);
    assert_eq!(
        read(1).len(),
        1,
        "an event that arrives before the parse is kept"
    );
}

#[test]
fn a_parse_that_dies_counts_as_a_loss() {
    let mut held = HeldEvents::default();
    held.hold("CSS.styleSheetAdded", &json!({}));
    held.hold("CSS.styleSheetAdded", &json!({}));
    held.lose(3);
    let events = block_on(held.take().read_with(|_| panic!("on purpose")));
    assert_eq!(told_lost(&events), Some(&json!(5)));
    assert!(block_on(held.take().read()).is_empty());
}

#[test]
fn what_the_engine_dropped_or_cut_is_counted_once() {
    let _scope = ControlScope::isolated();
    watch_inspection(1, "", "o");
    route(&json!({ "session": 1, "method": "A.a", "params": {}, "dropped": 2.0 }));
    route(&json!({ "session": 1, "method": "A.b", "cut": true, "bytes": 1 }));
    route(&json!({ "session": 1, "method": "A.c", "cut": true, "dropped": 4, "droppedByHost": 1 }));
    let events = read(1);
    assert_eq!(told_lost(&events), Some(&json!(2 + 1 + 1 + 4 + 1)));
    assert_eq!(events.len(), 2, "a cut event isn't kept");
    let mut loss = Loss::default();
    let mut answer = json!({});
    loss.mark(&mut answer);
    assert_eq!(
        answer,
        json!({}),
        "an answer that lost nothing is unchanged"
    );
    loss.add(Loss::told_by(&json!({ "dropped": 9 })));
    loss.add(Loss::told_by(&json!({ "dropped": 1 })));
    loss.mark(&mut answer);
    assert_eq!(answer, json!({ "truncated": true, "eventsDropped": 10 }));
    loss.add(Loss::told_by(&json!({ "dropped": null })));
    loss.mark(&mut answer);
    assert_eq!(answer, json!({ "truncated": true, "eventsDropped": null }));
}
