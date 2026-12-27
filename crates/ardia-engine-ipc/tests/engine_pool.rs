#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ardia_engine_ipc::{
    Command, EngineClient, EngineEpoch, EngineEvent, EngineLease, EnginePool, HostConfig,
    PoolConfig, PoolEvent, ProfileId, ProfileKey, SupervisorConfig,
};

const PID_FILE: &str = "ARDIA_ENGINE_POOL_TEST_PID_FILE";
const PATIENT_MS: u64 = 60_000;
const SETTLE: Duration = Duration::from_millis(5);
const DEADLINE: Duration = Duration::from_secs(30);
const WORK: ProfileId = ProfileId(1);
const HOME: ProfileId = ProfileId(2);
const WORK_KEY: ProfileKey = ProfileKey::Regular(WORK);
const HOME_KEY: ProfileKey = ProfileKey::Regular(HOME);

#[test]
fn reference_engine_child() {
    if let Some(path) = std::env::var_os(PID_FILE) {
        assert!(std::fs::write(path, format!("{}\n", std::process::id())).is_ok());
    }
    common::serve_when_launched_as_the_engine();
}

struct Rig {
    pool: EnginePool,
    folder: PathBuf,
    events: Vec<(EngineLease, PoolEvent)>,
}

impl Rig {
    fn new(name: &str, idle_evict_after_ms: u64) -> Self {
        let folder = std::env::temp_dir().join(format!("ardia-{name}-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&folder).is_ok());
        let config = PoolConfig {
            max_live_engines: 4,
            idle_evict_after_ms: Some(idle_evict_after_ms),
        };
        let host = HostConfig {
            supervisor: SupervisorConfig {
                hang_timeout_ms: PATIENT_MS,
                startup_timeout_ms: PATIENT_MS,
                shutdown_grace_ms: PATIENT_MS,
                ..SupervisorConfig::default()
            },
            ..HostConfig::default()
        };
        let pid_files = folder.clone();
        let pool = EnginePool::new(config, host, move |key| {
            let mut launch = common::engine_launch();
            let path = pid_files.join(format!("{key:?}"));
            launch.envs.push((PID_FILE.into(), path.into()));
            launch
        });
        Self {
            pool,
            folder,
            events: Vec::new(),
        }
    }

    fn pid(&self, key: ProfileKey) -> Option<libc::pid_t> {
        let text = std::fs::read_to_string(self.folder.join(format!("{key:?}"))).ok()?;
        text.strip_suffix('\n')?.parse().ok()
    }

    fn wait_until(&mut self, now_ms: u64, done: impl Fn(&Self) -> bool) -> bool {
        let begin = Instant::now();
        while begin.elapsed() < DEADLINE {
            self.pool.pump(now_ms, &mut self.events, 64);
            if done(self) {
                return true;
            }
            std::thread::sleep(SETTLE);
        }
        false
    }

    fn started(&mut self, key: ProfileKey) -> libc::pid_t {
        if let ProfileKey::Regular(profile) = key {
            self.pool.set_in_use(0, profile, true);
        }
        assert!(self.pool.demand(0, key));
        assert!(self.wait_until(0, |rig| rig.pid(key).is_some()));
        self.pid(key).unwrap_or_default()
    }

    fn leases(&self, key: ProfileKey) -> Vec<EngineLease> {
        self.events
            .iter()
            .filter(|(lease, event)| lease.key == key && *event == PoolEvent::Started)
            .map(|(lease, _)| *lease)
            .collect()
    }

    fn client(&mut self, key: ProfileKey) -> Option<&mut EngineClient> {
        let lease = *self.leases(key).last()?;
        self.pool.client(lease)
    }

    fn lost(&self, key: ProfileKey) -> bool {
        self.events.iter().any(|(lease, event)| {
            lease.key == key
                && matches!(event, PoolEvent::Engine(stamped)
                    if matches!(stamped.value, EngineEvent::Lost { .. }))
        })
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.pool.shutdown(0);
        let drained = self.wait_until(0, |rig| rig.pool.is_drained());
        let _ = std::fs::remove_dir_all(&self.folder);
        assert!(drained || std::thread::panicking());
    }
}

fn signal(pid: libc::pid_t, signal: libc::c_int) -> bool {
    pid > 0 && unsafe { libc::kill(pid, signal) } == 0
}

fn exists(pid: libc::pid_t) -> bool {
    signal(pid, 0)
}

#[test]
fn a_crash_in_one_profile_leaves_every_other_engine_running() {
    let mut rig = Rig::new("pool-crash", PATIENT_MS);
    rig.pool.set_in_use(0, WORK, true);
    rig.pool.pump(0, &mut rig.events, 64);
    assert!(rig.events.is_empty());
    assert!(rig.client(WORK_KEY).is_none());

    let session = ProfileKey::Private(rig.pool.open_private_session());
    let work = rig.started(WORK_KEY);
    let home = rig.started(HOME_KEY);
    let private = rig.started(session);
    assert!(work != home && home != private && work != private);

    assert!(signal(work, libc::SIGKILL));
    assert!(rig.wait_until(0, |rig| rig.lost(WORK_KEY)));
    assert!(rig.wait_until(0, |rig| rig.pid(WORK_KEY).is_some_and(|pid| pid != work)));

    let navigate = Command::Navigate {
        tab: 7,
        url: "https://ardia.dev/".into(),
    };
    let sent = rig
        .client(HOME_KEY)
        .map(|client| client.submit_command(navigate).is_ok());
    assert_eq!(sent, Some(true));
    assert!(
        rig.wait_until(0, |rig| rig.events.iter().any(|(lease, event)| {
            lease.key == HOME_KEY
                && matches!(event, PoolEvent::Engine(stamped)
                if stamped.epoch == EngineEpoch(1)
                    && matches!(stamped.value, EngineEvent::NavigationCommitted { tab: 7, .. }))
        }))
    );
    assert!(!rig.lost(HOME_KEY) && !rig.lost(session));
    assert_eq!(rig.pid(HOME_KEY), Some(home));
    assert_eq!(rig.pid(session), Some(private));
    assert!(exists(home) && exists(private));
}

#[test]
fn a_closed_session_and_an_idle_profile_give_their_processes_back() {
    let mut rig = Rig::new("pool-idle", 1_000);
    let session = rig.pool.open_private_session();
    let private = rig.started(ProfileKey::Private(session));
    let work = rig.started(WORK_KEY);

    rig.pool.close_private_session(0, session);
    assert!(rig.client(ProfileKey::Private(session)).is_none());
    assert!(!rig.pool.demand(0, ProfileKey::Private(session)));
    assert!(rig.wait_until(0, |_| !exists(private)));
    assert!(exists(work));

    rig.pool.set_in_use(0, WORK, false);
    assert!(!rig.pool.demand(0, WORK_KEY));
    rig.pool.pump(999, &mut rig.events, 64);
    assert!(rig.client(WORK_KEY).is_some());
    rig.pool.pump(1_000, &mut rig.events, 64);
    assert!(rig.client(WORK_KEY).is_none());
    assert!(rig.wait_until(1_000, |rig| rig.pool.is_drained()));
    assert!(!exists(work));
    assert!(!rig.pool.demand(1_000, WORK_KEY));
}

#[test]
fn a_frozen_engine_never_blocks_the_caller_or_shares_its_profile() {
    let mut rig = Rig::new("pool-frozen", 0);
    let frozen = rig.started(WORK_KEY);
    assert!(signal(frozen, libc::SIGSTOP));
    rig.pool.set_in_use(0, WORK, false);
    rig.pool.set_in_use(0, WORK, true);
    assert!(rig.pool.demand(0, WORK_KEY));
    rig.pool.pump(0, &mut rig.events, 64);
    assert!(exists(frozen));
    assert!(rig.client(WORK_KEY).is_none());
    assert_eq!(rig.leases(WORK_KEY).len(), 1);

    assert!(signal(frozen, libc::SIGCONT));
    assert!(rig.wait_until(0, |rig| rig.leases(WORK_KEY).len() == 2));
    assert!(!exists(frozen));
    let leases = rig.leases(WORK_KEY);
    let reachable = leases.iter().map(|&lease| rig.pool.client(lease).is_some());
    assert!(reachable.eq([false, true]));
}

#[test]
fn shutdown_drains_every_engine() {
    let mut rig = Rig::new("pool-shutdown", PATIENT_MS);
    let work = rig.started(WORK_KEY);
    let home = rig.started(HOME_KEY);
    rig.pool.shutdown(0);
    assert!(!rig.pool.demand(0, WORK_KEY));
    assert!(rig.wait_until(0, |rig| rig.pool.is_drained()));
    assert!(!exists(work) && !exists(home));
}
