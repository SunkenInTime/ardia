use std::time::Instant;

use super::*;
use crate::hist::Snapshot;
use crate::record::{
    FrameActivity, FrameCadence, FrameCounts, PresentedFrame, SPANS, WindowFps, WindowFrames,
    actions, command, fps_totals, frame_counts, keystroke_began, keystroke_handled,
    record_latency_since, record_since, report_fps, take_fps_events, window_frame_counts,
    window_opening,
};
use crate::report::{FPS_EVENT, SLOW_FRAME_EVENT};
use crate::{FrameMetric, FrameSlot};

const MS_NS: u64 = 1_000_000;
const WINDOW: u64 = 71;
const BUDGET: Duration = Duration::from_nanos(8_333_333);

fn on_every_awake_machine(check: impl Fn(&Machine)) {
    on_every_machine(|machine| {
        turn_began();
        check(machine);
    });
}

fn recorded(span: Span) -> Snapshot {
    SPANS[span as usize].snapshot()
}

fn a_second_of_work_with_a_night_in_it(machine: &Machine) {
    machine.work(400 * MS_NS);
    machine.sleep(HOUR_NS);
    turn_began();
    machine.sleep(HOUR_NS);
    machine.work(600 * MS_NS);
}

#[test]
fn a_span_on_any_thread_records_only_its_awake_time() {
    on_every_awake_machine(|machine| {
        let guard = span(Span::SessionSave);
        a_second_of_work_with_a_night_in_it(machine);
        drop(guard);
        let asked = machine.clock.now();
        a_second_of_work_with_a_night_in_it(machine);
        record_since(Span::EngineReply, asked);
        let asked = machine.clock.now();
        a_second_of_work_with_a_night_in_it(machine);
        record_latency_since(Span::SettingsQuery, asked);
        for span in [Span::SessionSave, Span::EngineReply, Span::SettingsQuery] {
            let row = recorded(span);
            assert_eq!((row.count, row.max_us), (1, 1_000_000), "{}", span.name());
        }
    });
}

#[test]
fn a_sleep_just_before_a_span_never_hides_the_one_inside_it() {
    on_every_machine(|machine| {
        let recorded = [SECOND_NS, HOUR_NS, 2 * HOUR_NS].map(|before_ns| {
            machine.restart();
            turn_began();
            machine.sleep(before_ns);
            let guard = span(Span::SessionSave);
            machine.work(400 * MS_NS);
            machine.sleep(HOUR_NS);
            machine.work(600 * MS_NS);
            drop(guard);
            let row = recorded(Span::SessionSave);
            (row.count, row.max_us)
        });
        assert_eq!(recorded, [(1, 1_000_000); 3]);
    });
}

#[test]
fn a_key_action_records_only_its_awake_time() {
    on_every_awake_machine(|machine| {
        keystroke_began();
        a_second_of_work_with_a_night_in_it(machine);
        keystroke_handled(Some("slept_key"));
        let row = recorded(Span::KeyAction);
        assert_eq!((row.count, row.max_us), (1, 1_000_000));
        assert_eq!(actions()[0].max_us, 1_000_000);
    });
}

#[test]
fn a_command_records_only_its_awake_time() {
    on_every_awake_machine(|machine| {
        let guard = command("slept_command");
        a_second_of_work_with_a_night_in_it(machine);
        drop(guard);
        let row = recorded(Span::Command);
        assert_eq!((row.count, row.max_us), (1, 1_000_000));
        assert_eq!(actions()[0].max_us, 1_000_000);
    });
}

#[test]
fn a_span_that_slept_is_not_blamed_for_a_freeze() {
    on_every_machine(|machine| {
        let hangs = machine.turn(|machine| {
            let slept = span(Span::SessionSave);
            machine.work(10 * MS_NS);
            machine.sleep(HOUR_NS);
            drop(slept);
            let slow = span(Span::OmniboxQuery);
            machine.work(200 * MS_NS);
            drop(slow);
            machine.work(300 * MS_NS);
        });
        assert_eq!(lengths(&hangs), [510_000]);
        assert_eq!(hangs[0].culprit, Span::OmniboxQuery.name());
    });
}

fn frame(started: Instant, submitted: Instant) -> PresentedFrame {
    PresentedFrame {
        draw_start: started,
        layout_start: started,
        layout: Duration::from_millis(1),
        prepaint: Duration::from_millis(1),
        paint: Duration::from_millis(1),
        draw_end: submitted,
        submitted_at: submitted,
        target_presented_at: None,
    }
}

#[test]
fn a_windows_first_frame_leaves_out_a_short_sleep() {
    on_every_awake_machine(|machine| {
        window_opening(FrameSlot::Settings).opened(WINDOW);
        machine.work(700 * MS_NS);
        machine.sleep(30 * SECOND_NS);
        machine.work(300 * MS_NS);
        let now = machine.clock.now();
        WindowFrames::new(FrameSlot::Settings, WINDOW).presented(&frame(now, now));
        let row = recorded(FrameSlot::Settings.first_frame_span());
        assert_eq!((row.count, row.max_us), (1, 1_000_000));
    });
}

