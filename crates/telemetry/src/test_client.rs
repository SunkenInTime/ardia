use std::sync::Arc;

use parking_lot::{Mutex, MutexGuard};
use serde_json::{Map, json};

static SERIAL: Mutex<()> = Mutex::new(());
const PERIOD: &str = "app-test-period";

thread_local! {
    static COUNTING_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn quiet_unless_counting() -> Option<crate::counts::CountingNothing> {
    (!COUNTING_HERE.with(std::cell::Cell::get)).then(crate::counts::counting_nothing)
}

pub struct Started {
    pub client: Arc<crate::Client>,
    _dir: tempfile::TempDir,
    _serial: Option<MutexGuard<'static, ()>>,
    _scope: Option<crate::scope::Entered>,
}

impl Started {
    pub fn folder(&self) -> &std::path::Path {
        self._dir.path()
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        crate::client::stop();
        COUNTING_HERE.with(|here| here.set(false));
    }
}

#[must_use = "sharing ends when this is dropped"]
pub struct SharingOnly {
    _scope: crate::scope::Entered,
    _serial: MutexGuard<'static, ()>,
}

impl Drop for SharingOnly {
    fn drop(&mut self) {
        COUNTING_HERE.with(|here| here.set(false));
    }
}

pub fn share_without_a_client() -> SharingOnly {
    let scope = crate::scope::isolated();
    let serial = serial();
    crate::counts::drop_counts();
    COUNTING_HERE.with(|here| here.set(true));
    if crate::scope::here(|scope| crate::consent::publish_period_in(scope, true, Some(PERIOD))) {
        crate::consent::notify_period_change();
    }
    let _ = crate::counts::take(crate::consent_now().as_ref());
    SharingOnly {
        _scope: scope,
        _serial: serial,
    }
}

pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock()
}

pub fn start_isolated(sharing: bool) -> Started {
    start(sharing)
}

pub fn start(sharing: bool) -> Started {
    let scope = crate::scope::isolated();
    let mut started = start_shared(sharing);
    started._scope = Some(scope);
    started
}

pub fn start_shared(sharing: bool) -> Started {
    let serial = serial();
    crate::counts::drop_counts();
    let mut started = start_here(sharing);
    started._serial = Some(serial);
    started
}

pub fn start_beside(sharing: bool) -> Started {
    let scope = crate::scope::isolated();
    let mut started = start_here(sharing);
    started._scope = Some(scope);
    started
}

fn start_here(sharing: bool) -> Started {
    COUNTING_HERE.with(|here| here.set(true));
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
            dir.path().join("telemetry.json"),
            json!({"version": 2, "sharing": sharing, "installId": "11111111-2222-4333-8444-555555555555", "decidedAt": 1, "askDoneAt": 1, "epoch": PERIOD}).to_string(),
        )
        .expect("doc");
    let (client, _) = crate::client::start(crate::Config {
        data_dir: dir.path().to_path_buf(),
        info: crate::AppInfo {
            isolated: true,
            ..crate::AppInfo::default()
        },
        url: None,
        poster: None,
        continuing: true,
        launch_props: Map::new(),
    });
    let _ = crate::counts::take(crate::consent_now().as_ref());
    Started {
        client,
        _dir: dir,
        _serial: None,
        _scope: None,
    }
}
