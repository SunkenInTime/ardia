use std::collections::{HashSet, VecDeque};

use super::*;

#[test]
fn raw_fullscreen_states_map_to_expected_variants() {
    assert_eq!(
        FullscreenState::from_raw(0),
        FullscreenState::NotInFullscreen
    );
    assert_eq!(FullscreenState::from_raw(1), FullscreenState::Entering);
    assert_eq!(FullscreenState::from_raw(2), FullscreenState::InFullscreen);
    assert_eq!(FullscreenState::from_raw(3), FullscreenState::Exiting);
    assert_eq!(FullscreenState::from_raw(4), FullscreenState::InFullscreen);
    assert_eq!(FullscreenState::from_raw(-1), FullscreenState::InFullscreen);
}

#[test]
fn non_fullscreen_page_tears_down_immediately() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::NotInFullscreen, false),
        RetireAction::TeardownNow
    );
    assert!(!retire.is_deferred());
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::None
    );
}

#[test]
fn closing_while_entering_fullscreen_waits_for_enter_then_exits_and_tears_down_async() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::Entering, false),
        RetireAction::Hold
    );
    assert!(retire.is_deferred());
    assert_eq!(
        retire.on_state_change(FullscreenState::InFullscreen),
        RetireAction::RequestExitAndHold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::Exiting),
        RetireAction::None
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::None
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::NotInFullscreen),
        RetireAction::TeardownNow
    );
    assert!(!retire.is_deferred());
}

#[test]
fn closing_while_in_fullscreen_requests_exit_and_tears_down_only_after_async_turn() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::InFullscreen, false),
        RetireAction::RequestExitAndHold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::Exiting),
        RetireAction::None
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::NotInFullscreen),
        RetireAction::TeardownNow
    );
}

#[test]
fn closing_while_already_exiting_does_not_request_exit_again() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::Exiting, false),
        RetireAction::Hold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::NotInFullscreen),
        RetireAction::TeardownNow
    );
}

#[test]
fn reentering_fullscreen_before_scheduled_teardown_defers_again() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::InFullscreen, false),
        RetireAction::RequestExitAndHold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::InFullscreen),
        RetireAction::RequestExitAndHold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::NotInFullscreen),
        RetireAction::TeardownNow
    );
}

#[test]
fn a_timeout_before_the_queued_teardown_allows_fullscreen_to_exit_again() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::Exiting, false),
        RetireAction::Hold
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_timeout(FullscreenState::InFullscreen),
        RetireAction::RequestExitAndHold
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::Exiting),
        RetireAction::None
    );
    assert_eq!(
        retire.on_state_change(FullscreenState::NotInFullscreen),
        RetireAction::ScheduleTeardown
    );
    assert_eq!(
        retire.on_scheduled_teardown(FullscreenState::NotInFullscreen),
        RetireAction::TeardownNow
    );
}

#[test]
fn stuck_fullscreen_retries_once_and_forces_teardown_on_second_timeout() {
    let mut retire = FullscreenRetire::default();
    assert_eq!(
        retire.begin(FullscreenState::Entering, false),
        RetireAction::Hold
    );
    assert_eq!(
        retire.on_timeout(FullscreenState::Entering),
        RetireAction::RequestExitAndHold
    );
    assert!(retire.is_deferred());
    assert_eq!(
        retire.on_timeout(FullscreenState::Entering),
        RetireAction::TeardownNow
    );
    assert!(!retire.is_deferred());
}

#[test]
fn forced_drain_on_exit_tears_down_immediately_from_any_deferred_state() {
    for state in [
        FullscreenState::NotInFullscreen,
        FullscreenState::Entering,
        FullscreenState::InFullscreen,
        FullscreenState::Exiting,
    ] {
        let mut retire = FullscreenRetire::default();
        let _ = retire.begin(state, false);
        if retire.is_deferred() {
            assert_eq!(retire.begin(state, true), RetireAction::TeardownNow);
            assert!(!retire.is_deferred());
        }
    }
}

#[test]
fn exhaustive_state_space_preserves_teardown_safety_and_liveness() {
    let states = [
        FullscreenState::NotInFullscreen,
        FullscreenState::Entering,
        FullscreenState::InFullscreen,
        FullscreenState::Exiting,
    ];
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let start = FullscreenRetire::default();
    visited.insert(start);
    queue.push_back(start);

    while let Some(current) = queue.pop_front() {
        for &fs in &states {
            for force in [false, true] {
                let mut next = current;
                let action = next.begin(fs, force);
                if !force && fs.is_active() {
                    assert_ne!(
                        action,
                        RetireAction::TeardownNow,
                        "begin({fs:?}, false) must never tear down while fullscreen is active"
                    );
                }
                if !force && fs == FullscreenState::Exiting {
                    assert_ne!(
                        action,
                        RetireAction::RequestExitAndHold,
                        "begin(Exiting, false) must not double-request exit"
                    );
                }
                if current.stage == RetireStage::TornDown {
                    assert_eq!(action, RetireAction::None);
                    assert_eq!(next.stage, RetireStage::TornDown);
                }
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }

            {
                let mut next = current;
                let action = next.on_state_change(fs);
                assert_ne!(
                    action,
                    RetireAction::TeardownNow,
                    "KVO state change must never tear down synchronously"
                );
                if current.stage == RetireStage::TornDown {
                    assert_eq!(action, RetireAction::None);
                    assert_eq!(next.stage, RetireStage::TornDown);
                }
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }

            {
                let mut next = current;
                let action = next.on_scheduled_teardown(fs);
                if fs.is_active() {
                    assert_ne!(
                        action,
                        RetireAction::TeardownNow,
                        "scheduled teardown must not tear down if fullscreen became active again"
                    );
                }
                if current.stage == RetireStage::TornDown {
                    assert_eq!(action, RetireAction::None);
                    assert_eq!(next.stage, RetireStage::TornDown);
                }
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }

            {
                let mut next = current;
                let action = next.on_timeout(fs);
                if !current.is_deferred() {
                    assert_eq!(action, RetireAction::None);
                    assert_eq!(next, current);
                } else if !fs.is_active()
                    || current.stage == (RetireStage::Exiting { retried: true })
                {
                    assert_eq!(action, RetireAction::TeardownNow);
                    assert_eq!(next.stage, RetireStage::TornDown);
                } else {
                    assert!(
                        matches!(
                            action,
                            RetireAction::Hold | RetireAction::RequestExitAndHold
                        ),
                        "first timeout in {current:?} with {fs:?} must rearm, got {action:?}"
                    );
                    if fs == FullscreenState::Exiting {
                        assert_eq!(action, RetireAction::Hold);
                    }
                    if fs == FullscreenState::InFullscreen {
                        assert_eq!(action, RetireAction::RequestExitAndHold);
                    }
                    for second in states {
                        let mut bounded = next;
                        assert_eq!(bounded.on_timeout(second), RetireAction::TeardownNow);
                        assert_eq!(bounded.stage, RetireStage::TornDown);
                    }
                }
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }
        }
    }

    assert_eq!(visited.len(), 6);
}
