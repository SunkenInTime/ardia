use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use ardia_engine_ipc::{
    Command, EngineClient, EngineEvent, EngineHost, EngineLaunch, HostConfig, SupervisorConfig,
};

const ENGINE: &str = "ARDIA_ENGINE_UNDER_TEST";
const ENGINE_ARGS: &str = "ARDIA_ENGINE_UNDER_TEST_ARGS";
const DEADLINE: Duration = Duration::from_secs(60);
const SETTLE: Duration = Duration::from_millis(5);
const SHUTDOWN_GRACE_MS: u64 = 20_000;

struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        let begin = Instant::now();
        while std::fs::remove_dir_all(&self.0).is_err()
            && self.0.exists()
            && begin.elapsed() < Duration::from_secs(10)
        {
            thread::sleep(SETTLE);
        }
    }
}

fn full_path(folder: &std::path::Path) -> std::io::Result<PathBuf> {
    let full = std::fs::canonicalize(folder)?;
    let plain = full
        .to_str()
        .and_then(|path| path.strip_prefix(r"\\?\"))
        .filter(|path| !path.starts_with(r"UNC\"));
    Ok(plain.map_or(full.clone(), PathBuf::from))
}

fn serve_a_page() -> String {
    let listener = TcpListener::bind("127.0.0.1:0");
    assert!(listener.is_ok(), "{:?}", listener.as_ref().err());
    let Ok(listener) = listener else {
        unreachable!("checked above")
    };
    let port = listener.local_addr().map_or(0, |address| address.port());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
            );
        }
    });
    format!("http://127.0.0.1:{port}/")
}

fn wait_for(
    client: &mut EngineClient,
    events: &mut Vec<EngineEvent>,
    wanted: impl Fn(&EngineEvent) -> bool,
) -> bool {
    let begin = Instant::now();
    let mut polled = Vec::new();
    while begin.elapsed() < DEADLINE {
        client.poll_events(&mut polled, 64);
        events.extend(polled.drain(..).map(|event| event.value));
        if events.iter().any(&wanted) {
            return true;
        }
        thread::sleep(SETTLE);
    }
    false
}

#[test]
fn the_shell_drives_the_built_engine() {
    let Some(program) = std::env::var_os(ENGINE) else {
        println!("skipped: {ENGINE} names no engine");
        return;
    };
    let temp = full_path(&std::env::temp_dir());
    assert!(temp.is_ok(), "{temp:?}");
    let data = temp
        .unwrap_or_default()
        .join(format!("ardia-real-engine-{}", std::process::id()));
    let made = std::fs::create_dir(&data);
    assert!(made.is_ok(), "{made:?}");
    let data = Profile(data);
    let mut profile = std::ffi::OsString::from("--user-data-dir=");
    profile.push(data.0.join("Chromium"));
    let mut launch = EngineLaunch::new(PathBuf::from(program));
    launch.args = vec!["--ardia-out-of-process-engine".into(), profile];
    let extra = std::env::var(ENGINE_ARGS).unwrap_or_default();
    launch
        .args
        .extend(extra.split_whitespace().map(std::ffi::OsString::from));
    launch
        .envs
        .push(("ARDIA_DATA_DIR".into(), data.0.clone().into()));
    launch
        .envs
        .push(("ARDIA_TRACE".into(), "realEngine".into()));

    let started = EngineHost::start(
        launch,
        HostConfig {
            supervisor: SupervisorConfig {
                startup_timeout_ms: 45_000,
                hang_timeout_ms: 60_000,
                shutdown_grace_ms: SHUTDOWN_GRACE_MS,
                max_consecutive_restarts: 0,
                ..SupervisorConfig::default()
            },
            ..HostConfig::default()
        },
    );
    assert!(started.is_ok(), "{:?}", started.as_ref().err());
    let Ok((host, mut client)) = started else {
        unreachable!("checked above")
    };
    let mut events = Vec::new();
    let ready = wait_for(&mut client, &mut events, |event| {
        matches!(event, EngineEvent::Ready | EngineEvent::Lost { .. })
    });
    assert!(
        ready && events.contains(&EngineEvent::Ready),
        "the engine never connected: {events:?}"
    );
    let url = serve_a_page();
    for command in [
        Command::Resize {
            tab: 1,
            width: 800,
            height: 600,
            scale_bits: 1.0f32.to_bits(),
        },
        Command::Navigate {
            tab: 1,
            url: url.clone(),
        },
    ] {
        let sent = client.submit_command(command);
        assert!(sent.is_ok(), "{sent:?}");
    }
    let committed = EngineEvent::NavigationCommitted { tab: 1, url };
    assert!(
        wait_for(&mut client, &mut events, |event| *event == committed),
        "{events:?}"
    );
    let closed = client.submit_command(Command::Close { tab: 1 });
    assert!(closed.is_ok(), "{closed:?}");
    let acknowledged = EngineEvent::CommandAck {
        seq: closed.map_or(0, |seq| seq.0),
    };
    assert!(
        wait_for(&mut client, &mut events, |event| *event == acknowledged),
        "{events:?}"
    );
    assert_eq!(host.total_restarts(), 0);
    let io_threads = host.io_threads();
    let asked = Instant::now();
    host.shutdown();
    assert!(
        asked.elapsed() < Duration::from_millis(SHUTDOWN_GRACE_MS),
        "the engine never quit when asked, so the host killed it"
    );
    let begin = Instant::now();
    while io_threads.live() > 0 && begin.elapsed() < DEADLINE {
        thread::sleep(SETTLE);
    }
    assert_eq!(io_threads.live(), 0);
}
