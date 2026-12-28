use std::collections::BTreeMap;
use std::io::{self, BufWriter, Read};
use std::time::{Duration, Instant};

use ardia_engine::out_of_process::{EngineLink, OutOfProcessEngine};
use ardia_engine::{EngineError, EngineEvent, EngineTabId, TabCommand};
use ardia_engine_ipc::engine::{assigned_epoch, serve_reference_engine};
use ardia_engine_ipc::process::engine_side_channel;
use ardia_engine_ipc::{EngineEpoch, EngineLaunch, HostConfig};

use super::{config, wait_until};

const ROLE: &str = "ARDIA_ENGINE_BRIDGE_TEST_ROLE";
const DEAF: &str = "deaf";
const SERVING: &str = "serving";
const CRASH_URL: &str = "https://ardia.dev/crash-the-first-engine";

struct CrashesOnce<R> {
    reader: R,
    epoch: EngineEpoch,
    seen: Vec<u8>,
}

impl<R: Read> Read for CrashesOnce<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.reader.read(buffer)?;
        if self.epoch == EngineEpoch(1) {
            self.seen.extend_from_slice(&buffer[..read]);
            let crash = CRASH_URL.as_bytes();
            if self.seen.windows(crash.len()).any(|bytes| bytes == crash) {
                std::process::exit(3);
            }
        }
        Ok(read)
    }
}

#[test]
fn engine_child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    if role == DEAF {
        std::thread::sleep(Duration::from_secs(60));
        std::process::exit(4);
    }
    let epoch = assigned_epoch().unwrap();
    let channel = engine_side_channel().unwrap();
    let reader = CrashesOnce {
        reader: channel.reader,
        epoch,
        seen: Vec::new(),
    };
    let served = serve_reference_engine(epoch, reader, BufWriter::new(channel.writer));
    std::process::exit(i32::from(served.is_err()));
}

fn start(role: &str, config: HostConfig) -> OutOfProcessEngine {
    let mut launch = EngineLaunch::new(std::env::current_exe().unwrap());
    launch.args = [
        "--exact",
        "out_of_process::live::engine_child",
        "--nocapture",
        "--test-threads=1",
        "--quiet",
    ]
    .map(Into::into)
    .to_vec();
    launch.envs.push((ROLE.into(), role.into()));
    OutOfProcessEngine::start(launch, config).unwrap()
}

fn load(url: &str) -> TabCommand {
    TabCommand::LoadUrl {
        url: url.to_owned(),
        user_initiated: true,
    }
}

fn surface(engine: &OutOfProcessEngine, tab: EngineTabId) -> Option<(EngineEpoch, (u32, u32))> {
    engine
        .latest_surface_frame(tab)
        .map(|frame| (frame.epoch, frame.handle.size()))
}

