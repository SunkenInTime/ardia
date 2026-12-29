use super::model::{Event, World, surface, tabs};
use super::*;
use std::collections::HashSet;

const MAX_WAIT_MS: u64 = 2;
const SIZE: (u32, u32) = (800, 600);
const DEPTH: usize = 10;
const ONE: EngineEpoch = EngineEpoch(1);
const TWO: EngineEpoch = EngineEpoch(2);
const THREE: EngineEpoch = EngineEpoch(3);
const CONFIG: HotSwapConfig = HotSwapConfig {
    ready_timeout_ms: MAX_WAIT_MS,
    surface_timeout_ms: MAX_WAIT_MS,
    drain_timeout_ms: MAX_WAIT_MS,
};

fn events(last_issued: EngineEpoch) -> Vec<Event> {
    let mut inputs = vec![
        HotSwapInput::Cancel,
        HotSwapInput::Tick,
        HotSwapInput::Visible(TabSet::EMPTY),
        HotSwapInput::Visible(tabs(&[1])),
        HotSwapInput::Visible(tabs(&[2])),
        HotSwapInput::Visible(tabs(&[1, 2])),
        surface(last_issued, 1, (0, 600)),
        surface(last_issued, 1, (800, 0)),
    ];
    for epoch in (1..=last_issued.0 + 1).map(EngineEpoch) {
        inputs.extend([
            HotSwapInput::Ready { epoch },
            HotSwapInput::Lost { epoch },
            surface(epoch, 1, SIZE),
            surface(epoch, 2, SIZE),
        ]);
    }
    let mut events: Vec<Event> = inputs.into_iter().map(Event::Step).collect();
    events.extend([
        Event::Request(TabSet::EMPTY),
        Event::Request(tabs(&[1])),
        Event::Request(tabs(&[1, 2])),
        Event::Adopt(last_issued),
        Event::Adopt(EngineEpoch(last_issued.0 + 1)),
    ]);
    events
}

#[test]
fn every_reachable_state_keeps_its_promises_and_settles_at_the_deadline() {
    let start = World::new(CONFIG, 0);
    let mut seen = HashSet::from([start.clone()]);
    let mut frontier = vec![start];
    let mut actions = HashSet::new();
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for world in frontier {
            world.clone().settle();
            for wait_ms in [0, 1] {
                for event in events(world.swap.last_issued()) {
                    let mut after = world.clone();
                    after.now_ms += wait_ms;
                    actions.insert(after.apply(event));
                    if seen.insert(after.clone()) {
                        next.push(after);
                    }
                }
            }
        }
        frontier = next;
    }
    for world in &mut frontier {
        world.settle();
    }
    for outcome in [
        HotSwapOutcome::Completed,
        HotSwapOutcome::Promoted {
            tabs_replayed: false,
        },
        HotSwapOutcome::Promoted {
            tabs_replayed: true,
        },
        HotSwapOutcome::Aborted(AbortReason::StandbyLost),
        HotSwapOutcome::Aborted(AbortReason::TimedOut),
        HotSwapOutcome::Aborted(AbortReason::Cancelled),
    ] {
        assert!(actions.iter().any(
            |action| matches!(action, HotSwapAction::KillAndFinish(_, seen) if *seen == outcome)
        ));
    }
    assert!(actions.contains(&HotSwapAction::KillAndRecover(ONE)));
}

#[test]
fn the_old_engine_stays_on_screen_until_every_visible_tab_has_painted() {
    let mut swap = HotSwap::new(CONFIG, ONE);
    let both = tabs(&[1, 2]);
    assert_eq!(swap.request(0, both), Ok(HotSwapAction::SpawnStandby(TWO)));
    assert_eq!(swap.request(0, both), Err(HotSwapError::AlreadyInProgress));
    assert_eq!(
        swap.step(1, HotSwapInput::Ready { epoch: TWO }),
        HotSwapAction::ReplayTabs(TWO, both)
    );
    for early in [
        surface(ONE, 2, SIZE),
        surface(TWO, 1, SIZE),
        surface(TWO, 2, (800, 0)),
        surface(TWO, 9, SIZE),
    ] {
        assert_eq!(swap.step(1, early), HotSwapAction::None);
        assert_eq!(swap.active(), ONE);
    }
    assert_eq!(
        swap.step(1, surface(TWO, 2, SIZE)),
        HotSwapAction::CutOverTo(TWO)
    );
    assert_eq!(swap.live_epochs(), [Some(TWO), Some(ONE)]);
    assert_eq!(
        swap.step(2, HotSwapInput::Lost { epoch: ONE }),
        HotSwapAction::KillAndFinish(ONE, HotSwapOutcome::Completed)
    );
    assert_eq!(swap.state(), HotSwapState::Steady { active: TWO });
}

