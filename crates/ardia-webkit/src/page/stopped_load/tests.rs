use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Allowed,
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

fn walk(load: StoppedLoad, coming: bool, history: &mut Vec<Event>, left: usize, seen: &mut usize) {
    *seen += 1;
    let (dropped, owes, unshown) = expected(history);
    assert_eq!(
        (load.dropped(), load.owes_stop(), load.unshown()),
        (dropped, owes, unshown || coming),
        "{history:?}"
    );
    if left == 0 {
        return;
    }
    for event in [
        Event::Allowed,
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
            Event::Allowed => {
                next.allowed();
                assert!(next.unshown(), "{history:?}");
                assert_eq!(next.dropped(), load.dropped(), "{history:?}");
                event
            }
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
        let still_coming = match recorded {
            Event::Allowed => true,
            Event::Started | Event::Settled => false,
            Event::Stop { still_loading } if still_loading => coming && !next.dropped(),
            Event::Stop { .. } => coming && next.dropped(),
            _ => coming,
        };
        history.push(recorded);
        walk(next, still_coming, history, left - 1, seen);
        history.pop();
    }
}

#[test]
fn every_order_of_events_ends_only_a_stopped_load_whose_old_process_let_go() {
    let mut seen = 0;
    walk(StoppedLoad::default(), false, &mut Vec::new(), 7, &mut seen);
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

#[test]
fn an_allowed_load_is_unshown_until_it_starts_ends_or_is_stopped() {
    type End = fn(&mut StoppedLoad);
    let ends: [End; 3] = [
        |load| assert!(!load.settled()),
        |load| {
            load.stop_pressed();
            assert!(!load.stop_sent(false));
        },
        StoppedLoad::forgotten,
    ];
    for end in ends {
        let mut load = StoppedLoad::default();
        assert!(!load.unshown());
        load.allowed();
        assert!(load.unshown());
        load.replaced();
        assert!(load.unshown(), "a newer load doesn't end it by itself");
        end(&mut load);
        assert!(!load.unshown());
    }
}

#[test]
fn only_an_address_with_a_new_fragment_moves_within_the_page() {
    let page = "https://a.test/one?x=1";
    for (url, shown, within) in [
        ("https://a.test/one?x=1#two", Some(page), true),
        (
            "https://a.test/one?x=1#two",
            Some("https://a.test/one?x=1#one"),
            true,
        ),
        (
            "https://a.test/one?x=1",
            Some("https://a.test/one?x=1#one"),
            false,
        ),
        (page, Some(page), false),
        ("https://a.test/one#two", Some(page), false),
        ("https://b.test/one?x=1#two", Some(page), false),
        ("https://a.test/one?x=1#two", None, false),
    ] {
        for (reloads, sends) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(
                moves_within_page(url, shown, reloads, sends),
                within && !reloads && !sends,
                "{url} on {shown:?}: reloads={reloads}, sends={sends}"
            );
        }
    }
}
