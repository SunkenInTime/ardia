use std::collections::{HashSet, VecDeque};

use super::*;

type Step = LostStep<u8, u8>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    HeadsFor { entry: u8, kept: bool },
    Asks { entry: u8, sends_a_form: bool },
    AsksAgain,
    Allowed { ours: bool },
    Started { ours: bool },
    Answered,
    DataCame,
    Settled { ours: bool },
    Stopped,
    Landed,
    Ended,
    TimeIsUp { stop_waits: bool },
    GoesAgain,
    OldTimer,
}

const MOMENTS: [Moment; 22] = [
    Moment::HeadsFor {
        entry: 0,
        kept: true,
    },
    Moment::HeadsFor {
        entry: 1,
        kept: true,
    },
    Moment::HeadsFor {
        entry: 1,
        kept: false,
    },
    Moment::Asks {
        entry: 0,
        sends_a_form: false,
    },
    Moment::Asks {
        entry: 1,
        sends_a_form: false,
    },
    Moment::Asks {
        entry: 1,
        sends_a_form: true,
    },
    Moment::AsksAgain,
    Moment::Allowed { ours: true },
    Moment::Allowed { ours: false },
    Moment::Started { ours: true },
    Moment::Started { ours: false },
    Moment::Answered,
    Moment::DataCame,
    Moment::Settled { ours: true },
    Moment::Settled { ours: false },
    Moment::Stopped,
    Moment::Landed,
    Moment::Ended,
    Moment::TimeIsUp { stop_waits: false },
    Moment::TimeIsUp { stop_waits: true },
    Moment::GoesAgain,
    Moment::OldTimer,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Reached {
    Question,
    Permission,
    Start,
    Answer,
    Data,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Watched {
    navigation: u8,
    entry: u8,
    from: u8,
    kept: bool,
    reached: Reached,
}

impl Watched {
    fn reaches(&mut self, after: Reached, next: Reached) -> bool {
        let first = self.reached == after;
        if first {
            self.reached = next;
        }
        first
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Facts {
    heading: Option<(u8, bool)>,
    navigations: u8,
    watched: Option<Watched>,
    ticket: u64,
    lost: Option<u8>,
    second_try: Option<(u8, u8)>,
    showing: Option<(u8, u8)>,
}

fn left(entry: u8, kept: bool) -> u8 {
    entry + if kept { 10 } else { 20 }
}

fn asks(step: &mut Step, facts: &mut Facts, navigation: u8, entry: u8, sends_a_form: bool) {
    step.asked(navigation, !sends_a_form, |a, b| a == b, |to| *to == entry);
    let again = facts
        .second_try
        .take_if(|(again, _)| *again == navigation)
        .is_some();
    let heading = facts.heading.take().filter(|(to, _)| *to == entry);
    let watched = heading.filter(|_| !sends_a_form && !again);
    facts.watched = watched.map(|(entry, kept)| Watched {
        navigation,
        entry,
        from: left(entry, kept),
        kept,
        reached: Reached::Question,
    });
    facts.lost = None;
}

fn waits(facts: &mut Facts, wait: Option<Wait>, expected: Option<f64>) {
    assert_eq!(wait.map(|wait| wait.seconds), expected, "{facts:?}");
    facts.ticket = wait.map_or(facts.ticket, |wait| wait.ticket);
}

fn reach(facts: &mut Facts, after: Reached, next: Reached) -> bool {
    let watched = facts.watched.as_mut();
    watched.is_some_and(|watched| watched.reaches(after, next))
}

fn happens(step: &mut Step, facts: &mut Facts, moment: Moment) -> bool {
    let current = facts.watched.map(|watched| watched.navigation);
    let is = |ours: bool| move |navigation: &u8| ours && Some(*navigation) == current;
    match moment {
        Moment::HeadsFor { entry, kept } => {
            step.heading_for(entry, Some(left(entry, kept)), kept);
            facts.heading = Some((entry, kept));
            facts.watched = facts
                .watched
                .filter(|w| w.entry == entry && w.reached != Reached::Stop);
            facts.lost = None;
        }
        Moment::Asks {
            entry,
            sends_a_form,
        } => {
            facts.navigations += 1;
            asks(step, facts, facts.navigations, entry, sends_a_form);
        }
        Moment::AsksAgain => {
            if let Some((navigation, entry)) = facts.second_try {
                asks(step, facts, navigation, entry, false);
            }
        }
        Moment::Allowed { ours } => {
            let wait = step.allowed(is(ours));
            let first = ours && reach(facts, Reached::Question, Reached::Permission);
            waits(facts, wait, first.then_some(PATIENCE_TO_START));
        }
        Moment::Started { ours } => {
            step.started(is(ours));
            if ours && facts.watched.is_some() {
                reach(facts, Reached::Permission, Reached::Start);
            } else {
                facts.watched = None;
                facts.lost = None;
            }
        }
        Moment::Answered => {
            step.answered();
            reach(facts, Reached::Start, Reached::Answer);
        }
        Moment::DataCame => {
            let wait = step.data_came();
            let kept = facts.watched.is_some_and(|watched| watched.kept);
            let first = kept && reach(facts, Reached::Answer, Reached::Data);
            waits(facts, wait, first.then_some(PATIENCE_TO_SHOW));
        }
        Moment::Settled { ours } => {
            step.settled(is(ours));
            facts.watched = facts.watched.filter(|_| !ours);
        }
        Moment::Ended => {
            step.ended();
            facts.heading = None;
            facts.watched = None;
            facts.lost = None;
            facts.second_try = None;
        }
        Moment::Stopped => {
            let wait = step.stopped();
            let runs = facts.watched.filter(|w| w.reached > Reached::Question);
            waits(facts, wait, runs.map(|_| PATIENCE_TO_SHOW));
            facts.watched = runs.map(|watched| Watched {
                reached: Reached::Stop,
                ..watched
            });
            match runs {
                Some(watched) if watched.reached != Reached::Stop => {
                    facts.showing = Some((watched.from, watched.entry));
                }
                Some(_) => {}
                None => {
                    facts.heading = None;
                    facts.lost = None;
                    facts.second_try = None;
                }
            }
        }
        Moment::Landed => {
            step.landed();
            facts.showing = None;
        }
        Moment::TimeIsUp { stop_waits } => {
            let due = [Reached::Permission, Reached::Data, Reached::Stop];
            let stuck = facts.watched.filter(|w| due.contains(&w.reached));
            let ends = |w: &Watched| stop_waits || w.reached == Reached::Stop;
            let expected = stuck.map(|watched| match ends(&watched) {
                true => Overdue::EndLoad,
                false => Overdue::GoAgain,
            });
            assert_eq!(step.overdue(facts.ticket, stop_waits), expected);
            if let Some(watched) = stuck {
                facts.watched = None;
                facts.lost = (!ends(&watched)).then_some(watched.entry);
                if stop_waits && watched.reached != Reached::Stop {
                    facts.showing = Some((watched.from, watched.entry));
                }
            }
        }
        Moment::GoesAgain => {
            let lost = facts.lost.take();
            assert_eq!(step.take_lost(), lost, "{facts:?}");
            if let Some(entry) = lost {
                facts.navigations += 1;
                step.went_again(Some(facts.navigations));
                facts.second_try = Some((facts.navigations, entry));
                return true;
            }
        }
        Moment::OldTimer => {
            if let Some(old) = facts.ticket.checked_sub(1) {
                assert_eq!(step.overdue(old, false), None);
            }
        }
    }
    false
}

#[test]
fn in_every_order_a_lost_step_is_repeated_once_and_only_while_it_is_stuck() {
    const LENGTH: usize = 14;
    let mut seen: HashSet<(Step, Facts)> = HashSet::new();
    let mut open = VecDeque::from([(Step::default(), Facts::default(), 0)]);
    let mut repeats = 0;
    while let Some((step, facts, length)) = open.pop_front() {
        if !seen.insert((step.clone(), facts.clone())) || length == LENGTH {
            continue;
        }
        for moment in MOMENTS {
            let (mut step, mut facts) = (step.clone(), facts.clone());
            repeats += u32::from(happens(&mut step, &mut facts, moment));
            let unstarted = facts
                .watched
                .is_some_and(|watched| watched.reached == Reached::Permission);
            assert_eq!(step.waits_for_start(), unstarted, "{facts:?}");
            for listed in [0, 1] {
                let shown = facts.showing.filter(|(_, lost)| *lost == listed);
                let shown = shown.map(|(shown, _)| shown);
                assert_eq!(step.shown_instead_of(&listed), shown.as_ref(), "{facts:?}");
            }
            open.push_back((step, facts, length + 1));
        }
    }
    assert!(repeats > 20 && seen.len() > 600, "{repeats} {}", seen.len());
}

#[test]
fn a_second_try_is_never_repeated_and_the_next_step_is_watched_again() {
    let mut step = Step::default();
    let stuck = |step: &mut Step, navigation: u8| {
        step.heading_for(7, Some(6), true);
        step.asked(navigation, true, |a, b| a == b, |to| *to == 7);
        step.allowed(|asked| *asked == navigation)
    };
    let first = stuck(&mut step, 1).expect("the first try is watched");
    assert_eq!(step.overdue(first.ticket, false), Some(Overdue::GoAgain));
    assert_eq!(step.take_lost(), Some(7));
    assert_eq!(step.take_lost(), None);
    step.went_again(Some(2));
    assert_eq!(stuck(&mut step, 2), None);
    assert!(stuck(&mut step, 3).is_some());
}

#[test]
fn only_a_step_that_ardia_did_not_aim_strays_and_only_after_a_stopped_lost_step() {
    for (stopped, aimed, again) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
        let mut step = Step::default();
        step.heading_for(2, Some(3), true);
        step.asked(1, true, |a, b| a == b, |to| *to == 2);
        assert!(step.allowed(|asked| *asked == 1).is_some());
        if stopped {
            assert!(step.stopped().is_some());
        }
        if aimed {
            step.aims_at(1);
        }
        step.heading_for(1, Some(3), false);
        let strays = stopped && !aimed;
        assert_eq!(step.stray_heading(), strays.then_some((&1, &3, &2)));
        assert_eq!(
            step.stray_heading().is_some(),
            stopped,
            "an aim counts once"
        );
        if again {
            step.landed();
            assert_eq!(step.stray_heading(), None, "a page that landed ends it");
        } else if strays {
            step.go_instead(None);
            assert_eq!(step.shown_instead_of(&1), Some(&3), "still the page shown");
            assert_eq!(step.shown_instead_of(&2), Some(&3));
            step.landed();
            assert_eq!(step.shown_instead_of(&1), None);
        }
    }
}

#[test]
fn a_redirected_step_is_watched_like_a_first_try() {
    let mut step = Step::default();
    step.go_instead(Some(5));
    assert_eq!(step.take_lost(), Some(5));
    step.went_again(Some(1));
    step.heading_for(5, Some(3), true);
    step.asked(1, true, |a, b| a == b, |to| *to == 5);
    let wait = step.allowed(|asked| *asked == 1).expect("it is watched");
    assert_eq!(step.overdue(wait.ticket, false), Some(Overdue::GoAgain));
    assert_eq!(step.take_lost(), Some(5));
    step.went_again(Some(2));
    step.heading_for(5, Some(3), true);
    step.asked(2, true, |a, b| a == b, |to| *to == 5);
    assert_eq!(step.allowed(|asked| *asked == 2), None);
    step.go_instead(None);
    assert_eq!(step.take_lost(), None);
}
