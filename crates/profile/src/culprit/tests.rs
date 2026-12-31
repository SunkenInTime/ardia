use std::time::Duration;

use serde_json::{Map, Value};

use super::*;
use crate::expect::{self, Category, PresentPath, Renderer};
use crate::names::{FrameSlot, Span};
use crate::record::{self, FrozenClock, freeze_clock};
use crate::report::{FREEZE_EVENT, PERF_EVENT, Telemetry};
use crate::trace::flight::note;
use crate::{FrameActivity, FrameCadence, TELEMETRY_INTERVAL};

const WINDOW: u64 = 9;
const APART_NS: u64 = 100_000_000_000_000;
static NEXT_CLOCK_NS: AtomicU64 = AtomicU64::new(APART_NS);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn with_clock(test: impl FnOnce(&FrozenClock)) {
    let _guard = crate::tests::GLOBALS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    record::reset_for_tests();
    expect::reset_for_tests();
    crate::mark_main_thread();
    let clock = freeze_clock(NEXT_CLOCK_NS.fetch_add(APART_NS, Relaxed));
    test(&clock);
    drop(clock);
    expect::reset_for_tests();
    record::reset_for_tests();
}

fn stall(clock: &FrozenClock, us: u64) -> &'static str {
    record::main_busy_began(crate::now_ns());
    clock.advance(Duration::from_micros(us));
    record::main_busy_ended(crate::now_ns());
    let culprit = crate::recent_hangs()[0].culprit;
    clock.advance(Duration::from_secs(6));
    culprit
}

fn repeat(clock: &FrozenClock, kind: EventKind, times: u32, gap: Duration) {
    for _ in 0..times {
        clock.advance(gap);
        note(kind, 1, 0);
    }
}

fn sharing(clock: &FrozenClock) -> Telemetry {
    let mut telemetry = Telemetry::new(clock.now());
    assert!(
        telemetry
            .tick(Some("a"), clock.now(), TELEMETRY_INTERVAL)
            .is_empty()
    );
    clock.advance(ms(1));
    telemetry
}

fn hour(telemetry: &mut Telemetry, clock: &FrozenClock) -> Vec<(&'static str, Map<String, Value>)> {
    telemetry.tick(
        Some("a"),
        clock.advance(TELEMETRY_INTERVAL),
        TELEMETRY_INTERVAL,
    )
}

fn perf(telemetry: &mut Telemetry, clock: &FrozenClock) -> Map<String, Value> {
    let events = hour(telemetry, clock);
    let found = events.into_iter().find(|(name, _)| *name == PERF_EVENT);
    found.expect("perf_gpui is sent").1
}

fn health(idle: bool, transaction: bool) {
    expect::update_health(WINDOW, |health| {
        health.presenting.renderer = Some(Renderer {
            presentation: if idle {
                "idle_detached"
            } else {
                "animated_display_link"
            },
            path: PresentPath {
                presents_with_transaction: transaction,
                ..PresentPath::default()
            },
            ..Renderer::default()
        });
    });
}

fn stuck() -> u64 {
    IDLE_TRANSACTIONS_STUCK.load(Relaxed)
}

#[test]
fn a_stall_nothing_measured_is_named_by_the_events_just_before_it() {
    with_clock(|clock| {
        repeat(clock, EventKind::FocusChange, 10, ms(12));
        assert_eq!(stall(clock, 386_500), "focus_change_burst");
        repeat(clock, EventKind::FocusChange, 7, ms(12));
        assert_eq!(stall(clock, 425_800), "os_event_loop", "too few changes");
        repeat(clock, EventKind::FocusChange, 20, ms(51));
        assert_eq!(stall(clock, 425_800), "os_event_loop", "too far apart");
        repeat(clock, EventKind::FocusChange, 10, ms(12));
        clock.advance(ms(51));
        assert_eq!(stall(clock, 425_800), "os_event_loop", "too long ago");
        for (kind, name) in [
            (EventKind::FrameStart, "frame_present"),
            (EventKind::FrameEnd, "frame_present"),
            (EventKind::EngineIpcSend, "ipc_wait"),
            (EventKind::EngineIpcRecv, "engine_reply"),
            (EventKind::Action, "os_event_loop"),
        ] {
            note(kind, 0, 0);
            assert_eq!(stall(clock, 250_000), name, "{kind:?}");
        }
    });
}

#[test]
fn the_latest_event_names_a_stall_even_when_an_older_one_was_recorded_after_it() {
    let event = |kind, timestamp_ns| FlightEvent {
        kind,
        timestamp_ns,
        ..FlightEvent::default()
    };
    let events = [
        event(EventKind::EngineIpcSend, 1_000_000_020),
        event(EventKind::FrameEnd, 1_000_000_010),
    ];
    assert_eq!(
        StallCulprit::before(1_000_000_030, &events),
        StallCulprit::IpcWait
    );
}