#[test]
fn a_frame_that_slept_counts_nowhere_and_a_slow_one_counts_everywhere() {
    on_every_awake_machine(|machine| {
        let mut frames = WindowFrames::new(FrameSlot::Main, WINDOW);
        let mut present = |sleep_ns, work_ns| {
            let started = machine.clock.now();
            machine.sleep(sleep_ns);
            machine.work(work_ns);
            frames.presented(&frame(started, machine.clock.now()));
        };
        let totals = || {
            let drawn = crate::record::FRAMES[FrameSlot::Main as usize]
                [FrameMetric::Frame as usize]
                .snapshot()
                .count;
            assert_eq!(drawn, frame_counts(FrameSlot::Main).frames);
            assert_eq!(
                window_frame_counts(WINDOW),
                frame_counts(FrameSlot::Main),
                "the window and the total count the same frames"
            );
            frame_counts(FrameSlot::Main)
        };
        present(SECOND_NS, 5 * MS_NS);
        let kept = u64::from(!machine.clock_counts_sleep);
        assert_eq!(
            totals(),
            FrameCounts {
                frames: kept,
                ..FrameCounts::default()
            }
        );
        present(0, 300 * MS_NS);
        assert_eq!(
            totals(),
            FrameCounts {
                frames: kept + 1,
                late: 1,
                dropped: 0,
            }
        );
    });
}

#[test]
fn a_frame_that_slept_reports_neither_a_slow_frame_nor_a_stutter() {
    on_every_awake_machine(|machine| {
        report_fps(true);
        let cadence = FrameCadence::new(FrameSlot::Main);
        let submit = |activity, continuous, sleep_ns, work_ns| {
            let started = machine.clock.now();
            machine.sleep(sleep_ns);
            machine.work(work_ns);
            let ended = machine.clock.now();
            cadence.submit_frame(
                Some(BUDGET),
                activity,
                continuous,
                None,
                (started..ended, ended - started),
                None,
            );
        };
        let tick_ns = BUDGET.as_nanos() as u64;
        for sleep_ns in [0, 0, SECOND_NS, 0, 0] {
            submit(FrameActivity::Animation, true, sleep_ns, tick_ns);
        }
        assert!(take_fps_events(0).is_empty());
        let mut totals = serde_json::Map::new();
        fps_totals()[FrameSlot::Main as usize].write(&WindowFps::default(), &mut totals, "");
        assert_eq!(totals["missed_refreshes"], 0);
        submit(FrameActivity::Click, false, 0, 300 * MS_NS);
        let reports = take_fps_events(0);
        let kinds: Vec<_> = reports.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [SLOW_FRAME_EVENT, FPS_EVENT]);
        assert_eq!(reports[0].1["work_us"], 300_000);
        report_fps(false);
    });
}

#[test]
fn slept_time_is_never_looked_up_for_a_measurement_under_the_floor() {
    on_every_awake_machine(|machine| {
        let measure = |us: u64| {
            keystroke_began();
            let guard = command("quick");
            machine.work(us * 1_000);
            drop(guard);
            keystroke_handled(Some("quick_key"));
        };
        for us in [0, 1, 16_667, STALL_FLOOR_US - 1] {
            measure(us);
        }
        assert_eq!(TEST_LOOKUPS.load(Relaxed), 0);
        measure(STALL_FLOOR_US);
        assert!(TEST_LOOKUPS.load(Relaxed) > 0);
    });
}

#[test]
fn a_turn_never_waits_for_another_thread_that_reads_the_sleep_log() {
    on_every_awake_machine(|machine| {
        let started = now_ns();
        machine.sleep(HOUR_NS);
        machine.work(SECOND_NS);
        let reading = SLEEPS.lock();
        let (began, returned) = std::sync::mpsc::channel();
        let turn = std::thread::spawn(move || {
            turn_began();
            let _ = began.send(());
        });
        assert_eq!(
            returned.recv_timeout(Duration::from_secs(60)),
            Ok(()),
            "the turn waits for the sleep log"
        );
        drop(reading);
        turn.join().unwrap();
        turn_began();
        assert_eq!(awake_between_ns(started, now_ns()), SECOND_NS);
    });
}

#[derive(Clone, Copy, Debug)]
enum Event {
    ShortWork,
    LongWork,
    Nap,
    Night,
    TurnBegins,
}

const EVENTS: [Event; 5] = [
    Event::ShortWork,
    Event::LongWork,
    Event::Nap,
    Event::Night,
    Event::TurnBegins,
];
const EVENTS_BEFORE: u32 = 2;
const EVENTS_INSIDE: u32 = 4;

fn events(mut path: usize, count: u32) -> Vec<Event> {
    (0..count)
        .map(|_| {
            let event = EVENTS[path % EVENTS.len()];
            path /= EVENTS.len();
            event
        })
        .collect()
}

fn happens(machine: &Machine, event: Event) -> u64 {
    let (work_ns, sleep_ns) = match event {
        Event::ShortWork => (100 * MS_NS, 0),
        Event::LongWork => (6 * SECOND_NS, 0),
        Event::Nap => (0, SECOND_NS),
        Event::Night => (0, 9 * HOUR_NS),
        Event::TurnBegins => {
            turn_began();
            (0, 0)
        }
    };
    machine.sleep(sleep_ns);
    machine.work(work_ns);
    work_ns
}

#[test]
fn every_order_of_sleep_work_and_turns_measures_exactly_the_awake_time() {
    on_every_awake_machine(|machine| {
        for before in 0..EVENTS.len().pow(EVENTS_BEFORE) {
            for inside in 0..EVENTS.len().pow(EVENTS_INSIDE) {
                machine.restart();
                turn_began();
                let before = events(before, EVENTS_BEFORE);
                let inside = events(inside, EVENTS_INSIDE);
                for event in &before {
                    happens(machine, *event);
                }
                turn_began();
                let started = now_ns();
                let awake_ns: u64 = inside.iter().map(|event| happens(machine, *event)).sum();
                assert_eq!(
                    awake_between_ns(started, now_ns()),
                    awake_ns,
                    "{before:?} then {inside:?}"
                );
            }
        }
    });
}