fn shown(events: &[EngineEvent]) -> BTreeMap<EngineTabId, String> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::UrlChanged { tab, url } => Some((*tab, url.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tab_boots_navigates_resizes_and_stays_closed() {
    let mut engine = start(SERVING, config());
    let tab = engine.open_tab("https://ardia.dev/").unwrap();
    engine.resize(tab, 1280, 800, 2.0).unwrap();
    let mut events = Vec::new();
    assert!(wait_until(|| {
        engine.poll(&mut events) == EngineLink::Connected
            && shown(&events).contains_key(&tab)
            && surface(&engine, tab) == Some((EngineEpoch(1), (1280, 800)))
    }));

    engine
        .tab_command(tab, load("https://ardia.dev/docs"))
        .unwrap();
    engine.resize(tab, 640, 480, 1.0).unwrap();
    assert!(wait_until(|| {
        engine.poll(&mut events);
        shown(&events)
            .get(&tab)
            .is_some_and(|url| url.ends_with("/docs"))
            && surface(&engine, tab) == Some((EngineEpoch(1), (640, 480)))
    }));
    assert!(engine.resize(tab, 640, 480, f32::NAN).is_err());
    assert_eq!(
        engine.tab_command(tab, TabCommand::GoBack),
        Err(EngineError::Unsupported("goBack"))
    );

    engine.resize(tab, 320, 240, 1.0).unwrap();
    engine.tab_command(tab, TabCommand::Close).unwrap();
    assert_eq!(surface(&engine, tab), None);
    let next = engine.open_tab("https://ardia.dev/next").unwrap();
    assert_ne!(next, tab, "a closed tab's id came back");
    assert!(wait_until(|| {
        engine.poll(&mut events);
        assert_eq!(surface(&engine, tab), None, "a closed tab drew again");
        shown(&events).contains_key(&next)
    }));
    assert_eq!(
        engine.tab_command(tab, load("https://ardia.dev/")),
        Err(EngineError::UnknownTab(tab))
    );
}

#[test]
fn a_queue_with_room_for_one_command_still_ends_on_every_tabs_newest_page() {
    let mut engine = start(
        SERVING,
        HostConfig {
            command_capacity: 1,
            writer_capacity: 1,
            ..config()
        },
    );
    let mut events = Vec::new();
    assert!(wait_until(
        || engine.poll(&mut events) == EngineLink::Connected
    ));
    let tabs: Vec<_> = (0..8)
        .map(|_| engine.open_tab("https://ardia.dev/first").unwrap())
        .collect();
    for step in 1..=50 {
        for tab in &tabs {
            engine
                .tab_command(*tab, load(&format!("https://ardia.dev/{tab}/{step}")))
                .unwrap();
            engine.resize(*tab, 100 + step, 100, 1.0).unwrap();
        }
    }
    let wanted: BTreeMap<_, _> = tabs
        .iter()
        .map(|tab| (*tab, format!("https://ardia.dev/{tab}/50")))
        .collect();
    assert!(
        wait_until(|| {
            engine.poll(&mut events);
            shown(&events) == wanted
                && tabs
                    .iter()
                    .all(|tab| surface(&engine, *tab) == Some((EngineEpoch(1), (150, 100))))
        }),
        "a page refused by a full queue was never sent again: {:?}",
        shown(&events)
    );
}

#[test]
fn a_crash_brings_every_open_tab_back_in_the_next_engine() {
    let mut engine = start(SERVING, config());
    let kept = engine.open_tab("https://ardia.dev/kept").unwrap();
    let closed = engine.open_tab("https://ardia.dev/closed").unwrap();
    engine.resize(kept, 800, 600, 2.0).unwrap();
    let mut events = Vec::new();
    assert!(wait_until(|| {
        engine.poll(&mut events);
        shown(&events).len() == 2 && surface(&engine, kept) == Some((EngineEpoch(1), (800, 600)))
    }));

    engine.tab_command(closed, TabCommand::CloseNow).unwrap();
    let crashing = engine.open_tab(CRASH_URL).unwrap();
    let queued = engine.open_tab("https://ardia.dev/queued").unwrap();
    events.clear();
    assert!(
        wait_until(|| {
            engine.poll(&mut events);
            shown(&events).len() == 3
                && surface(&engine, kept) == Some((EngineEpoch(2), (800, 600)))
        }),
        "the replacement engine never got the open tabs back: {events:?}"
    );
    assert_eq!(
        shown(&events),
        BTreeMap::from([
            (kept, "https://ardia.dev/kept".to_owned()),
            (crashing, CRASH_URL.to_owned()),
            (queued, "https://ardia.dev/queued".to_owned()),
        ])
    );
    let last = engine.open_tab("https://ardia.dev/last").unwrap();
    assert!(wait_until(|| {
        engine.poll(&mut events);
        shown(&events).contains_key(&last)
    }));
    assert_eq!(events.len(), 4, "a tab loaded twice: {events:?}");
    assert_eq!(surface(&engine, closed), None);
}

#[test]
fn stopping_an_engine_that_never_answers_does_not_hold_the_caller() {
    let config = config();
    let grace = Duration::from_millis(config.supervisor.shutdown_grace_ms);
    let mut engine = start(DEAF, config);
    assert!(wait_until(
        || engine.poll(&mut Vec::new()) == EngineLink::Connected
    ));
    let asked = Instant::now();
    let teardown = engine.stop();
    let held = asked.elapsed();
    assert!(held < grace / 2, "stop held its caller for {held:?}");
    assert_eq!(teardown.join().unwrap(), Ok(()));
}
