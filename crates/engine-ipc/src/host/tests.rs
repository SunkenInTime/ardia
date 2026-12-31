use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use telemetry::{consent_now, counts, test_client};

use super::{Driver, EngineHost, HostConfig, MAX_PENDING_LIFECYCLE, Shared};
use crate::client::{EngineClient, LIFECYCLE_CAPACITY, connect};
use crate::process::EngineProcess;
use crate::supervisor::{Supervisor, SupervisorConfig, SupervisorInput};
use crate::teardown::tests::{REFUSED, idle_engine, really_kill};
use crate::teardown::{PATIENCE, Teardown, TeardownError};
use crate::{BackpressureError, Command, EngineEpoch, EngineEvent, LossReason, ShellMessage};

type Killed = Arc<Mutex<Vec<u32>>>;

fn driver(max_consecutive_restarts: u32, refusals: usize) -> (Driver, EngineClient, Killed) {
    let config = HostConfig {
        supervisor: SupervisorConfig {
            startup_timeout_ms: 0,
            shutdown_grace_ms: 0,
            backoff_base_ms: 0,
            max_consecutive_restarts,
            ..SupervisorConfig::default()
        },
        ..HostConfig::default()
    };
    let (client, side) = connect(1, 1);
    let mut driver = Driver::new(idle_engine(), config, side);
    let killed = Killed::default();
    let kills = Arc::clone(&killed);
    driver.kill_tree = Box::new(move |process: &mut EngineProcess, _| {
        let asked = kills.lock().map_or(usize::MAX, |mut kills| {
            kills.push(process.id());
            kills.len()
        });
        if asked <= refusals {
            return Err(REFUSED);
        }
        process.kill_tree_within(PATIENCE)
    });
    (driver, client, killed)
}

fn pids(killed: &Killed) -> Vec<u32> {
    killed.lock().map(|pids| pids.clone()).unwrap_or_default()
}

fn failures_counted() -> Option<u64> {
    counts::take(consent_now().as_ref())
        .into_iter()
        .find(|(field, _)| field == "engine_process_teardown_failures")
        .and_then(|(_, count)| count.as_u64())
}

pub(crate) fn silent_engine_that_outlives_its_host() -> io::Result<(EngineHost, EngineClient)> {
    let (driver, client, _killed) = driver(0, usize::MAX);
    EngineHost::supervise(driver).map(|host| (host, client))
}

fn shut_down_at_once(refusals: usize) -> Teardown {
    let (driver, _client, _killed) = driver(0, refusals);
    driver.shared.stop.store(true, Ordering::Release);
    let host = EngineHost::supervise(driver);
    assert!(host.is_ok(), "{:?}", host.as_ref().err());
    host.map(EngineHost::shutdown).unwrap_or_default()
}

#[test]
fn a_released_host_preserves_an_unfinished_teardown() {
    let (sender, hosts) = std::sync::mpsc::sync_channel(1);
    let Ok((host, _client)) = silent_engine_that_outlives_its_host() else {
        unreachable!("the supervisor starts")
    };
    assert!(sender.try_send(host).is_ok());
    drop(sender);
    let teardown = EngineHost::shutdown_when_released(hosts);
    assert_eq!(teardown.outcome(), Err(REFUSED));
    assert_eq!(teardown.wait_until_gone(really_kill(), || true), Ok(()));
}

#[test]
fn shutdown_returns_a_failed_teardown_and_counts_it_once() {
    let _telemetry = test_client::start_isolated(true);
    let teardown = shut_down_at_once(usize::MAX);
    assert_eq!(teardown.outcome(), Err(REFUSED));
    assert_eq!(failures_counted(), Some(1));
    assert_eq!(teardown.wait_until_gone(really_kill(), || true), Ok(()));
}

#[test]
fn shutdown_returns_a_finished_teardown_and_counts_nothing() {
    let _telemetry = test_client::start_isolated(true);
    assert_eq!(shut_down_at_once(0).outcome(), Ok(()));
    assert_eq!(failures_counted(), None);
}

#[test]
fn an_engine_that_failed_on_its_own_still_reports_its_failed_teardown() {
    let (driver, _client, killed) = driver(1, usize::MAX);
    let shared = Arc::clone(&driver.shared);
    let teardown = driver.run();
    assert_eq!(teardown.outcome(), Err(REFUSED));
    assert_eq!(shared.restarts.load(Ordering::Acquire), 2);
    let pids = pids(&killed);
    assert!(
        pids.iter().all(|pid| Some(pid) == pids.first()),
        "a second engine started beside the first: {pids:?}"
    );
}

