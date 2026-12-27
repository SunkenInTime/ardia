mod common;

use std::thread;
use std::time::{Duration, Instant};

use ardia_engine_ipc::{
    Command, EngineClient, EngineEvent, EngineHost, EngineLaunch, HostConfig, LossReason,
    SupervisorConfig,
};

const DEADLINE: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(5);
const SILENT_ENGINE_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_SILENT_ENGINE";

#[test]
fn reference_engine_child() {
    println!("a library printing to the engine's stdout");
    common::serve_when_launched_as_the_engine();
}

#[test]
fn silent_engine_child() {
    if std::env::var_os(SILENT_ENGINE_ROLE).is_some() {
        thread::sleep(DEADLINE);
        std::process::exit(3);
    }
}

fn start(launch: EngineLaunch, startup_timeout_ms: u64) -> (EngineHost, EngineClient) {
    let started = EngineHost::start(
        launch,
        HostConfig {
            supervisor: SupervisorConfig {
                startup_timeout_ms,
                max_consecutive_restarts: 0,
                ..SupervisorConfig::default()
            },
            ..HostConfig::default()
        },
    );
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
        thread::sleep(SETTLE);
    }
    false
}

#[test]
fn an_engine_whose_stdout_is_noisy_still_answers_commands() {
    let (host, mut client) = start(common::engine_launch(), 15_000);
    let url = "https://ardia.dev/";
    let sent = client.submit_command(Command::Navigate {
        tab: 1,
        url: url.to_owned(),
    });
    assert!(sent.is_ok(), "{sent:?}");
    let mut events = Vec::new();
    let committed = wait_until(|| {
        client.poll_events(&mut events, 64);
        events.iter().any(|event| {
            matches!(&event.value, EngineEvent::NavigationCommitted { tab: 1, url: seen } if seen == url)
        })
    });
    assert!(committed, "{events:?}");
    assert_eq!(host.total_restarts(), 0);
    let io_threads = host.io_threads();
    assert_eq!(host.shutdown().outcome(), Ok(()));
    assert!(wait_until(|| io_threads.live() == 0));
}

#[test]
fn an_engine_that_never_connects_leaves_no_thread_waiting_for_it() {
    let launch = common::relaunch::this_binary_as("silent_engine_child", SILENT_ENGINE_ROLE);
    let (host, mut client) = start(launch, 500);
    let sent = client.submit_command(Command::Close { tab: 1 });
    assert!(sent.is_ok(), "{sent:?}");
    let io_threads = host.io_threads();
    assert!(wait_until(|| io_threads.live() > 0));
    let mut events = Vec::new();
    let timed_out = wait_until(|| {
        client.poll_events(&mut events, 64);
        events.iter().any(|event| {
            matches!(
                event.value,
                EngineEvent::Lost {
                    reason: LossReason::StartupTimeout
                }
            )
        })
    });
    assert!(timed_out, "{events:?}");
    assert!(
        wait_until(|| io_threads.live() == 0),
        "{} engine I/O threads still wait for an engine that is gone",
        io_threads.live()
    );
}
