use std::io;
use std::sync::Weak;
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};
use std::thread;

use super::plan::EngineLease;
use crate::teardown::{KillTree, Teardown, TeardownError};
use crate::{EngineClient, EngineHost, EngineProcess};

pub(super) type Report = (EngineLease, Result<(), TeardownError>);

pub(super) type PoolLink = (Sender<Report>, Weak<()>);

pub(super) struct LiveEngine {
    pub(super) lease: EngineLease,
    pub(super) client: EngineClient,
    _stops_when_dropped: SyncSender<EngineHost>,
}

pub(super) fn start(
    lease: EngineLease,
    pool: PoolLink,
    start_host: impl FnOnce() -> io::Result<(EngineHost, EngineClient)>,
) -> io::Result<LiveEngine> {
    let (keeper, hosts) = sync_channel(1);
    thread::Builder::new()
        .name(format!("ardia-engine-keeper-{}", lease.serial))
        .spawn(move || keep(lease, hosts, pool))?;
    let (host, client) = start_host()?;
    let handed_over = keeper.try_send(host);
    handed_over.map_err(|_| io::Error::other("the engine keeper stopped too early"))?;
    Ok(LiveEngine {
        lease,
        client,
        _stops_when_dropped: keeper,
    })
}

fn keep(lease: EngineLease, hosts: Receiver<EngineHost>, pool: PoolLink) {
    let mut teardown = Teardown::default();
    if let Ok(host) = hosts.recv() {
        while hosts.recv().is_ok() {}
        teardown = host.shutdown();
    }
    let kill = Box::new(EngineProcess::kill_tree_within);
    report(lease, teardown, &pool, kill);
}

pub(super) fn report(lease: EngineLease, teardown: Teardown, pool: &PoolLink, kill: KillTree) {
    let (reports, open) = pool;
    let outcome = teardown.outcome();
    let _ignored_once_the_pool_is_gone = reports.send((lease, outcome));
    let pool_is_open = || open.strong_count() > 0;
    if outcome.is_err() && teardown.wait_until_gone(kill, pool_is_open).is_ok() {
        let _ignored_once_the_pool_is_gone = reports.send((lease, Ok(())));
    }
}