#[test]
fn no_engine_starts_until_the_one_before_it_is_gone() {
    let (driver, _client, killed) = driver(2, 2);
    assert_eq!(driver.run().outcome(), Ok(()));
    let pids = pids(&killed);
    assert_eq!(pids.len(), 4, "{pids:?}");
    assert!(pids.iter().take(3).all(|pid| Some(pid) == pids.first()));
}

#[test]
fn a_panicked_supervisor_is_not_a_finished_teardown() {
    let host = EngineHost {
        shared: Arc::new(Shared::default()),
        driver: Some(thread::spawn(|| -> Teardown {
            std::panic::resume_unwind(Box::new(()))
        })),
    };
    assert_eq!(
        host.shutdown().outcome(),
        Err(TeardownError::SupervisorPanicked)
    );
}

#[test]
fn a_blocked_writer_delivers_every_accepted_navigation_in_order() {
    let (mut driver, mut client, _) = driver(0, 0);
    driver.feed(SupervisorInput::Start);
    let Some(generation) = driver.generation.as_mut() else {
        unreachable!("the idle engine starts")
    };
    let (outbox, writer) = std::sync::mpsc::sync_channel(1);
    generation.outbox = outbox;
    let navigate = |tab| Command::Navigate {
        tab,
        url: format!("https://ardia.dev/{tab}"),
    };
    let mut expected = Vec::new();
    for tab in 1..=3 {
        let command = navigate(tab);
        let Ok(seq) = client.submit_command(command.clone()) else {
            unreachable!("the writer, stalled slot and client queue each hold one command")
        };
        expected.push(ShellMessage::Command {
            seq: seq.0,
            command,
        });
        driver.pump_commands();
    }
    assert_eq!(
        client.submit_command(navigate(4)),
        Err(BackpressureError::Full(navigate(4)))
    );
    for message in expected {
        let Ok(frame) = message.to_frame() else {
            unreachable!("a short navigation fits in a frame")
        };
        assert_eq!(writer.try_recv(), Ok(frame));
        driver.pump_commands();
    }
    assert!(writer.try_recv().is_err());
}

#[test]
fn an_idle_engine_lets_its_supervisor_rest_until_the_next_heartbeat() {
    let (mut driver, _client, _killed) = driver(0, 0);
    driver.supervisor = Supervisor::new(SupervisorConfig::default());
    driver.feed(SupervisorInput::Start);
    let epoch = driver.supervisor.epoch();
    driver.feed(SupervisorInput::Alive { epoch });
    let heartbeat = Duration::from_millis(SupervisorConfig::default().heartbeat_interval_ms);
    let rest = driver.rest_for();
    assert!(
        rest > heartbeat / 2 && rest <= heartbeat,
        "an idle supervisor rests {rest:?}"
    );
    driver.stalled = Some(Vec::new());
    assert_eq!(driver.rest_for(), driver.config.poll_interval);
    driver.shared.stop.store(true, Ordering::Release);
    assert_eq!(driver.rest_for(), Duration::ZERO);
}

#[test]
fn a_burst_of_overflows_never_pushes_a_loss_out_of_the_waiting_notices() {
    let (mut driver, mut client, _killed) = driver(0, 0);
    let epoch = EngineEpoch::FIRST;
    let reason = LossReason::Crashed;
    driver.emit(epoch, EngineEvent::Lost { reason });
    let bursts = LIFECYCLE_CAPACITY + MAX_PENDING_LIFECYCLE * 2;
    for _ in 0..LIFECYCLE_CAPACITY {
        driver.report_overflow(epoch, 1);
    }
    driver.emit(epoch, EngineEvent::Lost { reason });
    for _ in LIFECYCLE_CAPACITY..bursts {
        driver.report_overflow(epoch, 1);
    }
    let mut seen = Vec::new();
    client.poll_events(&mut seen, usize::MAX);
    driver.flush_lifecycle();
    client.poll_events(&mut seen, usize::MAX);
    let losses = seen
        .iter()
        .filter(|event| event.value == EngineEvent::Lost { reason });
    assert_eq!(losses.count(), 2);
    let dropped: u64 = seen
        .iter()
        .filter_map(|event| match event.value {
            EngineEvent::Overflowed { dropped } => Some(dropped),
            _ => None,
        })
        .sum();
    assert_eq!(usize::try_from(dropped), Ok(bursts));
}
