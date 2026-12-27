#[cfg(unix)]
mod live;

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ardia_engine::out_of_process::{
    ENGINE_BIN_ENV, EngineLink, OUT_OF_PROCESS_ENV, OutOfProcessEngine,
};
use ardia_engine::{EngineError, TabCommand};
use ardia_engine_ipc::{EngineLaunch, HostConfig, SupervisorConfig};

const DEADLINE: Duration = Duration::from_secs(20);

fn config() -> HostConfig {
    HostConfig {
        supervisor: SupervisorConfig {
            heartbeat_interval_ms: 50,
            hang_timeout_ms: 5_000,
            startup_timeout_ms: 10_000,
            shutdown_grace_ms: 2_000,
            backoff_base_ms: 10,
            backoff_max_ms: 50,
            stable_after_ms: 60_000,
            max_consecutive_restarts: 2,
        },
        poll_interval: Duration::from_millis(1),
        ..HostConfig::default()
    }
}

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let begin = Instant::now();
    while begin.elapsed() < DEADLINE {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn missing_engine() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .with_file_name("ardia-engine-that-was-never-installed")
}

#[test]
fn only_the_flag_starts_an_engine_process() {
    let started = OutOfProcessEngine::start_if_requested().unwrap();
    if std::env::var_os(OUT_OF_PROCESS_ENV).is_some_and(|flag| flag == "1") {
        assert!(started.is_some(), "the flag started nothing");
        return;
    }
    assert!(started.is_none(), "an engine process started unasked");
    let flagged = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "out_of_process::only_the_flag_starts_an_engine_process",
        ])
        .env(OUT_OF_PROCESS_ENV, "1")
        .env(ENGINE_BIN_ENV, missing_engine())
        .output()
        .unwrap();
    assert!(flagged.status.success(), "{flagged:?}");
}

#[test]
fn an_engine_that_never_starts_ends_stopped_and_refuses_new_pages() {
    let mut engine =
        OutOfProcessEngine::start(EngineLaunch::new(missing_engine()), config()).unwrap();
    let tab = engine.open_tab("https://ardia.dev/").unwrap();
    let mut events = Vec::new();
    assert!(
        wait_until(|| engine.poll(&mut events) == EngineLink::Stopped),
        "the bridge never noticed that its engine can't start"
    );
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(engine.latest_surface_frame(tab), None);
    assert!(matches!(
        engine.open_tab("https://ardia.dev/"),
        Err(EngineError::NotLoaded(_))
    ));
    assert_eq!(engine.tab_command(tab, TabCommand::Close), Ok(()));
    assert_eq!(
        engine.tab_command(tab, TabCommand::Close),
        Err(EngineError::UnknownTab(tab))
    );
}
