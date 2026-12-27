use std::io;
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};
use std::thread;

use super::plan::EngineLease;
use crate::{EngineClient, EngineHost, EngineLaunch, HostConfig};

pub(super) struct LiveEngine {
    pub(super) lease: EngineLease,
    pub(super) client: EngineClient,
    _stops_when_dropped: SyncSender<EngineHost>,
}

pub(super) fn start(
    lease: EngineLease,
    launch: EngineLaunch,
    config: HostConfig,
    stopped: Sender<EngineLease>,
) -> io::Result<LiveEngine> {
    let (keeper, hosts) = sync_channel(1);
    thread::Builder::new()
        .name(format!("ardia-engine-keeper-{}", lease.serial))
        .spawn(move || keep(lease, hosts, stopped))?;
    let (host, client) = EngineHost::start(launch, config)?;
    let handed_over = keeper.try_send(host);
    handed_over.map_err(|_| io::Error::other("the engine keeper stopped too early"))?;
    Ok(LiveEngine {
        lease,
        client,
        _stops_when_dropped: keeper,
    })
}

fn keep(lease: EngineLease, hosts: Receiver<EngineHost>, stopped: Sender<EngineLease>) {
    if let Ok(host) = hosts.recv() {
        while hosts.recv().is_ok() {}
        host.shutdown();
    }
    let _ignored_once_the_pool_is_gone = stopped.send(lease);
}
