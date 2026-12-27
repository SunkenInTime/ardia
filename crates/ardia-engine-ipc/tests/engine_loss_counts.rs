#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ardia_engine_ipc::{
    EngineClient, EngineEpoch, EngineEvent, EngineHost, EngineLaunch, HostConfig, SupervisorConfig,
};
use ardia_telemetry::{consent_now, counts, test_client};

const DEADLINE: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(5);

#[test]
fn reference_engine_child() {
    common::serve_when_launched_as_the_engine();
}

fn config(max_consecutive_restarts: u32) -> HostConfig {
    HostConfig {
        supervisor: SupervisorConfig {
            heartbeat_interval_ms: 20,
            hang_timeout_ms: 1_000,
            startup_timeout_ms: 5_000,
            shutdown_grace_ms: 500,
            backoff_base_ms: 10,
            backoff_max_ms: 50,
            stable_after_ms: 60_000,
            max_consecutive_restarts,
        },
        ..HostConfig::default()
    }
}

fn start(launch: EngineLaunch, max_consecutive_restarts: u32) -> (EngineHost, EngineClient) {
    let started = EngineHost::start(launch, config(max_consecutive_restarts));
    assert!(started.is_ok(), "{:?}", started.as_ref().err());
    let Ok(running) = started else {
        unreachable!("checked above")
    };
    running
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

fn ready(client: &mut EngineClient, epoch: u64) -> bool {
    let mut events = Vec::new();
    wait_until(|| {
        client.poll_events(&mut events, 64);
        events
            .iter()
            .any(|event| event.epoch == EngineEpoch(epoch) && event.value == EngineEvent::Ready)
    })
}

fn signal(host: &EngineHost, signal: libc::c_int) -> bool {
    host.engine_pid()
        .and_then(|pid| libc::pid_t::try_from(pid).ok())
        .is_some_and(|pid| unsafe { libc::kill(pid, signal) } == 0)
}

fn counted() -> BTreeMap<String, u64> {
    counts::take(consent_now().as_ref())
        .into_iter()
        .filter(|(field, _)| field.starts_with("engine_process_"))
        .filter_map(|(field, count)| Some((field, count.as_u64()?)))
        .collect()
}

fn expected(fields: &[(&str, u64)]) -> BTreeMap<String, u64> {
    fields
        .iter()
        .map(|&(field, count)| (field.to_owned(), count))
        .collect()
}

#[test]
fn a_frozen_engine_and_a_killed_one_are_counted_apart() {
    let _telemetry = test_client::start_isolated(true);
    let (host, mut client) = start(common::engine_launch(), 4);
    assert!(ready(&mut client, 1), "the engine child never started");
    assert!(signal(&host, libc::SIGKILL));
    assert!(ready(&mut client, 2), "no engine after the crash");
    assert!(signal(&host, libc::SIGSTOP));
    assert!(ready(&mut client, 3), "no engine after the hang");
    host.shutdown();
    assert_eq!(
        counted(),
        expected(&[
            ("engine_process_crashes", 1),
            ("engine_process_hangs", 1),
            ("engine_process_restarts", 2),
        ])
    );
}

#[test]
fn an_engine_that_cannot_start_is_counted_until_the_app_gives_up() {
    let _telemetry = test_client::start_isolated(true);
    let (host, _client) = start(EngineLaunch::new("/nonexistent/ardia-engine"), 1);
    assert!(wait_until(|| host.total_restarts() == 2));
    host.shutdown();
    assert_eq!(
        counted(),
        expected(&[
            ("engine_process_restarts", 1),
            ("engine_process_restarts_given_up", 1),
            ("engine_process_spawn_failures", 2),
        ])
    );
}

#[test]
fn nothing_is_counted_while_sharing_is_off() {
    let telemetry = test_client::start_isolated(false);
    let (host, _client) = start(EngineLaunch::new("/nonexistent/ardia-engine"), 1);
    assert!(wait_until(|| host.total_restarts() == 2));
    host.shutdown();
    telemetry
        .client
        .set_sharing(true, ardia_telemetry::SharingSource::Settings, None);
    assert!(consent_now().is_some());
    assert_eq!(counted(), BTreeMap::new());
}
