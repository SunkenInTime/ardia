use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Started,
    ProgressFilled,
    Stop { still_loading: bool },
    Flush { still_loading: bool },
    NewerSent,
    Settled,
}

const STILL: Event = Event::Stop {
    still_loading: true,
};
const ENDED: Event = Event::Stop {
    still_loading: false,
};

fn expected(history: &[Event]) -> (bool, bool, bool) {
    let Some(start) = history.iter().rposition(|event| *event == Event::Started) else {
        return (false, false, false);
    };
    let load = &history[start + 1..];
    let filled = load
        .iter()
        .position(|event| *event == Event::ProgressFilled)
        .unwrap_or(load.len());
    let since_newer = |at: usize| {
        load[..at]
            .iter()
            .rposition(|event| *event == Event::NewerSent)
            .map_or(0, |newer| newer + 1)
    };
    let dropped_by = |at: usize| (since_newer(at).max(filled)..at).any(|at| load[at] == STILL);
    let over = load
        .iter()
        .enumerate()
        .any(|(at, event)| *event == Event::Settled || (*event == ENDED && !dropped_by(at)));
    let dropped = dropped_by(load.len());
    let owes = filled < load.len()
        && !dropped
        && (since_newer(load.len())..filled).any(|at| load[at] == STILL);
    (!over && dropped, !over && owes, !over && !dropped)
}

fn walk(load: StoppedLoad, history: &mut Vec<Event>, left: usize, seen: &mut usize) {
    *seen += 1;
    assert_eq!(
        (load.dropped(), load.owes_stop(), load.unshown()),
        expected(history),
        "{history:?}"
    );
    if left == 0 {
        return;
    }
    for event in [
        Event::Started,
        Event::ProgressFilled,
        STILL,
        ENDED,
        Event::Flush {
            still_loading: true,
        },
        Event::Flush {
            still_loading: false,
        },
        Event::NewerSent,
        Event::Settled,
    ] {
        let mut next = load;
        let recorded = match event {
            Event::Started => {
                next.started();
                event
            }
            Event::ProgressFilled => {
                assert_eq!(next.progress_filled(), next.owes_stop(), "{history:?}");
                event
            }
            Event::NewerSent => {
                assert_eq!(next.replaced(), load.dropped(), "{history:?}");
                assert!(!next.dropped() && !next.owes_stop(), "{history:?}");
                event
            }
            Event::Settled => {
                assert_eq!(next.settled(), load.dropped(), "{history:?}");
                assert_eq!(next, StoppedLoad::default(), "{history:?}");
                event
            }
            Event::Flush { .. } if !load.owes_stop() => continue,
            Event::Stop { still_loading } | Event::Flush { still_loading } => {
                if still_loading && load.dropped() {
                    continue;
                }
                next.stop_pressed();
                let newly = next.stop_sent(still_loading);
                assert_eq!(newly, next.dropped() && !load.dropped(), "{history:?}");
                assert!(!next.owes_stop(), "{history:?}");
                Event::Stop { still_loading }
            }
        };
        history.push(recorded);
        walk(next, history, left - 1, seen);
        history.pop();
    }
}

#[test]
fn every_order_of_events_ends_only_a_stopped_load_whose_old_process_let_go() {
    let mut seen = 0;
    walk(StoppedLoad::default(), &mut Vec::new(), 7, &mut seen);
    assert!(seen > 50_000, "walked only {seen} histories");
}

#[test]
fn a_stopped_step_that_webkit_forgot_is_dropped_until_the_next_load() {
    let mut never_started = StoppedLoad::default();
    never_started.forgotten();
    let mut started = StoppedLoad::default();
    started.started();
    started.stop_pressed();
    assert!(!started.stop_sent(true));
    started.forgotten();
    for mut load in [never_started, started] {
        assert!(load.dropped() && !load.owes_stop() && !load.unshown());
        load.started();
        assert!(!load.dropped() && load.unshown());
    }
}

#[test]
fn a_dropped_load_that_shows_again_after_a_refused_newer_one_is_dropped_again() {
    let mut load = StoppedLoad::default();
    load.started();
    load.progress_filled();
    load.stop_pressed();
    assert!(load.stop_sent(true));
    assert!(load.replaced());
    assert!(!load.dropped() && !load.owes_stop());
    load.stop_pressed();
    assert!(load.stop_sent(true));
    assert!(load.dropped());
}