#[test]
fn measured_work_keeps_its_own_name_and_counts_under_a_fixed_one() {
    with_clock(|clock| {
        repeat(clock, EventKind::FocusChange, 10, ms(12));
        record::span(Span::SessionSave).end_after(ms(410));
        assert_eq!(crate::recent_hangs()[0].culprit, "session.save");
        for kind in StallCulprit::ALL {
            assert_eq!(StallCulprit::of(kind.name()), *kind);
        }
        for (name, kind) in [
            ("session.save", StallCulprit::SessionSave),
            ("control.handler", StallCulprit::ControlHandler),
            ("frame.settings", StallCulprit::FramePresent),
            ("omnibox::Confirm", StallCulprit::OtherWork),
        ] {
            assert_eq!(StallCulprit::of(name), kind, "{name}");
        }
        assert_eq!(
            STALLS_BY[StallCulprit::SessionSave as usize].load(Relaxed),
            1
        );
    });
}

#[test]
fn a_window_left_presenting_in_a_transaction_while_idle_counts_once_a_stretch() {
    with_clock(|clock| {
        expect::window_opened(WINDOW, Category::Main);
        let hold = |idle, transaction, seconds: u64| {
            for _ in 0..=seconds {
                health(idle, transaction);
                clock.advance(ms(1_000));
            }
            stuck()
        };
        assert_eq!(hold(true, true, 4), 0, "not for long enough");
        assert_eq!(hold(true, false, 20), 0, "the flag cleared");
        assert_eq!(hold(false, true, 20), 0, "the window is animating");
        assert_eq!(hold(true, true, 5), 1);
        assert_eq!(hold(true, true, 60), 1, "the same stretch counts once");
        for _ in 0..10 {
            expect::frame_presented(WINDOW, clock.now());
            health(true, true);
            clock.advance(ms(3_000));
            health(true, true);
        }
        assert_eq!(stuck(), 1, "a window that keeps drawing isn't idle");
        clock.advance(ms(5_000));
        health(true, true);
        assert_eq!(stuck(), 2);
    });
}

#[test]
fn the_hourly_event_counts_only_what_began_while_sharing() {
    with_clock(|clock| {
        expect::window_opened(WINDOW, Category::Main);
        health(true, true);
        repeat(clock, EventKind::FocusChange, 7, ms(12));
        let mut telemetry = sharing(clock);
        repeat(clock, EventKind::FocusChange, 3, ms(12));
        clock.advance(ms(9_000));
        health(true, true);
        let before = perf(&mut telemetry, clock);
        assert_eq!(before["focus_change_burst"], 0);
        assert_eq!(before["idle_presents_with_transaction_stuck"], 0);

        repeat(clock, EventKind::FocusChange, 30, ms(12));
        stall(clock, 386_500);
        expect::frame_presented(WINDOW, clock.now());
        health(true, true);
        clock.advance(ms(5_000));
        health(true, true);
        let first = perf(&mut telemetry, clock);
        assert_eq!(first["focus_change_burst"], 1);
        assert_eq!(first["idle_presents_with_transaction_stuck"], 1);
        assert_eq!(first["stall_culprit_focus_change_burst"], 1);
        assert_eq!(first["main_stall_250_500ms"], 1);

        let next = perf(&mut telemetry, clock);
        assert_eq!(next["focus_change_burst"], 0);
        assert_eq!(next["idle_presents_with_transaction_stuck"], 0);
        assert_eq!(next["stall_culprit_focus_change_burst"], 0);
    });
}

#[test]
fn swipe_misses_carry_the_display_and_every_value_is_a_number_or_a_fixed_word() {
    with_clock(|clock| {
        for (hz, bucket) in [(60, "60hz"), (120, "120hz_plus"), (90, "other")] {
            let mut telemetry = sharing(clock);
            let cadence = FrameCadence::new(FrameSlot::Main);
            let budget = Duration::from_nanos(1_000_000_000 / hz);
            for refreshes in [1, 1, 3, 1] {
                clock.advance(budget * refreshes);
                cadence.submit(
                    Some(budget),
                    Some(FrameActivity::ProfileSwipe),
                    Duration::ZERO,
                    None,
                );
            }
            note(EventKind::EngineIpcSend, 7, 0);
            stall(clock, 425_800);
            let events = hour(&mut telemetry, clock);
            let find = |event| &events.iter().find(|(name, _)| *name == event).unwrap().1;
            let perf = find(PERF_EVENT);
            assert_eq!(perf["display_refresh"], bucket);
            assert_eq!(perf["frame_main_profile_swipe_fps_intervals"], 3);
            assert_eq!(perf["frame_main_profile_swipe_missed_refreshes"], 2);
            assert_eq!(find(FREEZE_EVENT)["activity"], "ipc_wait");
            for (key, value) in perf {
                let fixed = ["60hz", "120hz_plus", "other", "submitted"];
                assert!(
                    value.is_number() || value.as_str().is_some_and(|word| fixed.contains(&word)),
                    "{key} is {value}"
                );
            }
            telemetry.tick(None, clock.now(), TELEMETRY_INTERVAL);
        }
    });
}