#[test]
fn switching_tabs_mid_swap_waits_for_the_new_tab_and_forgets_the_old_one() {
    let mut swap = HotSwap::new(CONFIG, ONE);
    assert!(swap.request(0, tabs(&[1, 2])).is_ok());
    swap.step(0, HotSwapInput::Ready { epoch: TWO });
    swap.step(0, surface(TWO, 1, SIZE));
    assert_eq!(
        swap.step(0, HotSwapInput::Visible(tabs(&[1, 3]))),
        HotSwapAction::ReplayTabs(TWO, tabs(&[3]))
    );
    assert_eq!(
        swap.step(0, HotSwapInput::Visible(tabs(&[1]))),
        HotSwapAction::CutOverTo(TWO)
    );
}

#[test]
fn a_failed_standby_never_lends_its_epoch_to_the_next_one() {
    let mut swap = HotSwap::new(CONFIG, ONE);
    assert!(swap.request(0, tabs(&[1])).is_ok());
    assert_eq!(
        swap.step(MAX_WAIT_MS, HotSwapInput::Tick),
        HotSwapAction::KillAndFinish(TWO, HotSwapOutcome::Aborted(AbortReason::TimedOut))
    );
    assert_eq!(swap.live_epochs(), [Some(ONE), None]);
    assert_eq!(
        swap.request(3, tabs(&[1])),
        Ok(HotSwapAction::SpawnStandby(THREE))
    );
    swap.step(3, HotSwapInput::Ready { epoch: THREE });
    assert_eq!(swap.step(3, surface(TWO, 1, SIZE)), HotSwapAction::None);
    assert_eq!(swap.active(), ONE);
}

#[test]
fn progress_that_arrives_after_the_deadline_aborts_even_before_a_tick() {
    for late in [
        HotSwapInput::Visible(TabSet::EMPTY),
        surface(TWO, 1, SIZE),
        HotSwapInput::Tick,
    ] {
        let mut swap = HotSwap::new(CONFIG, ONE);
        assert!(swap.request(0, tabs(&[1])).is_ok());
        swap.step(1, HotSwapInput::Ready { epoch: TWO });
        assert_eq!(
            swap.step(1 + MAX_WAIT_MS, late),
            HotSwapAction::KillAndFinish(TWO, HotSwapOutcome::Aborted(AbortReason::TimedOut))
        );
    }
    let mut swap = HotSwap::new(CONFIG, ONE);
    assert!(swap.request(0, tabs(&[1])).is_ok());
    assert_eq!(
        swap.step(MAX_WAIT_MS, HotSwapInput::Ready { epoch: TWO }),
        HotSwapAction::KillAndFinish(TWO, HotSwapOutcome::Aborted(AbortReason::TimedOut))
    );
}

#[test]
fn losing_both_engines_waits_for_the_supervisor() {
    let mut swap = HotSwap::new(CONFIG, ONE);
    assert!(swap.request(0, tabs(&[1])).is_ok());
    assert_eq!(
        swap.step(0, HotSwapInput::Lost { epoch: ONE }),
        HotSwapAction::KillAndFinish(
            ONE,
            HotSwapOutcome::Promoted {
                tabs_replayed: false
            }
        )
    );
    assert_eq!(
        swap.step(0, HotSwapInput::Lost { epoch: TWO }),
        HotSwapAction::KillAndRecover(TWO)
    );
    assert_eq!(swap.live_epochs(), [None, None]);
    assert_eq!(
        swap.request(0, tabs(&[1])),
        Err(HotSwapError::NoActiveEngine)
    );
    assert!(!swap.adopt(TWO));
    assert!(swap.adopt(THREE));
    assert_eq!(swap.live_epochs(), [Some(THREE), None]);
}

#[test]
fn a_swap_that_cannot_start_changes_nothing() {
    let mut swap = HotSwap::new(CONFIG, EngineEpoch(u64::MAX));
    let before = swap.clone();
    assert_eq!(
        swap.request(0, TabSet::EMPTY),
        Err(HotSwapError::EpochsExhausted)
    );
    assert_eq!(swap, before);
    assert_eq!(TabSet::new(&[1; MAX_VISIBLE_TABS + 1]), None);
}
