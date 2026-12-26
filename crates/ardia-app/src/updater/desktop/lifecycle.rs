use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};
use std::time::Instant;

use ardia_ui::host::UpdateChannel;
use ardia_update_core::Version;
use parking_lot::Mutex;

use crate::desktop_update_worker::{UpdateWorker, WorkerActivity};
use crate::net::Transport;
use crate::windows_updates::Failure;

type Answer<O> = Option<Result<Checked<O>, Failure>>;
type Reading<O> = Weak<mpsc::Sender<Answer<O>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked<O> {
    UpToDate { newer_than_latest: bool },
    Missing,
    OtherFeed,
    Offer(O),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Session<O, R> {
    UpToDate { newer_than_latest: bool },
    Found(O),
    Ready(R),
    Failed(Failure),
}

pub trait UpdateInstaller: Clone + Send + Sync + 'static {
    type Install: Clone + Send + 'static;
    type Offer: Clone + Send + 'static;
    type Ready: Clone + Send + 'static;

    const THREAD: &'static str;
    const START_FAILURE: &'static str;

    fn feed_url(&self, channel: UpdateChannel) -> String;

    fn install(&self) -> Self::Install;

    fn check(
        &self,
        transport: &dyn Transport,
        install: &Self::Install,
        channel: UpdateChannel,
    ) -> Result<Checked<Self::Offer>, Failure>;

    fn package_bytes(offer: &Self::Offer) -> Option<u64>;

    fn stage(
        &self,
        transport: &dyn Transport,
        offer: &Self::Offer,
        downloads: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Self::Ready, Failure>;

    fn version(offer: &Self::Offer) -> &str;

    fn staged_offer(ready: &Self::Ready) -> &Self::Offer;

    fn replaces(offered: &Self::Offer, staged: &Self::Offer) -> bool {
        let version = |offer| Version::parse(Self::version(offer)).ok();
        version(offered) >= version(staged)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProgressMeter {
    total: u64,
    reported: u64,
}

impl ProgressMeter {
    pub(crate) fn start(total: u64) -> Self {
        Self { total, reported: 0 }
    }

    pub(crate) fn advance(&mut self, received: u64) -> Option<(u64, u64)> {
        let received = received.min(self.total);
        if received < self.reported {
            return None;
        }
        self.reported = received;
        Some((received, self.total))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    Report,
    Stage(u64),
}

pub(crate) fn plan(fetch_package: bool, package_bytes: Option<u64>) -> Plan {
    match package_bytes {
        Some(total) if fetch_package => Plan::Stage(total),
        _ => Plan::Report,
    }
}

pub(crate) fn run_session<A: UpdateInstaller>(
    installer: &A,
    transport: &dyn Transport,
    checked: Result<Checked<A::Offer>, Failure>,
    staged: Option<&A::Ready>,
    downloads: &Path,
    fetch_package: bool,
    progress: &mut dyn FnMut(&A::Offer, u64, u64),
) -> Session<A::Offer, A::Ready> {
    let offer = match checked {
        Err(failure) => return Session::Failed(failure),
        Ok(Checked::UpToDate { newer_than_latest }) => {
            return Session::UpToDate { newer_than_latest };
        }
        Ok(Checked::Missing) if staged.is_some() => return Session::Failed(Failure::Status(404)),
        Ok(Checked::Missing | Checked::OtherFeed) => {
            return staged.map_or(
                Session::UpToDate {
                    newer_than_latest: false,
                },
                |staged| Session::Found(A::staged_offer(staged).clone()),
            );
        }
        Ok(Checked::Offer(offer)) => offer,
    };
    let Plan::Stage(total) = plan(fetch_package, A::package_bytes(&offer)) else {
        return Session::Found(offer);
    };
    let staged = staged.map(A::staged_offer);
    if staged.is_some_and(|staged| !A::replaces(&offer, staged)) {
        return Session::Found(offer);
    }
    let mut meter = ProgressMeter::start(total);
    if staged.map(A::version) != Some(A::version(&offer)) {
        progress(&offer, 0, total);
    }
    let staged = installer.stage(transport, &offer, downloads, &mut |received, _| {
        if let Some((received, total)) = meter.advance(received) {
            progress(&offer, received, total);
        }
    });
    match staged {
        Ok(ready) => Session::Ready(ready),
        Err(failure) => Session::Failed(failure),
    }
}

pub(crate) fn settle_staged<O, R: Clone>(
    slot: &mut Option<(UpdateChannel, R)>,
    channel: UpdateChannel,
    session: &Session<O, R>,
) {
    match session {
        Session::Ready(ready) => *slot = Some((channel, ready.clone())),
        Session::UpToDate { .. } => drop(slot.take_if(|(from, _)| *from == channel)),
        Session::Found(_) | Session::Failed(_) => {}
    }
}

pub(crate) fn staged_for<R: Clone>(
    slot: &Option<(UpdateChannel, R)>,
    channel: UpdateChannel,
) -> Option<R> {
    slot.as_ref()
        .filter(|(from, _)| *from == channel)
        .map(|(_, ready)| ready.clone())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Gate {
    pub(crate) active: WorkerActivity,
    pub(crate) session: u64,
}

impl Gate {
    pub(crate) fn admit_check(&mut self) -> Option<u64> {
        if self.active != WorkerActivity::Idle {
            return None;
        }
        self.active = WorkerActivity::Checking;
        self.session = self.session.wrapping_add(1);
        Some(self.session)
    }

    pub(crate) fn unspawned_check(&mut self, session: u64) {
        if self.checking(session) {
            self.active = WorkerActivity::Idle;
            self.session = session.wrapping_sub(1);
        }
    }

    pub(crate) fn settle_check(&mut self, session: u64) -> bool {
        let settles = self.checking(session);
        if settles {
            self.active = WorkerActivity::Idle;
        }
        settles
    }

    pub(crate) fn checking_session(&self) -> Option<u64> {
        (self.active == WorkerActivity::Checking).then_some(self.session)
    }

    fn checking(&self, session: u64) -> bool {
        self.active == WorkerActivity::Checking && self.session == session
    }
}

pub struct DesktopBackend<A: UpdateInstaller> {
    pub(crate) installer: A,
    downloads: PathBuf,
    transport: Arc<dyn Transport>,
    pub(crate) worker: UpdateWorker<A::Ready>,
    reading: Arc<Mutex<Reading<A::Offer>>>,
}

impl<A: UpdateInstaller> Clone for DesktopBackend<A> {
    fn clone(&self) -> Self {
        Self {
            installer: self.installer.clone(),
            downloads: self.downloads.clone(),
            transport: self.transport.clone(),
            worker: self.worker.clone(),
            reading: self.reading.clone(),
        }
    }
}

pub trait SessionBackend: Clone + Send + 'static {
    type Install: Clone + Send + 'static;
    type Offer: Clone + Send + 'static;
    type Ready: Clone + Send + 'static;

    fn busy(&self) -> bool;

    fn undelivered(&self) -> bool;

    fn active_session(&self) -> Option<u64>;

    fn current_session(&self) -> u64;

    fn ready(&self, channel: UpdateChannel) -> Option<Self::Ready>;

    fn feed_url(&self, channel: UpdateChannel) -> String;

    fn offer_version(offer: &Self::Offer) -> &str;

    fn ready_offer(ready: &Self::Ready) -> &Self::Offer;

    fn join_click(&self, read_until: Option<Instant>) -> Option<u64>;

    fn delivers(&self, session: u64) -> bool;

    fn loses(&self, session: u64);

    fn lost(&self) -> bool;

    fn begin_with_progress(
        &self,
        channel: UpdateChannel,
        fetch_package: bool,
        progress: impl FnMut(&Self::Offer, u64, u64) + Send + 'static,
        finish: impl FnOnce(u64, Self::Install, Session<Self::Offer, Self::Ready>) + Send + 'static,
    ) -> Option<u64>;

    fn begin(
        &self,
        channel: UpdateChannel,
        fetch_package: bool,
        finish: impl FnOnce(Self::Install, Session<Self::Offer, Self::Ready>) + Send + 'static,
    ) -> bool {
        let done = move |_, install, session| finish(install, session);
        self.begin_with_progress(channel, fetch_package, |_, _, _| {}, done)
            .is_some()
    }
}

impl<A: UpdateInstaller> DesktopBackend<A> {
    pub(crate) fn with_installer(
        installer: A,
        downloads: PathBuf,
        transport: Arc<dyn Transport>,
    ) -> Self {
        Self {
            installer,
            downloads,
            transport,
            worker: UpdateWorker::default(),
            reading: Arc::default(),
        }
    }

    fn read_feed(
        &self,
        install: &A::Install,
        channel: UpdateChannel,
    ) -> Result<Checked<A::Offer>, Failure> {
        let (answer, answers) = mpsc::channel();
        let answer = Arc::new(answer);
        *self.reading.lock() = Arc::downgrade(&answer);
        let (me, install) = (self.clone(), install.clone());
        crate::counted::utility_under(A::THREAD, crate::counted::token(), move || {
            let checked = me.installer.check(&*me.transport, &install, channel);
            answer.send(Some(checked)).ok();
        })
        .map_err(|problem| Failure::Unreachable(problem.to_string()))?;
        loop {
            let answered = match self.worker.read_until() {
                Some(at) => answers.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => answers.recv().map_err(Into::into),
            };
            match answered {
                Ok(Some(checked)) => return checked,
                Ok(None) => {}
                Err(_) => return Err(Failure::Unreachable("no answer in time".to_owned())),
            }
        }
    }

    pub fn forget_ready_where(
        &self,
        channel: UpdateChannel,
        staged: impl FnOnce(&A::Offer) -> bool,
    ) {
        self.worker
            .forget_ready(|from, ready| from == channel && staged(A::staged_offer(ready)));
    }
}

impl<A: UpdateInstaller> SessionBackend for DesktopBackend<A> {
    type Install = A::Install;
    type Offer = A::Offer;
    type Ready = A::Ready;

    fn busy(&self) -> bool {
        self.worker.busy()
    }

    fn undelivered(&self) -> bool {
        self.worker.undelivered()
    }

    fn active_session(&self) -> Option<u64> {
        self.worker.active_session()
    }

    fn current_session(&self) -> u64 {
        self.worker.current_session()
    }

    fn ready(&self, channel: UpdateChannel) -> Option<A::Ready> {
        self.worker.ready(channel)
    }

    fn feed_url(&self, channel: UpdateChannel) -> String {
        self.installer.feed_url(channel)
    }

    fn offer_version(offer: &A::Offer) -> &str {
        A::version(offer)
    }

    fn ready_offer(ready: &A::Ready) -> &A::Offer {
        A::staged_offer(ready)
    }

    fn join_click(&self, read_until: Option<Instant>) -> Option<u64> {
        let session = self.worker.join(read_until)?;
        if let Some(answer) = self.reading.lock().upgrade() {
            answer.send(None).ok();
        }
        Some(session)
    }

    fn delivers(&self, session: u64) -> bool {
        self.worker.delivers(session)
    }

    fn loses(&self, session: u64) {
        self.worker.loses(session);
    }

    fn lost(&self) -> bool {
        self.worker.lost()
    }

    fn begin_with_progress(
        &self,
        channel: UpdateChannel,
        fetch_package: bool,
        mut progress: impl FnMut(&A::Offer, u64, u64) + Send + 'static,
        finish: impl FnOnce(u64, A::Install, Session<A::Offer, A::Ready>) + Send + 'static,
    ) -> Option<u64> {
        let me = self.clone();
        let mut read = None;
        self.worker.begin(
            A::THREAD,
            A::START_FAILURE,
            fetch_package,
            move |fetch| {
                let (install, checked) = read.get_or_insert_with(|| {
                    let install = me.installer.install();
                    let checked = me.read_feed(&install, channel);
                    (install, checked)
                });
                let session = run_session(
                    &me.installer,
                    &*me.transport,
                    checked.clone(),
                    me.worker.ready(channel).as_ref(),
                    &me.downloads,
                    fetch,
                    &mut progress,
                );
                (install.clone(), session)
            },
            move |(_, session), slot| settle_staged(slot, channel, session),
            move |id, (install, session)| finish(id, install, session),
        )
    }
}

#[cfg(any(test, kani))]
fn session_of(pick: u8, offer: u8, ready: u8) -> Session<u8, u8> {
    match pick % 4 {
        0 => Session::UpToDate {
            newer_than_latest: offer.is_multiple_of(2),
        },
        1 => Session::Found(offer),
        2 => Session::Ready(ready),
        _ => Session::Failed(Failure::Checksum),
    }
}

#[cfg(any(test, kani))]
fn channel_of(pick: bool) -> UpdateChannel {
    if pick {
        UpdateChannel::Nightly
    } else {
        UpdateChannel::Stable
    }
}

#[cfg(any(test, kani))]
fn check_staged_step(before: Option<(bool, u8)>, channel: bool, pick: u8, offer: u8, ready: u8) {
    let before = before.map(|(from, staged)| (channel_of(from), staged));
    let mut slot = before;
    let session = session_of(pick, offer, ready);
    let channel = channel_of(channel);
    settle_staged(&mut slot, channel, &session);
    for asked in [UpdateChannel::Stable, UpdateChannel::Nightly] {
        if let Some(seen) = staged_for(&slot, asked) {
            assert!(slot == Some((asked, seen)));
        }
    }
    match session {
        Session::Ready(staged) => assert!(slot == Some((channel, staged))),
        Session::UpToDate { .. } => assert!(slot == before.filter(|(from, _)| *from != channel)),
        _ => assert!(slot == before),
    }
}

#[cfg(any(test, kani))]
fn check_progress(total: u64, reports: [u64; 4]) {
    let mut meter = ProgressMeter::start(total);
    let mut last = 0;
    for received in reports {
        if let Some((shown, of)) = meter.advance(received) {
            assert!(of == total);
            assert!(shown >= last);
            assert!(shown <= total);
            last = shown;
        }
    }
}

#[cfg(any(test, kani))]
fn check_gate(events: [u8; 6]) {
    let mut gate = Gate::default();
    let mut admitted: Option<u64> = None;
    let mut settled_sessions = 0u64;
    for event in events {
        let before = gate;
        match event % 4 {
            0 => {
                let started = gate.admit_check();
                if before.active == WorkerActivity::Idle {
                    assert!(started == Some(before.session.wrapping_add(1)));
                    assert!(gate.checking_session() == started);
                    admitted = started;
                } else {
                    assert!(started.is_none() && gate == before);
                }
            }
            1 => {
                if let Some(session) = admitted.take() {
                    gate.unspawned_check(session);
                    assert!(gate.active == WorkerActivity::Idle);
                    assert!(gate.session == session.wrapping_sub(1));
                }
            }
            2 => {
                if let Some(session) = admitted.take() {
                    assert!(gate.settle_check(session));
                    assert!(gate.active == WorkerActivity::Idle && gate.session == session);
                    settled_sessions += 1;
                }
            }
            _ => {
                assert!(!gate.settle_check(gate.session.wrapping_sub(1)));
                assert!(gate == before);
            }
        }
        assert!(admitted.is_some() == (gate.active == WorkerActivity::Checking));
    }
    if let Some(session) = admitted {
        assert!(gate.settle_check(session));
    }
    assert!(gate.active == WorkerActivity::Idle);
    assert!(settled_sessions <= gate.session);
}

#[cfg(any(test, kani))]
fn check_plan(fetch_package: bool, package_bytes: Option<u64>) {
    match plan(fetch_package, package_bytes) {
        Plan::Stage(total) => assert!(fetch_package && package_bytes == Some(total)),
        Plan::Report => assert!(!fetch_package || package_bytes.is_none()),
    }
}

#[cfg(kani)]
#[kani::proof]
fn a_session_never_hands_one_channels_staged_update_to_another() {
    let before: Option<(bool, u8)> = kani::any();
    check_staged_step(before, kani::any(), kani::any(), kani::any(), kani::any());
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(5)]
fn progress_within_an_attempt_never_goes_backwards_or_past_the_total() {
    check_progress(kani::any(), kani::any());
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(7)]
fn every_admitted_check_ends_idle_and_spawn_failure_restores_the_session() {
    check_gate(kani::any());
}

#[cfg(kani)]
#[kani::proof]
fn only_a_requested_download_with_a_known_package_is_staged() {
    check_plan(kani::any(), kani::any());
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
