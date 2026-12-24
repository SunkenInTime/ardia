use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Started,
    ProgressFilled,
    Stop { still_loading: bool },
    Flush { still_loading: bool },
    Settled,
}

const STILL: Event = Event::Stop {
    still_loading: true,
};
const ENDED: Event = Event::Stop {
    still_loading: false,
};

fn expected(history: &[Event]) -> (bool, bool) {
    let Some(start) = history.iter().rposition(|event| *event == Event::Started) else {
        return (false, false);
    };
    let load = &history[start + 1..];
    let filled = load
        .iter()
        .position(|event| *event == Event::ProgressFilled)
        .unwrap_or(load.len());
    let lost = (filled..load.len()).find(|at| load[*at] == STILL);
    let over = load.iter().enumerate().any(|(at, event)| {
        *event == Event::Settled || (*event == ENDED && lost.is_none_or(|lost| at < lost))
    });
    let owes = filled < load.len() && lost.is_none() && load[..filled].contains(&STILL);
    (!over && lost.is_some(), !over && owes)
}

fn walk(load: StoppedLoad, history: &mut Vec<Event>, left: usize, seen: &mut usize) {
    *seen += 1;
    assert_eq!(
        (load.dropped(), load.owes_stop()),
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
