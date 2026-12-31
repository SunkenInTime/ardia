mod common;

use std::time::{Duration, Instant};

use engine_ipc::{
    Command, EngineClient, EngineEvent, EngineHost, HostConfig, Stamped, SupervisorConfig,
};

const TOO_LATE_MS: u64 = 30_000;
const TOO_LATE: Duration = Duration::from_millis(TOO_LATE_MS);
const DEADLINE: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(5);

#[test]
fn reference_engine_child() {
    common::serve_when_launched_as_the_engine();
}

fn silent_timers() -> SupervisorConfig {
    SupervisorConfig {
        heartbeat_interval_ms: TOO_LATE_MS,
        hang_timeout_ms: TOO_LATE_MS,
        startup_timeout_ms: TOO_LATE_MS,
        shutdown_grace_ms: 500,
        backoff_base_ms: 10,
        backoff_max_ms: 10,
        stable_after_ms: TOO_LATE_MS,
        max_consecutive_restarts: 4,
    }
}

fn start(supervisor: SupervisorConfig) -> (EngineHost, EngineClient) {
    let config = HostConfig {
        supervisor,
        event_capacity: 1,
        backlog_capacity: 1,
        poll_interval: TOO_LATE,
        ..HostConfig::default()
    };
    let started = EngineHost::start(common::engine_launch(), config);
    assert!(started.is_ok(), "{:?}", started.as_ref().err());
    let Ok((host, client)) = started else {
        unreachable!("checked above")
    };
    assert!(wait_until(|| host.engine_pid().is_some()));
    (host, client)
}

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let begin = Instant::now();
    while begin.elapsed() < DEADLINE {
        if done() {
            return true;
        }
        std::thread::sleep(SETTLE);
    }
    false
}

fn navigate(tab: u64) -> Command {
    Command::Navigate {
        tab,
        url: format!("https://ardia.dev/{tab}"),
    }
}

#[test]
fn every_dropped_event_is_reported_without_another_reason_to_wake() {
    const TABS: u64 = 8;
    const READY: u64 = 1;
    const REPLIES_PER_TAB: u64 = 2;
    let (_host, mut client) = start(silent_timers());
    for tab in 1..=TABS {
        assert!(client.submit_command(navigate(tab)).is_ok());
    }
    std::thread::sleep(Duration::from_millis(200));
    let mut events: Vec<Stamped<EngineEvent>> = Vec::new();
    let accounted_for = |events: &[Stamped<EngineEvent>]| {
        events
            .iter()
            .map(|event| match event.value {
                EngineEvent::Overflowed { dropped } => dropped,
                EngineEvent::Ready
                | EngineEvent::CommandAck { .. }
                | EngineEvent::NavigationCommitted { .. } => 1,
                _ => 0,
            })
            .sum::<u64>()
    };
    assert!(
        wait_until(|| {
            client.poll_events(&mut events, 64);
            accounted_for(&events) == READY + TABS * REPLIES_PER_TAB
        }),
        "{events:?}"
    );
}

#[test]
fn dropping_the_client_wakes_the_supervisor_that_stops_the_engine() {
    let (host, client) = start(silent_timers());
    drop(client);
    assert!(wait_until(|| host.engine_pid().is_none()));
    assert_eq!(host.total_restarts(), 0);
}

#[cfg(unix)]
fn signal(pid: Option<u32>, signal: libc::c_int) -> bool {
    pid.and_then(|pid| libc::pid_t::try_from(pid).ok())
        .is_some_and(|pid| unsafe { libc::kill(pid, signal) } == 0)
}

#[cfg(unix)]
fn replaced_after(supervisor: SupervisorConfig, sent: libc::c_int) {
    let (host, mut client) = start(supervisor);
    let mut events: Vec<Stamped<EngineEvent>> = Vec::new();
    let mut ready_in = |epoch| {
        wait_until(|| {
            client.poll_events(&mut events, 64);
            events.iter().any(|event| {
                event.epoch == engine_ipc::EngineEpoch(epoch) && event.value == EngineEvent::Ready
            })
        })
    };
    assert!(ready_in(1));
    assert!(signal(host.engine_pid(), sent));
    assert!(ready_in(2), "the engine was never replaced");
    assert_eq!(host.total_restarts(), 1);
}

#[cfg(unix)]
#[test]
fn a_crash_is_replaced_after_its_backoff() {
    replaced_after(silent_timers(), libc::SIGKILL);
}

#[cfg(unix)]
#[test]
fn a_frozen_engine_is_replaced_at_its_hang_timeout() {
    let timers = SupervisorConfig {
        heartbeat_interval_ms: 25,
        hang_timeout_ms: 1_000,
        ..silent_timers()
    };
    replaced_after(timers, libc::SIGSTOP);
}
