use std::time::Duration;

use super::super::*;
use crate::record::{FrozenClock, freeze_clock};

const STEP: Duration = Duration::from_millis(8);
const DEPTH: usize = 4;

#[derive(Clone, Copy, Debug)]
enum Op {
    Focus(Option<u64>),
    Open(u64),
    Close(u64),
    Await(u64),
}

const OPS: [Op; 9] = [
    Op::Focus(None),
    Op::Focus(Some(1)),
    Op::Focus(Some(2)),
    Op::Open(1),
    Op::Open(2),
    Op::Close(1),
    Op::Close(2),
    Op::Await(1),
    Op::Await(2),
];

fn focus_changes_now() -> Vec<u16> {
    let now = now_ns();
    let mut events = [flight_recorder::FlightEvent::default(); 32];
    crate::trace::flight::RECORDER
        .snapshot_into(&mut events)
        .iter()
        .filter(|event| event.kind == EventKind::FocusChange && event.timestamp_ns == now)
        .map(|event| event.arg0)
        .collect()
}

fn awaited(window: u64) -> bool {
    WATCHDOG
        .lock()
        .registry
        .clone()
        .cancel_where(Kind::FocusFollow, |surface| surface.window == window)
        > 0
}

fn play(ops: &[Op], clock: &FrozenClock) {
    reset_for_tests();
    let mut focused = None;
    let mut open = [false; 2];
    let mut awaiting = [false; 2];
    for op in ops {
        clock.advance(STEP);
        let mut expected = Vec::new();
        match *op {
            Op::Focus(window) => {
                ardia_focused(window);
                if window != focused {
                    expected.push(u16::from(window.is_some()));
                }
                focused = window;
                if let Some(window) = window {
                    awaiting[window as usize - 1] = false;
                }
            }
            Op::Open(window) => {
                window_opened(window, Category::Main);
                open[window as usize - 1] = true;
            }
            Op::Close(window) => {
                window_closed(window);
                open[window as usize - 1] = false;
                awaiting[window as usize - 1] = false;
            }
            Op::Await(window) => {
                let surface = Surface {
                    category: Category::Main,
                    window,
                };
                expect(Kind::FocusFollow, surface);
                awaiting[window as usize - 1] = true;
            }
        }
        assert_eq!(focus_changes_now(), expected, "{op:?} in {ops:?}");
        for window in [1, 2] {
            let index = window as usize - 1;
            assert_eq!(awaited(window), awaiting[index], "{op:?} in {ops:?}");
            if let (Op::Focus(_), true) = (op, open[index]) {
                let row = WATCHDOG.lock().health.snapshot(window, now_ns()).unwrap();
                assert_eq!(
                    row["ardia_focused"],
                    focused == Some(window),
                    "{op:?} in {ops:?}"
                );
            }
        }
    }
}

#[test]
fn every_order_of_focus_reports_records_each_change_once_and_settles_every_wait() {
    let _guard = crate::tests::GLOBALS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::record::reset_for_tests();
    let clock = freeze_clock(10_000_000_000);
    let mut orders = 0;
    for mut order in 0..OPS.len().pow(DEPTH as u32) {
        let ops: [Op; DEPTH] = std::array::from_fn(|_| {
            let op = OPS[order % OPS.len()];
            order /= OPS.len();
            op
        });
        play(&ops, &clock);
        orders += 1;
    }
    assert_eq!(orders, 6_561);
    reset_for_tests();
}

#[test]
fn unchanged_focus_on_every_pump_leaves_the_stall_tail_to_other_events() {
    let _guard = crate::tests::GLOBALS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::record::reset_for_tests();
    reset_for_tests();
    let clock = freeze_clock(100_000_000_000);
    ardia_focused(Some(7));
    record_flight(EventKind::MemoryPressure, 3, 0);
    for _ in 0..flight_recorder::TAIL {
        clock.advance(STEP);
        ardia_focused(Some(7));
    }
    let snapshot = crate::trace::flight::profile();
    let kept = snapshot["flight"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "MemoryPressure" && event["arg0"] == 3)
        .count();
    assert_eq!(kept, 1, "repeated focus reports pushed the event out");
    reset_for_tests();
}
