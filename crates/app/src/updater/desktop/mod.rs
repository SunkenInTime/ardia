#[path = "../../updater_progress/desktop.rs"]
pub(crate) mod progress;

use std::cell::RefCell;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;
use ui::host::{PendingUpdate, UpdateChannel};

pub(crate) use self::progress::later_on;
use self::progress::{
    DesktopLabels, desktop_progress_reporter, note_desktop_failed, note_desktop_ready,
    note_desktop_up_to_date,
};
use crate::coordinator::AppCoordinator;
use crate::net::Transport;
use crate::updater::lifecycle::{Session, SessionBackend};
use crate::updater::{
    self, SwitchEvent, current_channel, display_version, note_later, notify_updates, set_pending,
    settle_now,
};
use crate::windows_updates::{Flushed, Prefs, TellsClickFailure};

pub(super) const AUTOMATIC_CHECKS_KEY: &str = "SUEnableAutomaticChecks";
pub(super) const AUTOMATIC_DOWNLOADS_KEY: &str = "SUAutomaticallyUpdate";
const LAST_CHECK_MS_KEY: &str = "ACUpdateLastCheckMs";
const DOWNLOADS_FOLDER: &str = "Updates";
const PREFS_FILE: &str = "update-settings.json";
const CLICK_READ_LIMIT: Duration = Duration::from_secs(5);

pub(crate) type OfferOf<D> = <<D as DesktopUpdateDriver>::Backend as SessionBackend>::Offer;
pub(crate) type ReadyOf<D> = <<D as DesktopUpdateDriver>::Backend as SessionBackend>::Ready;
pub(crate) type InstallOf<D> = <<D as DesktopUpdateDriver>::Backend as SessionBackend>::Install;

pub(crate) trait DesktopUpdateDriver: 'static {
    type Backend: SessionBackend + TellsClickFailure;

    const AUTOMATIC_DOWNLOADS_PREF: &'static str;
    const LABELS: DesktopLabels;

    fn available() -> bool;

    fn start_backend(downloads: PathBuf, transport: Arc<dyn Transport>) -> Option<Self::Backend>;

    fn info_string(key: &str, peek: bool) -> Option<String>;

    fn on_held_update_dropped() {}

    fn note_update_at_quit(_build: u64) {}

    fn after_launch(_coordinator: &AppCoordinator) {}

    fn on_channel_switched(_channel: UpdateChannel) {}

    fn clear_offer();

    fn has_offer_on_other_channel(current: UpdateChannel) -> bool;

    fn record_offer(channel: UpdateChannel, install: InstallOf<Self>, offer: &OfferOf<Self>);

    fn on_found_install_after(_install: &InstallOf<Self>, _offer: &OfferOf<Self>) {}

    fn installing(backend: &Self::Backend) -> bool;

    fn installed_awaiting_relaunch() -> bool {
        false
    }

    fn handle_installed_relaunch() -> bool {
        false
    }

    fn handle_install_without_ready(_channel: UpdateChannel) -> bool {
        false
    }

    fn install_ready(
        coordinator: Weak<AppCoordinator>,
        backend: &Self::Backend,
        ready: ReadyOf<Self>,
        channel: UpdateChannel,
    );

    fn dispatch_later(
        coordinator: &Weak<AppCoordinator>,
        after: Duration,
        job: impl FnOnce() + Send + 'static,
    ) -> bool {
        later_on(coordinator, after, job)
    }
}

#[derive(Default)]
pub(crate) struct Attached {
    pub(crate) coordinator: Weak<AppCoordinator>,
    pub(crate) data_dir: Option<PathBuf>,
    #[allow(dead_code)]
    pub(crate) scratch: bool,
    #[allow(dead_code)]
    pub(crate) named_data_dir: bool,
    #[allow(dead_code)]
    pub(crate) background: bool,
    #[allow(dead_code)]
    pub(crate) relaunch_flags: crate::platform::UpdateFlags,
}

thread_local! {
    pub(super) static ATTACHED: RefCell<Option<Attached>> = const { RefCell::new(None) };
    pub(super) static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

pub(super) fn attach_desktop(coordinator: &Arc<AppCoordinator>) {
    let config = coordinator.config();
    let data_dir = config.data_dir.clone();
    PREFS.with(|prefs| {
        *prefs.borrow_mut() = Some(Prefs::open(
            data_dir.as_ref().map(|dir| dir.join(PREFS_FILE)),
        ))
    });
    ATTACHED.with(|attached| {
        *attached.borrow_mut() = Some(Attached {
            coordinator: coordinator.weak(),
            data_dir,
            scratch: config.scratch,
            named_data_dir: crate::relaunch::names_data_dir(config),
            background: config.background,
            relaunch_flags: crate::platform::update_flags(config),
        })
    });
}

#[cfg(test)]
pub(super) fn set_attached_for_test(data_dir: Option<PathBuf>) {
    PREFS.with(|prefs| {
        *prefs.borrow_mut() = data_dir
            .as_ref()
            .map(|dir| Prefs::open(Some(dir.join(PREFS_FILE))))
    });
    ATTACHED.with(|attached| {
        *attached.borrow_mut() = data_dir.map(|data_dir| Attached {
            data_dir: Some(data_dir),
            ..Default::default()
        })
    });
}

pub(crate) fn with_attached<T>(read: impl FnOnce(&Attached) -> T) -> Option<T> {
    ATTACHED.with(|attached| attached.borrow().as_ref().map(read))
}

pub(crate) fn attached_coordinator() -> Weak<AppCoordinator> {
    with_attached(|attached| attached.coordinator.clone()).unwrap_or_default()
}

pub(super) fn data_dir() -> Option<PathBuf> {
    with_attached(|attached| attached.data_dir.clone()).flatten()
}

pub(super) fn with_prefs<T>(run: impl FnOnce(&mut Prefs) -> T) -> Option<T> {
    PREFS.with(|prefs| prefs.borrow_mut().as_mut().map(run))
}

fn pref_bool(key: &str, fallback: bool) -> bool {
    with_prefs(|prefs| prefs.flag(key))
        .flatten()
        .unwrap_or(fallback)
}

pub(crate) fn held_update_dropped_with<D: DesktopUpdateDriver>() {
    D::on_held_update_dropped();
}

pub(crate) fn note_update_at_quit_with<D: DesktopUpdateDriver>(build: u64) {
    D::note_update_at_quit(build);
}

pub(crate) fn after_launch_with<D: DesktopUpdateDriver>(coordinator: &AppCoordinator) {
    D::after_launch(coordinator);
}

pub fn flush_settings(wait_at_most: Duration) -> bool {
    PREFS.with(|prefs| {
        let Some(flushed) = prefs
            .borrow_mut()
            .as_mut()
            .map(|prefs| prefs.flush_within(wait_at_most))
        else {
            return true;
        };
        if flushed != Flushed::Saved {
            log::warn!("[updater] the update settings weren't all saved before quitting");
        }
        flushed != Flushed::StillWriting
    })
}

pub(crate) fn channel_switched_with<D: DesktopUpdateDriver>(channel: UpdateChannel) {
    updater::set_install_when_ready(false);
    drop_offer_from_another_channel::<D>(channel);
    if updater::pending_update().is_some_and(|pending| pending.in_progress()) {
        set_pending(None);
    }
    D::on_channel_switched(channel);
}

pub fn short_version() -> Option<String> {
    Some(crate::cli::current_app_version())
}

pub fn build_channel() -> UpdateChannel {
    updater::channel_of_version(&crate::cli::current_app_version())
}

pub(crate) fn info_string_with<D: DesktopUpdateDriver>(key: &str, peek: bool) -> Option<String> {
    D::info_string(key, peek)
}

pub fn default_string(key: &str) -> Option<String> {
    with_prefs(|prefs| {
        prefs.string(key).or_else(|| {
            (key == updater::CHANNEL_DEFAULTS_KEY && prefs.is_unread())
                .then(|| updater::channel_name(build_channel()).to_owned())
        })
    })
    .flatten()
}

pub fn set_default_string(key: &str, value: &str) {
    with_prefs(|prefs| prefs.set(key, Value::from(value)));
}

pub fn default_bool(key: &str) -> bool {
    pref_bool(key, false)
}

pub fn set_default_bool(key: &str, on: bool) {
    with_prefs(|prefs| prefs.set(key, Value::from(on)));
}

pub fn set_default_integer(key: &str, value: i64) {
    with_prefs(|prefs| prefs.set(key, Value::from(value)));
}

pub fn show_not_set_up() {}

pub fn retry_after(after: Duration) {
    later(after, updater::retry_switch);
}

pub fn later(after: Duration, job: impl FnOnce() + Send + 'static) {
    later_on(&attached_coordinator(), after, job);
}

pub fn now_secs() -> i64 {
    self::progress::now_secs()
}

pub fn read_feed(b: String, c: UpdateChannel, g: u64, _f: String, _a: Vec<String>) {
    updater::staged_checked(b, c, g, Ok(None))
}

pub(super) fn drop_offer<D: DesktopUpdateDriver>() {
    D::clear_offer();
    set_pending(None);
    note_later(SwitchEvent::RetireReady);
}

fn drop_offer_from_another_channel<D: DesktopUpdateDriver>(current: UpdateChannel) {
    if D::has_offer_on_other_channel(current) {
        drop_offer::<D>();
    }
}

pub(super) fn remember_offer<D: DesktopUpdateDriver>(
    channel: UpdateChannel,
    install: InstallOf<D>,
    offer: &OfferOf<D>,
    downloaded: bool,
) {
    let shown = display_version(D::Backend::offer_version(offer));
    D::record_offer(channel, install, offer);
    set_pending(Some(self::progress::pending_offer(
        shown.clone(),
        downloaded,
    )));
    if !downloaded {
        note_later(SwitchEvent::RetireReady);
    }
    note_later(SwitchEvent::Found(shown));
}

fn should_count_download(version: &str) -> bool {
    !updater::pending_update()
        .is_some_and(|pending| pending.downloaded && pending.version == display_version(version))
}

pub(crate) fn deliver_outcome<D: DesktopUpdateDriver>(
    backend: &D::Backend,
    channel: UpdateChannel,
    session_id: u64,
    install: InstallOf<D>,
    session: Session<OfferOf<D>, ReadyOf<D>>,
) {
    if !backend.delivers(session_id) {
        return;
    }
    let current = current_channel();
    drop_offer_from_another_channel::<D>(current);
    if channel != current {
        log::info!(
            "[updater] dropped a {} check's result after the switch to {}",
            updater::channel_name(channel),
            updater::channel_name(current)
        );
        note_later(SwitchEvent::finished(false, Some(session_id)));
        return settle_now();
    }
    let wanted = updater::take_install_when_ready_for(Some(session_id))
        && !attached_coordinator()
            .upgrade()
            .is_some_and(|coordinator| coordinator.is_shutting_down());
    let mut ready_to_install = None;
    match session {
        Session::UpToDate { newer_than_latest } => {
            drop_offer::<D>();
            note_desktop_up_to_date(newer_than_latest, session_id);
        }
        Session::Found(offer) => {
            let staged = backend.ready(channel);
            let shown = staged.as_ref().map_or(&offer, D::Backend::ready_offer);
            remember_offer::<D>(channel, install.clone(), shown, staged.is_some());
            note_later(SwitchEvent::finished(false, Some(session_id)));
            if wanted && staged.is_none() {
                D::on_found_install_after(&install, &offer);
            }
            ready_to_install = staged.filter(|_| wanted);
        }
        Session::Ready(ready) => {
            let version = D::Backend::offer_version(D::Backend::ready_offer(&ready)).to_owned();
            if should_count_download(&version) {
                telemetry::counts::count(D::LABELS.downloads);
            }
            remember_offer::<D>(channel, install, D::Backend::ready_offer(&ready), true);
            note_desktop_ready(channel, &version, session_id);
            ready_to_install = wanted.then_some(ready);
        }
        Session::Failed(failure) => {
            note_desktop_failed(
                D::LABELS,
                failure.downloading(),
                failure.describe(),
                session_id,
            );
            if let Some(ready) = backend.ready(channel) {
                let offer = D::Backend::ready_offer(&ready);
                remember_offer::<D>(channel, install, offer, true);
                if wanted {
                    let version = D::Backend::offer_version(offer);
                    log::info!("[updater] installing {version}, which is already downloaded");
                    note_later(SwitchEvent::Ready {
                        channel,
                        version: Some(display_version(version)),
                    });
                    ready_to_install = Some(ready);
                }
            } else {
                if let Some(offer) = updater::pending_update() {
                    if offer.downloaded {
                        drop_offer::<D>();
                    } else if offer.in_progress() {
                        set_pending(wanted.then(|| PendingUpdate::available(offer.version)));
                    }
                }
                if wanted {
                    backend.tell_click_failed(&failure, updater::pending_update().is_some());
                }
            }
        }
    }
    if let Some(ready) = ready_to_install {
        D::install_ready(attached_coordinator(), backend, ready, channel);
    }
    settle_now();
    notify_updates();
}

fn finish_check<D: DesktopUpdateDriver>(
    coordinator: &Weak<AppCoordinator>,
    backend: D::Backend,
    session: u64,
    run: impl FnOnce(&D::Backend) + Send + 'static,
) {
    let lost = backend.clone();
    if !D::dispatch_later(coordinator, Duration::ZERO, move || {
        set_default_integer(LAST_CHECK_MS_KEY, now_secs().saturating_mul(1000));
        run(&backend);
    }) {
        lost.loses(session);
    }
}

pub(crate) struct DesktopSparkle<D: DesktopUpdateDriver> {
    backend: D::Backend,
    _driver: PhantomData<D>,
}

impl<D: DesktopUpdateDriver> DesktopSparkle<D> {
    pub(crate) fn from_backend(backend: D::Backend) -> Self {
        Self {
            backend,
            _driver: PhantomData,
        }
    }

    pub fn available() -> bool {
        D::available()
    }

    pub fn start() -> Option<Self> {
        let downloads = data_dir()?.join(DOWNLOADS_FOLDER);
        let transport = crate::net::shared_when_first_used()?;
        let backend = D::start_backend(downloads, transport)?;
        Some(Self::from_backend(backend))
    }

    pub fn automatic_checks(&self) -> bool {
        pref_bool(AUTOMATIC_CHECKS_KEY, true)
    }

    pub fn automatic_downloads(&self) -> bool {
        pref_bool(D::AUTOMATIC_DOWNLOADS_PREF, true)
    }

    pub fn set_automatic(&self, on: bool) {
        set_default_bool(AUTOMATIC_CHECKS_KEY, on);
        set_default_bool(AUTOMATIC_DOWNLOADS_KEY, on);
    }

    pub fn can_check(&self) -> bool {
        !self.session_in_progress()
    }

    pub fn session_in_progress(&self) -> bool {
        self.backend.busy() || self.backend.undelivered()
    }

    pub fn current_session(&self) -> Option<u64> {
        Some(self.backend.current_session())
    }

    pub fn last_check_ms(&self) -> Option<f64> {
        default_string(LAST_CHECK_MS_KEY).and_then(|ms| ms.parse().ok())
    }

    pub fn check(&self) {
        drop_offer_from_another_channel::<D>(current_channel());
        note_later(SwitchEvent::ManualStarted(current_channel()));
        self.begin(true);
    }

    pub fn check_in_background(&self) {
        self.begin(self.automatic_downloads());
    }

    pub fn feed_url(&self) -> Option<String> {
        Some(self.backend.feed_url(current_channel()))
    }

    pub fn has_ready_reply(&self) -> bool {
        false
    }

    pub fn retry_termination(&self) -> bool {
        false
    }

    pub fn dismiss_ready_for_channel_switch(&self, _channel: UpdateChannel) {}

    pub fn install(&self) -> bool {
        if D::handle_installed_relaunch() || D::installing(&self.backend) {
            return true;
        }
        let channel = current_channel();
        if self.backend.ready(channel).is_none() && D::handle_install_without_ready(channel) {
            updater::clear_install_when_ready();
            return true;
        }
        let read_until = updater::pending_update()
            .filter(|pending| pending.downloaded)
            .map(|_| Instant::now() + CLICK_READ_LIMIT);
        let joined = self.backend.join_click(read_until);
        if joined.is_none() {
            updater::clear_install_when_ready();
            drop_offer_from_another_channel::<D>(channel);
        }
        let session = joined.or_else(|| {
            let started = self.begin(true)?;
            self.backend.join_click(read_until);
            Some(started)
        });
        if session.is_some() {
            updater::set_install_when_ready_for(session);
        } else if let Some(ready) = self.backend.ready(channel) {
            D::install_ready(attached_coordinator(), &self.backend, ready, channel);
        }
        true
    }

    fn begin(&self, fetch_package: bool) -> Option<u64> {
        if D::installed_awaiting_relaunch() {
            log::info!("[updater] an installed update waits for Ardia to relaunch");
            note_later(SwitchEvent::finished(false, None));
            return None;
        }
        let channel = current_channel();
        let previous = self.backend.current_session();
        let clicked = updater::install_when_ready_for(Some(previous));
        if (clicked && self.backend.join_click(None).is_some()) || self.backend.busy() {
            log::info!(
                "[updater] a {} update check is already running",
                D::LABELS.platform
            );
            return None;
        }
        let clicked = clicked && !self.backend.lost();
        if !clicked {
            updater::clear_install_when_ready_for(Some(previous));
        }
        let fetch_package = fetch_package || clicked;
        let (backend, probe) = (self.backend.clone(), self.backend.clone());
        let coordinator = attached_coordinator();
        let mut report =
            desktop_progress_reporter(coordinator.clone(), channel, move || probe.active_session());
        let started = self.backend.begin_with_progress(
            channel,
            fetch_package,
            move |offer, got, total| report(D::Backend::offer_version(offer), got, total),
            move |id, install, session| {
                finish_check::<D>(&coordinator, backend, id, move |b| {
                    deliver_outcome::<D>(b, channel, id, install, session)
                })
            },
        );
        if let Some(session) = started {
            updater::transfer_install_when_ready(Some(previous), Some(session));
            telemetry::counts::count(D::LABELS.checks);
        } else {
            note_later(SwitchEvent::finished(true, None));
        }
        started
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::{HashSet, VecDeque};

    use parking_lot::Mutex;
    use ui::host::{PendingUpdate, SwitchPhase};

    use super::*;
    use crate::coordinator::CoordinatorConfig;
    use crate::desktop_update_worker::UpdateWorker;
    use crate::updater;
    use crate::updater::SwitchCheck;
    use crate::windows_updates::Failure;

    const FAKE_INSTALL_FAILED_KEY: &str = "ACUpdateInstallFailedBuild";

    const FAKE_LINUX_LABELS: DesktopLabels = DesktopLabels {
        platform: "Linux",
        downloads: "linux_update_downloads",
        download_failures: "linux_update_download_failures",
        check_failures: "linux_update_check_failures",
        checks: "linux_update_checks",
    };

    const FAKE_WINDOWS_LABELS: DesktopLabels = DesktopLabels {
        platform: "Windows",
        downloads: "windows_update_downloads",
        download_failures: "windows_update_download_failures",
        check_failures: "windows_update_check_failures",
        checks: "windows_update_checks",
    };

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FakeOffer {
        version: String,
        build: u64,
        managed: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FakeReady {
        offer: FakeOffer,
    }

    type Outcome = Session<FakeOffer, FakeReady>;

    #[derive(Default)]
    struct FakeBackendInner {
        fail_next_begin: bool,
        started_fetches: Vec<(UpdateChannel, bool)>,
        outcome: Option<Outcome>,
        checks: VecDeque<Box<dyn FnOnce() + Send>>,
        install_calls: Vec<(UpdateChannel, FakeReady)>,
        feed_base: String,
        channel_feeds: bool,
    }

    #[derive(Clone, Default)]
    struct FakeBackend(Arc<Mutex<FakeBackendInner>>, UpdateWorker<FakeReady>);

    impl FakeBackend {
        fn new(feed_base: &str) -> Self {
            let backend = Self::default();
            backend.0.lock().feed_base = feed_base.to_owned();
            backend
        }

        fn windows(feed_base: &str) -> Self {
            let backend = Self::new(feed_base);
            backend.0.lock().channel_feeds = true;
            backend
        }

        fn set_ready(&self, channel: UpdateChannel, ready: FakeReady) {
            self.1.0.lock().ready = Some((channel, ready));
        }

        fn forget_ready_of(&self, channel: UpdateChannel, build: u64) {
            self.1
                .forget_ready(|from, ready| from == channel && ready.offer.build == build);
        }

        fn complete_next(&self, outcome: Outcome) -> u64 {
            let check = {
                let mut inner = self.0.lock();
                inner.outcome = Some(outcome);
                inner.checks.pop_front().expect("a started check")
            };
            check();
            self.current_session()
        }
    }

    impl SessionBackend for FakeBackend {
        type Install = ();
        type Offer = FakeOffer;
        type Ready = FakeReady;

        fn busy(&self) -> bool {
            self.1.busy()
        }

        fn undelivered(&self) -> bool {
            self.1.undelivered()
        }

        fn active_session(&self) -> Option<u64> {
            self.1.active_session()
        }

        fn current_session(&self) -> u64 {
            self.1.current_session()
        }

        fn ready(&self, channel: UpdateChannel) -> Option<FakeReady> {
            self.1.ready(channel)
        }

        fn feed_url(&self, channel: UpdateChannel) -> String {
            let inner = self.0.lock();
            let name = match (inner.channel_feeds, channel) {
                (false, _) => "appcast.xml",
                (true, UpdateChannel::Stable) => "stable.feed",
                (true, UpdateChannel::Nightly) => "nightly.feed",
            };
            format!("{}{name}", inner.feed_base)
        }

        fn offer_version(offer: &FakeOffer) -> &str {
            &offer.version
        }

        fn ready_offer(ready: &FakeReady) -> &FakeOffer {
            &ready.offer
        }

        fn join_click(&self, read_until: Option<Instant>) -> Option<u64> {
            self.1.join(read_until)
        }

        fn delivers(&self, session: u64) -> bool {
            self.1.delivers(session)
        }

        fn loses(&self, session: u64) {
            self.1.loses(session);
        }

        fn lost(&self) -> bool {
            self.1.lost()
        }

        fn begin_with_progress(
            &self,
            channel: UpdateChannel,
            fetch_package: bool,
            _progress: impl FnMut(&FakeOffer, u64, u64) + Send + 'static,
            finish: impl FnOnce(u64, (), Session<FakeOffer, FakeReady>) + Send + 'static,
        ) -> Option<u64> {
            if std::mem::take(&mut self.0.lock().fail_next_begin) {
                return None;
            }
            let (me, queue) = (self.clone(), self.0.clone());
            let check = self.1.settled(
                fetch_package,
                move |fetch| match me.0.lock().outcome.clone().expect("an outcome") {
                    Session::Ready(ready) if !fetch => Session::Found(ready.offer),
                    outcome => outcome,
                },
                move |outcome, slot| {
                    crate::updater::lifecycle::settle_staged(slot, channel, outcome)
                },
                move |session, outcome| finish(session, (), outcome),
            );
            let session = self.1.start_session_with("fake check", check, |job| {
                queue.lock().checks.push_back(job);
                Ok(())
            })?;
            self.0.lock().started_fetches.push((channel, fetch_package));
            Some(session)
        }
    }

    #[derive(Default)]
    struct FakeState {
        backend_to_start: Option<FakeBackend>,
        has_install: bool,
        offered: Option<(UpdateChannel, FakeOffer)>,
        awaiting_relaunch: bool,
        relaunch_requests: usize,
        shown_steps: Vec<String>,
        shown_after_found: Vec<String>,
        installing: bool,
        held_for_quit: Option<(UpdateChannel, u64)>,
        channel_switches: Vec<UpdateChannel>,
        after_launch_notices: usize,
    }

    impl TellsClickFailure for FakeBackend {
        fn tell_click_failed(&self, failure: &Failure, offered: bool) {
            TOLD.with_borrow_mut(|told| told.push((failure.clone(), offered)));
        }
    }

    thread_local! {
        static TOLD: RefCell<Vec<(Failure, bool)>> = const { RefCell::new(Vec::new()) };
        static FAKE_LINUX: RefCell<FakeState> = RefCell::new(FakeState::default());
        static FAKE_WINDOWS: RefCell<FakeState> = RefCell::new(FakeState::default());
        static DEFERRED_JOBS: RefCell<Vec<Box<dyn FnOnce() + Send>>> = const { RefCell::new(Vec::new()) };
        static REFUSE_NEXT_TIMER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn defer(job: impl FnOnce() + Send + 'static) -> bool {
        let refused = REFUSE_NEXT_TIMER.take();
        if !refused {
            DEFERRED_JOBS.with(|jobs| jobs.borrow_mut().push(Box::new(job)));
        }
        !refused
    }

    struct ResetGuard;

    impl Drop for ResetGuard {
        fn drop(&mut self) {
            reset_fake_env();
        }
    }

    fn reset_fake_env() {
        ATTACHED.with(|attached| *attached.borrow_mut() = None);
        PREFS.with(|prefs| *prefs.borrow_mut() = None);
        TOLD.take();
        FAKE_LINUX.with(|state| *state.borrow_mut() = FakeState::default());
        FAKE_WINDOWS.with(|state| *state.borrow_mut() = FakeState::default());
        DEFERRED_JOBS.with(|jobs| jobs.borrow_mut().clear());
        REFUSE_NEXT_TIMER.set(false);
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
        updater::NOTED.with(|noted| noted.borrow_mut().clear());
        updater::clear_install_when_ready();
        set_pending(None);
    }

    fn drain_deferred() {
        loop {
            let jobs = DEFERRED_JOBS.with(|jobs| std::mem::take(&mut *jobs.borrow_mut()));
            if jobs.is_empty() {
                break;
            }
            for job in jobs {
                job();
            }
        }
    }

    fn take_noted() -> Vec<SwitchEvent> {
        updater::NOTED.with(|noted| std::mem::take(&mut *noted.borrow_mut()))
    }

    struct FakeLinuxDriver;

    impl DesktopUpdateDriver for FakeLinuxDriver {
        type Backend = FakeBackend;

        const AUTOMATIC_DOWNLOADS_PREF: &'static str = AUTOMATIC_DOWNLOADS_KEY;
        const LABELS: DesktopLabels = FAKE_LINUX_LABELS;

        fn available() -> bool {
            data_dir().is_some()
        }

        fn start_backend(
            _downloads: PathBuf,
            _transport: Arc<dyn Transport>,
        ) -> Option<Self::Backend> {
            FAKE_LINUX.with(|state| state.borrow().backend_to_start.clone())
        }

        fn info_string(key: &str, _peek: bool) -> Option<String> {
            data_dir()?;
            match key {
                "SUFeedURL" => Some("https://example.invalid/appcast.xml".to_owned()),
                "SUPublicEDKey" => Some("fake-linux-key".to_owned()),
                _ => None,
            }
        }

        fn clear_offer() {
            FAKE_LINUX.with(|state| state.borrow_mut().offered = None);
        }

        fn has_offer_on_other_channel(current: UpdateChannel) -> bool {
            FAKE_LINUX.with(|state| {
                let state = state.borrow();
                !state.awaiting_relaunch
                    && state
                        .offered
                        .as_ref()
                        .is_some_and(|(channel, _)| *channel != current)
            })
        }

        fn record_offer(channel: UpdateChannel, _install: (), offer: &FakeOffer) {
            FAKE_LINUX.with(|state| state.borrow_mut().offered = Some((channel, offer.clone())));
        }

        fn installing(backend: &Self::Backend) -> bool {
            backend.active_session().is_none() && backend.busy()
        }

        fn on_found_install_after(_install: &(), offer: &FakeOffer) {
            FAKE_LINUX.with(|state| {
                state
                    .borrow_mut()
                    .shown_after_found
                    .push(offer.version.clone())
            });
        }

        fn installed_awaiting_relaunch() -> bool {
            FAKE_LINUX.with(|state| state.borrow().awaiting_relaunch)
        }

        fn handle_installed_relaunch() -> bool {
            FAKE_LINUX.with(|state| {
                let mut state = state.borrow_mut();
                if state.awaiting_relaunch {
                    state.relaunch_requests += 1;
                    true
                } else {
                    false
                }
            })
        }

        fn handle_install_without_ready(channel: UpdateChannel) -> bool {
            FAKE_LINUX.with(|state| {
                let mut state = state.borrow_mut();
                let matched = state
                    .offered
                    .as_ref()
                    .filter(|(from, offer)| *from == channel && offer.managed)
                    .map(|(_, offer)| offer.version.clone());
                if let Some(version) = matched {
                    state.shown_steps.push(version);
                    true
                } else {
                    false
                }
            })
        }

        fn install_ready(
            _coordinator: Weak<AppCoordinator>,
            backend: &Self::Backend,
            ready: FakeReady,
            channel: UpdateChannel,
        ) {
            backend.0.lock().install_calls.push((channel, ready));
        }

        fn dispatch_later(
            _coordinator: &Weak<AppCoordinator>,
            _after: Duration,
            job: impl FnOnce() + Send + 'static,
        ) -> bool {
            defer(job)
        }
    }

    struct FakeWindowsDriver;

    impl FakeWindowsDriver {
        fn held_for_quit(
            backend: &FakeBackend,
            channel: UpdateChannel,
            build: u64,
            held: Result<u64, Failure>,
        ) {
            match held {
                Ok(held_build) => {
                    FAKE_WINDOWS.with(|state| {
                        state.borrow_mut().held_for_quit = Some((channel, held_build));
                    });
                }
                Err(_) => {
                    held_update_dropped_with::<FakeWindowsDriver>();
                    backend.forget_ready_of(channel, build);
                    if channel == current_channel() {
                        let matches = FAKE_WINDOWS.with(|state| {
                            state
                                .borrow()
                                .offered
                                .as_ref()
                                .is_some_and(|(from, offer)| {
                                    *from == channel && offer.build == build
                                })
                        });
                        if matches {
                            drop_offer::<FakeWindowsDriver>();
                        }
                    }
                }
            }
        }
    }

    impl DesktopUpdateDriver for FakeWindowsDriver {
        type Backend = FakeBackend;

        const AUTOMATIC_DOWNLOADS_PREF: &'static str = AUTOMATIC_CHECKS_KEY;
        const LABELS: DesktopLabels = FAKE_WINDOWS_LABELS;

        fn available() -> bool {
            data_dir().is_some() && FAKE_WINDOWS.with(|state| state.borrow().has_install)
        }

        fn start_backend(
            _downloads: PathBuf,
            _transport: Arc<dyn Transport>,
        ) -> Option<Self::Backend> {
            FAKE_WINDOWS.with(|state| {
                let state = state.borrow();
                state
                    .has_install
                    .then(|| state.backend_to_start.clone())
                    .flatten()
            })
        }

        fn info_string(key: &str, peek: bool) -> Option<String> {
            data_dir()?;
            if !FAKE_WINDOWS.with(|state| state.borrow().has_install) {
                return None;
            }
            match key {
                "SUFeedURL" => Some(if peek {
                    "https://example.invalid/peek/".to_owned()
                } else {
                    "https://example.invalid/live/".to_owned()
                }),
                "SUPublicEDKey" => Some("fake-windows-key".to_owned()),
                _ => None,
            }
        }

        fn on_held_update_dropped() {
            FAKE_WINDOWS.with(|state| {
                let mut state = state.borrow_mut();
                state.installing = false;
                state.held_for_quit = None;
            });
        }

        fn note_update_at_quit(build: u64) {
            set_default_integer(FAKE_INSTALL_FAILED_KEY, build as i64);
        }

        fn after_launch(_coordinator: &AppCoordinator) {
            if default_string(FAKE_INSTALL_FAILED_KEY).is_some() {
                with_prefs(|prefs| prefs.set(FAKE_INSTALL_FAILED_KEY, Value::Null));
                FAKE_WINDOWS.with(|state| state.borrow_mut().after_launch_notices += 1);
            }
        }

        fn on_channel_switched(channel: UpdateChannel) {
            FAKE_WINDOWS.with(|state| {
                let mut state = state.borrow_mut();
                state.channel_switches.push(channel);
                if state
                    .held_for_quit
                    .is_some_and(|(held_channel, _)| held_channel != channel)
                {
                    state.held_for_quit = None;
                    state.installing = false;
                }
            });
        }

        fn clear_offer() {
            FAKE_WINDOWS.with(|state| state.borrow_mut().offered = None);
        }

        fn has_offer_on_other_channel(current: UpdateChannel) -> bool {
            FAKE_WINDOWS.with(|state| {
                state
                    .borrow()
                    .offered
                    .as_ref()
                    .is_some_and(|(channel, _)| *channel != current)
            })
        }

        fn record_offer(channel: UpdateChannel, _install: (), offer: &FakeOffer) {
            FAKE_WINDOWS.with(|state| state.borrow_mut().offered = Some((channel, offer.clone())));
        }

        fn installing(_backend: &FakeBackend) -> bool {
            FAKE_WINDOWS.with(|state| state.borrow().installing)
        }

        fn install_ready(
            _coordinator: Weak<AppCoordinator>,
            backend: &Self::Backend,
            ready: FakeReady,
            channel: UpdateChannel,
        ) {
            let already = FAKE_WINDOWS.with(|state| {
                let mut state = state.borrow_mut();
                std::mem::replace(&mut state.installing, true)
            });
            if already {
                return;
            }
            backend.0.lock().install_calls.push((channel, ready));
        }

        fn dispatch_later(
            _coordinator: &Weak<AppCoordinator>,
            _after: Duration,
            job: impl FnOnce() + Send + 'static,
        ) -> bool {
            defer(job)
        }
    }

    pub(crate) fn test_coordinator(data_dir: PathBuf) -> Arc<AppCoordinator> {
        test_coordinator_in(data_dir, true)
    }

    pub(crate) fn test_coordinator_in(data_dir: PathBuf, background: bool) -> Arc<AppCoordinator> {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("updater-desktop-test"),
        ));
        let engine: Arc<dyn engine::BrowserEngine> = Arc::new(engine::MockBrowserEngine::started());
        AppCoordinator::new(
            store,
            engine,
            CoordinatorConfig {
                data_dir: Some(data_dir),
                scratch: true,
                background,
                ..CoordinatorConfig::default()
            },
        )
    }

    #[test]
    fn a_check_that_cant_hand_over_its_answer_leaves_the_next_click_free() {
        reset_fake_env();
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        let coordinator = test_coordinator(data.path().to_path_buf());
        attach_desktop(&coordinator);
        let backend = FakeBackend::new("https://example.invalid/");
        let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());
        let ready = FakeReady {
            offer: FakeOffer {
                version: "0.2.99".to_owned(),
                build: 9900,
                managed: false,
            },
        };
        for (clicked, clicks_again) in [(false, true), (true, true), (true, false)] {
            REFUSE_NEXT_TIMER.set(true);
            assert!(sparkle.begin(true).is_some());
            assert!(!clicked || sparkle.install());
            backend.complete_next(Session::Ready(ready.clone()));
            assert!(sparkle.can_check(), "clicked: {clicked}");

            if clicks_again {
                assert!(sparkle.install());
            } else {
                assert!(sparkle.begin(false).is_some());
            }
            let started = backend.0.lock().started_fetches.last().copied();
            assert_eq!(started, Some((UpdateChannel::Stable, clicks_again)));
            backend.complete_next(Session::Ready(ready.clone()));
            drain_deferred();
            let installs = std::mem::take(&mut backend.0.lock().install_calls).len();
            assert_eq!(installs, usize::from(clicks_again));
        }
    }

    #[test]
    fn linux_style_lifecycle_covers_found_ready_relaunch_and_newer_than_latest() {
        reset_fake_env();
        let _guard = ResetGuard;
        let _telemetry = crate::telemetry::test_client::start_isolated(true);
        let consent = telemetry::consent_now();
        let data = tempfile::tempdir().unwrap();
        let backend = FakeBackend::new("https://example.invalid/");
        FAKE_LINUX.with(|state| state.borrow_mut().backend_to_start = Some(backend.clone()));

        assert!(!DesktopSparkle::<FakeLinuxDriver>::available());
        assert_eq!(
            info_string_with::<FakeLinuxDriver>("SUFeedURL", false),
            None
        );

        let coordinator = test_coordinator(data.path().to_path_buf());
        attach_desktop(&coordinator);
        assert!(with_attached(|a| a.scratch && a.named_data_dir && a.background).unwrap());
        assert!(DesktopSparkle::<FakeLinuxDriver>::available());
        assert_eq!(
            info_string_with::<FakeLinuxDriver>("SUFeedURL", false).as_deref(),
            Some("https://example.invalid/appcast.xml")
        );

        let sparkle = DesktopSparkle::<FakeLinuxDriver>::start().expect("started");
        assert_eq!(
            sparkle.feed_url().as_deref(),
            Some("https://example.invalid/appcast.xml")
        );
        assert!(sparkle.automatic_checks());
        assert!(sparkle.automatic_downloads());
        set_default_bool(AUTOMATIC_DOWNLOADS_KEY, false);
        assert!(!sparkle.automatic_downloads());
        assert!(sparkle.automatic_checks());
        sparkle.set_automatic(true);
        assert!(sparkle.automatic_checks() && sparkle.automatic_downloads());

        let managed_offer = FakeOffer {
            version: "0.2.99".to_owned(),
            build: 9900,
            managed: true,
        };
        sparkle.check();
        assert!(sparkle.session_in_progress());
        assert!(!sparkle.can_check());
        let session1 = backend.complete_next(Session::Found(managed_offer.clone()));
        assert_eq!(sparkle.current_session(), Some(session1));
        drain_deferred();
        assert!(sparkle.last_check_ms().is_some());
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::available("0.2.99"))
        );

        assert!(sparkle.install());
        assert!(
            !sparkle.session_in_progress(),
            "managed install shows steps instead of starting a new check"
        );
        assert_eq!(
            FAKE_LINUX.with(|state| state.borrow().shown_steps.clone()),
            vec!["0.2.99".to_owned()]
        );

        updater::set_install_when_ready_for(Some(session1));
        deliver_outcome::<FakeLinuxDriver>(
            &backend,
            UpdateChannel::Stable,
            session1,
            (),
            Session::Found(managed_offer),
        );
        assert_eq!(
            FAKE_LINUX.with(|state| state.borrow().shown_after_found.clone()),
            vec!["0.2.99".to_owned()]
        );

        let ready = FakeReady {
            offer: FakeOffer {
                version: "0.2.100".to_owned(),
                build: 10000,
                managed: false,
            },
        };
        let _ = telemetry::counts::take(consent.as_ref());
        deliver_outcome::<FakeLinuxDriver>(
            &backend,
            UpdateChannel::Stable,
            session1,
            (),
            Session::Ready(ready.clone()),
        );
        deliver_outcome::<FakeLinuxDriver>(
            &backend,
            UpdateChannel::Stable,
            session1,
            (),
            Session::Ready(ready.clone()),
        );
        let counts = telemetry::counts::take(consent.as_ref());
        assert_eq!(
            counts.get("linux_update_downloads").and_then(Value::as_u64),
            Some(1),
            "Linux deduplicates download telemetry when the same downloaded version is already pending"
        );
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::ready("0.2.100"))
        );

        backend.set_ready(UpdateChannel::Stable, ready.clone());
        assert!(sparkle.install());
        let session1 = backend.complete_next(Session::Ready(ready));
        drain_deferred();
        assert_eq!(backend.0.lock().install_calls.len(), 1);

        FAKE_LINUX.with(|state| state.borrow_mut().awaiting_relaunch = true);
        channel_switched_with::<FakeLinuxDriver>(UpdateChannel::Nightly);
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::ready("0.2.100")),
            "channel switch preserves an already-installed update awaiting relaunch"
        );
        assert!(sparkle.install());
        assert_eq!(FAKE_LINUX.with(|state| state.borrow().relaunch_requests), 1);
        sparkle.check_in_background();
        assert!(!sparkle.session_in_progress());

        FAKE_LINUX.with(|state| state.borrow_mut().awaiting_relaunch = false);
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
        let _ = take_noted();
        updater::set_install_when_ready_for(Some(session1));
        deliver_outcome::<FakeLinuxDriver>(
            &backend,
            UpdateChannel::Stable,
            session1,
            (),
            Session::UpToDate {
                newer_than_latest: true,
            },
        );
        assert_eq!(updater::pending_update(), None);
        assert!(!updater::install_when_ready());
        let mut switch = SwitchCheck::default();
        switch.handle(SwitchEvent::ManualStarted(UpdateChannel::Stable));
        for event in take_noted() {
            switch.handle(event);
        }
        assert_eq!(
            switch.report().map(|report| report.phase),
            Some(SwitchPhase::NewerThanLatest)
        );
    }

    #[test]
    fn windows_style_lifecycle_covers_held_for_quit_installing_guard_and_failure_recovery() {
        reset_fake_env();
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        let backend = FakeBackend::windows("https://example.invalid/");
        FAKE_WINDOWS.with(|state| {
            let mut state = state.borrow_mut();
            state.backend_to_start = Some(backend.clone());
            state.has_install = false;
        });

        set_attached_for_test(Some(data.path().to_path_buf()));
        assert!(!DesktopSparkle::<FakeWindowsDriver>::available());
        assert_eq!(
            info_string_with::<FakeWindowsDriver>("SUFeedURL", true),
            None
        );

        FAKE_WINDOWS.with(|state| state.borrow_mut().has_install = true);
        assert!(DesktopSparkle::<FakeWindowsDriver>::available());
        assert_eq!(
            info_string_with::<FakeWindowsDriver>("SUFeedURL", false).as_deref(),
            Some("https://example.invalid/live/")
        );
        assert_eq!(
            info_string_with::<FakeWindowsDriver>("SUFeedURL", true).as_deref(),
            Some("https://example.invalid/peek/")
        );

        let sparkle = DesktopSparkle::<FakeWindowsDriver>::start().expect("started");
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Nightly));
        assert_eq!(
            sparkle.feed_url().as_deref(),
            Some("https://example.invalid/nightly.feed")
        );
        set_default_bool(AUTOMATIC_DOWNLOADS_KEY, false);
        assert!(
            sparkle.automatic_downloads(),
            "Windows ties automatic_downloads to SUEnableAutomaticChecks"
        );
        set_default_bool(AUTOMATIC_CHECKS_KEY, false);
        assert!(!sparkle.automatic_downloads());

        let ready_7400 = FakeReady {
            offer: FakeOffer {
                version: "0.2.51-nightly.4".to_owned(),
                build: 7400,
                managed: false,
            },
        };
        backend.set_ready(UpdateChannel::Nightly, ready_7400.clone());
        deliver_outcome::<FakeWindowsDriver>(
            &backend,
            UpdateChannel::Nightly,
            0,
            (),
            Session::Ready(ready_7400.clone()),
        );
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::ready("0.2.51 Nightly 4"))
        );

        assert!(sparkle.install());
        assert!(sparkle.install());
        backend.complete_next(Session::Ready(ready_7400.clone()));
        drain_deferred();
        assert!(sparkle.install());
        assert!(
            !sparkle.session_in_progress(),
            "no check starts while an install is held"
        );
        assert_eq!(
            backend.0.lock().install_calls.len(),
            1,
            "INSTALLING guard prevents duplicate hold_for_quit threads"
        );

        FakeWindowsDriver::held_for_quit(
            &backend,
            UpdateChannel::Nightly,
            7300,
            Err(Failure::Checksum),
        );
        assert!(
            !FAKE_WINDOWS.with(|state| state.borrow().installing),
            "failed hold clears INSTALLING"
        );
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::ready("0.2.51 Nightly 4")),
            "failed hold for an older build keeps a newer offer"
        );

        FakeWindowsDriver::held_for_quit(
            &backend,
            UpdateChannel::Nightly,
            7400,
            Err(Failure::Checksum),
        );
        assert_eq!(updater::pending_update(), None);
        assert_eq!(backend.ready(UpdateChannel::Nightly), None);

        backend.set_ready(UpdateChannel::Nightly, ready_7400.clone());
        deliver_outcome::<FakeWindowsDriver>(
            &backend,
            UpdateChannel::Nightly,
            backend.current_session(),
            (),
            Session::Ready(ready_7400.clone()),
        );
        assert!(sparkle.install());
        backend.complete_next(Session::Ready(ready_7400));
        drain_deferred();
        FakeWindowsDriver::held_for_quit(&backend, UpdateChannel::Nightly, 7400, Ok(7400));
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().held_for_quit),
            Some((UpdateChannel::Nightly, 7400))
        );
        held_update_dropped_with::<FakeWindowsDriver>();
        assert!(!FAKE_WINDOWS.with(|state| state.borrow().installing));
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().held_for_quit),
            None
        );

        let coordinator = test_coordinator(data.path().to_path_buf());
        note_update_at_quit_with::<FakeWindowsDriver>(7400);
        assert_eq!(
            default_string(FAKE_INSTALL_FAILED_KEY).as_deref(),
            Some("7400")
        );
        after_launch_with::<FakeWindowsDriver>(&coordinator);
        assert_eq!(default_string(FAKE_INSTALL_FAILED_KEY), None);
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().after_launch_notices),
            1
        );
        after_launch_with::<FakeWindowsDriver>(&coordinator);
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().after_launch_notices),
            1
        );
    }

    #[test]
    fn channel_switch_drops_off_channel_offer_clears_in_progress_and_notifies_driver() {
        reset_fake_env();
        let _guard = ResetGuard;
        let backend = FakeBackend::windows("https://example.invalid/");
        let nightly_ready = FakeReady {
            offer: FakeOffer {
                version: "0.2.99-nightly.1".to_owned(),
                build: 9901,
                managed: false,
            },
        };
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Nightly));
        deliver_outcome::<FakeWindowsDriver>(
            &backend,
            UpdateChannel::Nightly,
            0,
            (),
            Session::Ready(nightly_ready.clone()),
        );
        FakeWindowsDriver::held_for_quit(&backend, UpdateChannel::Nightly, 9901, Ok(9901));
        assert!(updater::pending_update().is_some());

        channel_switched_with::<FakeWindowsDriver>(UpdateChannel::Nightly);
        assert!(updater::pending_update().is_some());
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().held_for_quit),
            Some((UpdateChannel::Nightly, 9901))
        );

        updater::set_install_when_ready(true);
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
        channel_switched_with::<FakeWindowsDriver>(UpdateChannel::Stable);
        assert_eq!(updater::pending_update(), None);
        assert!(!updater::install_when_ready());
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().held_for_quit),
            None
        );
        assert_eq!(
            FAKE_WINDOWS.with(|state| state.borrow().channel_switches.clone()),
            vec![UpdateChannel::Nightly, UpdateChannel::Stable]
        );

        set_pending(Some(PendingUpdate::downloading("0.2.99", 50, Some(100))));
        channel_switched_with::<FakeLinuxDriver>(UpdateChannel::Stable);
        assert_eq!(updater::pending_update(), None);

        let _ = take_noted();
        deliver_outcome::<FakeWindowsDriver>(
            &backend,
            UpdateChannel::Nightly,
            0,
            (),
            Session::Ready(nightly_ready),
        );
        assert_eq!(updater::pending_update(), None);
        assert_eq!(take_noted(), vec![SwitchEvent::finished(false, Some(0))]);
    }

    fn start_remembering_the_channel() {
        updater::remember_build_channel(build_channel(), default_string, set_default_string);
    }

    #[test]
    fn starting_while_the_settings_cant_be_read_never_replaces_the_chosen_channel() {
        use crate::windows_updates::unreadable::{hold_unreadable, let_read};
        let other = match build_channel() {
            UpdateChannel::Stable => "nightly",
            UpdateChannel::Nightly => "stable",
        };
        for (picked_meanwhile, kept) in [(false, other), (true, "picked")] {
            let data = tempfile::tempdir().unwrap();
            let path = data.path().join(PREFS_FILE);
            std::fs::write(&path, format!(r#"{{"ACUpdateChannel": "{other}"}}"#)).unwrap();
            let held = hold_unreadable(&path);
            set_attached_for_test(Some(data.path().to_path_buf()));
            start_remembering_the_channel();
            set_default_string("customKey", "value");
            if picked_meanwhile {
                set_default_string(updater::CHANNEL_DEFAULTS_KEY, "picked");
            }
            let session = default_string(updater::CHANNEL_DEFAULTS_KEY);
            let_read(held, &path);
            assert_eq!(with_prefs(|prefs| prefs.flush()), Some(Flushed::Saved));
            assert_eq!(
                default_string(updater::CHANNEL_DEFAULTS_KEY),
                session,
                "the session keeps its channel when the file can be read again"
            );
            let saved = Prefs::open(Some(path));
            assert_eq!(
                saved.string(updater::CHANNEL_DEFAULTS_KEY).as_deref(),
                Some(kept)
            );
            assert_eq!(saved.string("customKey").as_deref(), Some("value"));
            set_attached_for_test(None);
        }
        let fresh = tempfile::tempdir().unwrap();
        set_attached_for_test(Some(fresh.path().to_path_buf()));
        start_remembering_the_channel();
        assert_eq!(
            with_prefs(|prefs| prefs.string(updater::CHANNEL_DEFAULTS_KEY))
                .flatten()
                .as_deref(),
            Some(updater::channel_name(build_channel())),
        );
        set_attached_for_test(None);
    }

    #[test]
    fn no_change_ever_writes_over_settings_that_cant_be_read_even_after_quitting() {
        use crate::windows_updates::unreadable::{hold_unreadable, let_read};
        let before = br#"{"ACUpdateChannel":"nightly","kept":"yes","SUAutomaticallyUpdate":false}"#;
        let changes: [(&str, fn()); 6] = [
            ("text", || set_default_string("text", "new")),
            ("flag", || set_default_bool("flag", true)),
            ("number", || set_default_integer("number", 7)),
            ("cleared", || {
                with_prefs(|prefs| prefs.set("cleared", Value::Null));
            }),
            ("start", start_remembering_the_channel),
            ("several", || {
                set_default_integer("several", 1);
                set_default_integer("several", 2);
            }),
        ];
        for (name, change) in changes {
            let data = tempfile::tempdir().unwrap();
            let path = data.path().join(PREFS_FILE);
            std::fs::write(&path, before).unwrap();
            let held = hold_unreadable(&path);
            set_attached_for_test(Some(data.path().to_path_buf()));
            change();
            flush_settings(Duration::from_secs(60));
            let_read(held, &path);
            assert_eq!(
                with_prefs(|prefs| prefs.flush()),
                Some(Flushed::Saved),
                "{name}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), before, "{name}");
            set_attached_for_test(None);
        }
    }

    #[test]
    fn a_save_refused_while_quitting_is_never_tried_again() {
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join(PREFS_FILE);
        std::fs::write(&path, br#"{"kept":"yes"}"#).unwrap();
        set_attached_for_test(Some(data.path().to_path_buf()));
        let refused = ::fs::durable::refuse_writes_to(&path);
        set_default_string(updater::CHANNEL_DEFAULTS_KEY, "nightly");
        assert_eq!(with_prefs(|prefs| prefs.flush()), Some(Flushed::Refused));
        drop(refused);
        set_default_bool("later", true);
        assert_eq!(
            with_prefs(|prefs| prefs.flush()),
            Some(Flushed::Saved),
            "nothing is owed any more: the next Ardia may own the file by now"
        );
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"kept":"yes"}"#);
        set_attached_for_test(None);
    }

    #[test]
    fn stale_sessions_failures_and_active_install_transfer_behave_consistently() {
        reset_fake_env();
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        set_attached_for_test(Some(data.path().to_path_buf()));
        let backend = FakeBackend::new("https://example.invalid/");
        let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());

        assert!(short_version().is_some());
        let _ = build_channel();
        assert!(!sparkle.has_ready_reply());
        assert!(!sparkle.retry_termination());
        sparkle.dismiss_ready_for_channel_switch(UpdateChannel::Stable);
        set_default_string("customKey", "value");
        assert_eq!(default_string("customKey").as_deref(), Some("value"));
        assert!(!default_bool("missingFlag"));
        show_not_set_up();
        retry_after(Duration::from_secs(1));
        assert!(now_secs() >= 0);
        read_feed(
            "1".to_owned(),
            UpdateChannel::Stable,
            1,
            String::new(),
            Vec::new(),
        );
        flush_settings(Duration::from_secs(1));

        sparkle.check();
        let session_a = backend.complete_next(Session::UpToDate {
            newer_than_latest: false,
        });
        drain_deferred();

        updater::set_install_when_ready_for(Some(session_a));
        sparkle.check_in_background();
        let (_, fetch_package) = backend.0.lock().started_fetches.last().copied().unwrap();
        assert!(
            fetch_package,
            "pending install request forces package fetch on replacement check"
        );
        let session_b = sparkle.current_session().unwrap();
        assert_ne!(session_a, session_b);
        assert!(updater::install_when_ready_for(Some(session_b)));

        let downloading = PendingUpdate::downloading("0.2.100", 50, Some(100));
        set_pending(Some(downloading.clone()));
        deliver_outcome::<FakeLinuxDriver>(
            &backend,
            UpdateChannel::Stable,
            session_a,
            (),
            Session::Failed(Failure::Status(503)),
        );
        assert_eq!(updater::pending_update(), Some(downloading));
        assert!(updater::install_when_ready_for(Some(session_b)));

        assert!(sparkle.install());
        assert!(updater::install_when_ready_for(Some(session_b)));

        let ready = FakeReady {
            offer: FakeOffer {
                version: "0.2.100".to_owned(),
                build: 10000,
                managed: false,
            },
        };
        backend.complete_next(Session::Ready(ready));
        drain_deferred();
        assert_eq!(
            backend.0.lock().install_calls.len(),
            1,
            "armed install_when_ready auto-installs when its session finishes ready"
        );

        sparkle.check();
        let session_c = sparkle.current_session().unwrap();
        set_pending(Some(PendingUpdate::downloading("0.2.101", 10, Some(100))));
        updater::set_install_when_ready_for(Some(session_c));
        let _ = take_noted();
        backend.complete_next(Session::Failed(Failure::Download("reset".to_owned())));
        drain_deferred();
        assert_eq!(
            updater::pending_update(),
            Some(PendingUpdate::ready("0.2.100"))
        );
        assert!(!updater::install_when_ready());
        assert!(TOLD.with_borrow(Vec::is_empty));
        assert_eq!(
            take_noted(),
            vec![
                SwitchEvent::finished(true, Some(session_c)),
                SwitchEvent::Found("0.2.100".to_owned()),
                SwitchEvent::Ready {
                    channel: UpdateChannel::Stable,
                    version: Some("0.2.100".to_owned()),
                },
            ]
        );
        assert_eq!(
            backend.0.lock().install_calls.len(),
            2,
            "a failed newer download installs the package that is ready"
        );

        backend.0.lock().fail_next_begin = true;
        let _ = take_noted();
        sparkle.check_in_background();
        assert_eq!(take_noted(), vec![SwitchEvent::finished(true, None)]);
    }

    #[test]
    fn a_click_installs_the_newest_release_once_or_the_ready_package() {
        let release = |build: u64| FakeReady {
            offer: FakeOffer {
                version: format!("0.2.{build}"),
                build,
                managed: false,
            },
        };
        let up_to_date = Session::UpToDate {
            newer_than_latest: false,
        };
        let failed = |failure| Session::Failed(failure);
        let unpackaged = Session::Found(release(101).offer);
        let cases: [(Outcome, Option<u64>); 7] = [
            (unpackaged, Some(100)),
            (Session::Ready(release(101)), Some(101)),
            (Session::Ready(release(100)), Some(100)),
            (failed(Failure::Unreachable("offline".into())), Some(100)),
            (failed(Failure::Download("reset".into())), Some(100)),
            (failed(Failure::Checksum), Some(100)),
            (up_to_date, None),
        ];
        let _guard = ResetGuard;
        for (outcome, installs) in cases {
            for during_a_check in [false, true] {
                for switched_away_and_back in [false, true] {
                    reset_fake_env();
                    let backend = FakeBackend::new("https://example.invalid/");
                    let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());
                    backend.set_ready(UpdateChannel::Stable, release(100));
                    set_pending(Some(PendingUpdate::ready("0.2.100")));
                    if during_a_check {
                        sparkle.begin(false);
                    }
                    assert!(sparkle.install());
                    assert!(sparkle.install());
                    let session = backend.current_session();
                    assert_eq!(session, 1, "two clicks share one read");
                    assert!(backend.0.lock().install_calls.is_empty());
                    drain_deferred();
                    if switched_away_and_back {
                        for channel in [UpdateChannel::Nightly, UpdateChannel::Stable] {
                            updater::CHANNEL.with(|current| current.set(channel));
                            channel_switched_with::<FakeLinuxDriver>(channel);
                        }
                    }
                    backend.complete_next(outcome.clone());
                    drain_deferred();
                    let expected: Vec<u64> = installs
                        .filter(|_| !switched_away_and_back)
                        .into_iter()
                        .collect();
                    let installed: Vec<u64> = backend
                        .0
                        .lock()
                        .install_calls
                        .iter()
                        .map(|(_, ready)| ready.offer.build)
                        .collect();
                    assert_eq!(installed, expected, "{outcome:?}");
                    let kept = backend.ready(UpdateChannel::Stable).is_some();
                    assert_eq!(kept, installs.is_some(), "{outcome:?}");
                }
            }
        }
    }

    #[test]
    fn a_clicked_download_that_fails_with_nothing_held_keeps_the_offer_and_is_told_once() {
        let _guard = ResetGuard;
        fn run<D>(backend: &FakeBackend, click: bool)
        where
            D: DesktopUpdateDriver<Backend = FakeBackend>,
        {
            let sparkle = DesktopSparkle::<D>::from_backend(backend.clone());
            sparkle.begin(false);
            backend.complete_next(Session::Found(FakeOffer {
                version: "0.2.101".to_owned(),
                build: 101,
                managed: false,
            }));
            drain_deferred();
            if click {
                assert!(sparkle.install());
            } else {
                sparkle.begin(true);
            }
            set_pending(Some(PendingUpdate::downloading("0.2.101", 50, Some(100))));
            backend.complete_next(Session::Failed(Failure::Checksum));
            drain_deferred();
        }
        for windows in [false, true] {
            for click in [true, false] {
                reset_fake_env();
                let backend = FakeBackend::new("https://example.invalid/");
                if windows {
                    run::<FakeWindowsDriver>(&backend, click);
                } else {
                    run::<FakeLinuxDriver>(&backend, click);
                }
                let told = TOLD.take();
                let offered = PendingUpdate::available("0.2.101");
                assert_eq!(updater::pending_update(), click.then_some(offered));
                let expected = click.then_some((Failure::Checksum, true));
                assert_eq!(told, Vec::from_iter(expected));
                assert!(!updater::install_when_ready());
                assert!(backend.0.lock().install_calls.is_empty());
            }
        }
    }

    #[test]
    fn the_button_offers_the_downloaded_package_until_a_newer_one_is_downloaded() {
        reset_fake_env();
        let _guard = ResetGuard;
        let release = |build: u64| FakeReady {
            offer: FakeOffer {
                version: format!("0.2.{build}"),
                build,
                managed: false,
            },
        };
        let backend = FakeBackend::new("https://example.invalid/");
        let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());
        backend.set_ready(UpdateChannel::Stable, release(100));
        for (outcome, shown) in [
            (Session::Found(release(101).offer), "0.2.100"),
            (Session::Failed(Failure::Checksum), "0.2.100"),
            (Session::Ready(release(101)), "0.2.101"),
        ] {
            sparkle.begin(true);
            set_pending(Some(PendingUpdate::downloading("0.2.101", 50, Some(100))));
            backend.complete_next(outcome);
            drain_deferred();
            assert_eq!(updater::pending_update(), Some(PendingUpdate::ready(shown)));
        }
        let nothing_newer = Session::UpToDate {
            newer_than_latest: false,
        };
        let offline = Session::Failed(Failure::Unreachable("offline".into()));
        for second_read in [nothing_newer.clone(), offline] {
            backend.set_ready(UpdateChannel::Stable, release(101));
            set_pending(Some(PendingUpdate::ready("0.2.101")));
            sparkle.begin(false);
            backend.complete_next(nothing_newer.clone());
            assert!(sparkle.install());
            backend.complete_next(second_read);
            drain_deferred();
            assert_eq!(updater::pending_update(), None);
            assert_eq!(backend.ready(UpdateChannel::Stable), None);
            assert!(backend.0.lock().install_calls.is_empty());
        }
    }

    #[test]
    fn a_click_on_a_package_managers_update_shows_its_steps_whatever_a_check_does() {
        let _guard = ResetGuard;
        let managed = FakeOffer {
            version: "0.2.99".to_owned(),
            build: 9900,
            managed: true,
        };
        let offline = Session::Failed(Failure::Unreachable("offline".into()));
        for outcome in [offline, Session::Found(managed.clone())] {
            for check_ends_before_the_click in [None, Some(false), Some(true)] {
                reset_fake_env();
                let backend = FakeBackend::new("https://example.invalid/");
                let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());
                sparkle.begin(true);
                backend.complete_next(Session::Found(managed.clone()));
                drain_deferred();
                if check_ends_before_the_click.is_some() {
                    sparkle.begin(true);
                }
                if check_ends_before_the_click == Some(true) {
                    backend.complete_next(outcome.clone());
                }
                assert!(sparkle.install());
                let shown = || FAKE_LINUX.with(|state| state.borrow().shown_steps.clone());
                assert_eq!(shown(), ["0.2.99"], "{outcome:?}");
                if check_ends_before_the_click == Some(false) {
                    backend.complete_next(outcome.clone());
                }
                drain_deferred();
                assert_eq!(shown(), ["0.2.99"], "{outcome:?}");
                let again = FAKE_LINUX.with(|state| state.borrow().shown_after_found.clone());
                assert!(again.is_empty(), "{outcome:?}");
                assert!(!sparkle.session_in_progress());
            }
        }
    }

    #[test]
    fn a_quit_keeps_an_install_asked_of_the_mac_updater() {
        reset_fake_env();
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        let coordinator = test_coordinator(data.path().to_path_buf());
        for (session, kept) in [(None, true), (Some(1), false)] {
            updater::set_install_when_ready_for(session);
            let attempt = coordinator.claim_quit_attempt(false).unwrap();
            assert_eq!(updater::install_when_ready_for(session), kept);
            coordinator.end_quit_attempt(attempt);
            updater::set_install_when_ready_for(session);
            coordinator.commit_quit_for_test();
            coordinator.hold_for_quit();
            coordinator.quit_cancelled_by_engine();
            assert_eq!(updater::install_when_ready_for(session), kept);
        }
    }

    #[test]
    fn a_click_whose_read_cant_start_installs_the_ready_package() {
        reset_fake_env();
        let _guard = ResetGuard;
        let backend = FakeBackend::new("https://example.invalid/");
        let sparkle = DesktopSparkle::<FakeLinuxDriver>::from_backend(backend.clone());
        backend.set_ready(
            UpdateChannel::Stable,
            FakeReady {
                offer: FakeOffer {
                    version: "0.2.100".to_owned(),
                    build: 100,
                    managed: false,
                },
            },
        );
        assert!(backend.1.start_install_with("fake", || {}, |_| Ok(())));
        assert!(sparkle.install());
        assert!(
            backend.0.lock().install_calls.is_empty(),
            "a running install is never joined by a second one"
        );
        backend.1.finish_install();
        backend.0.lock().fail_next_begin = true;
        assert!(sparkle.install());
        assert_eq!(backend.0.lock().install_calls.len(), 1);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum ClickEvent {
        Click,
        Reply,
        LostReply,
        Timeout,
        Deliver,
        ScheduledCheck,
        QuitBegins,
        QuitCancelled,
        QuitDeclined,
    }

    use ClickEvent::*;

    const CLICK_EVENTS: [ClickEvent; 9] = [
        Click,
        Reply,
        LostReply,
        Timeout,
        Deliver,
        ScheduledCheck,
        QuitBegins,
        QuitCancelled,
        QuitDeclined,
    ];

    #[derive(Debug, PartialEq)]
    struct ClickState {
        flags: [(&'static str, bool); 11],
        gate: crate::updater::lifecycle::Gate,
        ready: Option<(UpdateChannel, FakeReady)>,
        fetches: Vec<(UpdateChannel, bool)>,
        checks: usize,
        installs: Vec<(UpdateChannel, FakeReady)>,
        offered: Option<(UpdateChannel, FakeOffer)>,
        deferred: usize,
        button: Option<PendingUpdate>,
        newest: Option<u64>,
    }

    type ClickStep = (String, ClickEvent, String);

    struct ClickRun<'a> {
        coordinator: &'a Arc<AppCoordinator>,
        backend: FakeBackend,
        sparkle: DesktopSparkle<FakeWindowsDriver>,
        packaged: bool,
        owed: bool,
        limit: Option<Instant>,
        newest: Option<u64>,
        order: Vec<ClickEvent>,
        recorded: Option<Vec<ClickStep>>,
    }

    impl<'a> ClickRun<'a> {
        fn start(coordinator: &'a Arc<AppCoordinator>, packaged: bool, records: bool) -> Self {
            reset_fake_env();
            if coordinator.is_shutting_down() {
                coordinator.quit_cancelled_by_engine();
            }
            ATTACHED.with(|attached| {
                *attached.borrow_mut() = Some(Attached {
                    coordinator: coordinator.weak(),
                    ..Default::default()
                })
            });
            let backend = FakeBackend::new("https://example.invalid/");
            backend.set_ready(UpdateChannel::Stable, Self::release(100));
            set_pending(Some(PendingUpdate::ready("0.2.100")));
            Self {
                coordinator,
                sparkle: DesktopSparkle::from_backend(backend.clone()),
                backend,
                packaged,
                owed: false,
                limit: None,
                newest: None,
                order: Vec::new(),
                recorded: records.then(Vec::new),
            }
        }

        fn release(build: u64) -> FakeReady {
            FakeReady {
                offer: FakeOffer {
                    version: format!("0.2.{build}"),
                    build,
                    managed: false,
                },
            }
        }

        fn state(&self) -> ClickState {
            let worker = self.backend.1.0.lock();
            let inner = self.backend.0.lock();
            let (offered, installing) = FAKE_WINDOWS.with(|state| {
                let state = state.borrow();
                (state.offered.clone(), state.installing)
            });
            ClickState {
                flags: [
                    ("wanted", worker.check.wanted),
                    ("has_limit", worker.check.read_until.is_some()),
                    ("undelivered", worker.check.undelivered),
                    ("lost", worker.check.lost),
                    ("installing", installing),
                    ("refuses_timer", REFUSE_NEXT_TIMER.get()),
                    ("asked", updater::install_when_ready()),
                    (
                        "asked_of_this_session",
                        updater::install_when_ready_for(Some(worker.gate.session)),
                    ),
                    ("quitting", self.coordinator.is_shutting_down()),
                    ("owed", self.owed),
                    ("click_has_limit", self.limit.is_some()),
                ],
                gate: worker.gate,
                ready: worker.ready.clone(),
                fetches: inner.started_fetches.clone(),
                checks: inner.checks.len(),
                installs: inner.install_calls.clone(),
                offered,
                deferred: DEFERRED_JOBS.with(|jobs| jobs.borrow().len()),
                button: updater::pending_update(),
                newest: self.newest,
            }
        }

        fn can_act(&self, event: ClickEvent) -> bool {
            let running = self.backend.active_session().is_some();
            let quitting = self.coordinator.is_shutting_down();
            match event {
                Click | ScheduledCheck => true,
                Reply | LostReply => running,
                Timeout => running && self.backend.1.read_until().is_some(),
                Deliver => DEFERRED_JOBS.with(|jobs| !jobs.borrow().is_empty()),
                QuitBegins | QuitDeclined => !quitting,
                QuitCancelled => quitting,
            }
        }

        fn step(&mut self, event: ClickEvent) {
            let before = self.recorded.is_some().then(|| self.state());
            self.apply(event);
            if let Some(before) = before {
                let step = (format!("{before:?}"), event, format!("{:?}", self.state()));
                self.recorded.get_or_insert_default().push(step);
            }
        }

        fn idle_step(&mut self, event: ClickEvent) {
            let before = (self.state(), self.backend.1.read_until(), self.limit);
            self.step(event);
            let after = (self.state(), self.backend.1.read_until(), self.limit);
            assert_eq!(after, before, "{:?}", self.order);
        }

        fn finish(&mut self) {
            for event in [Deliver, Reply, Deliver] {
                self.step(event);
            }
            assert!(!self.owed, "{:?}", self.order);
        }

        fn apply(&mut self, event: ClickEvent) {
            let Self {
                coordinator,
                backend,
                sparkle,
                packaged,
                owed,
                limit,
                newest,
                order,
                ..
            } = self;
            order.push(event);
            let _ = take_noted();
            let reads = backend.0.lock().started_fetches.len();
            let installs = backend.0.lock().install_calls.len();
            let quitting = coordinator.is_shutting_down();
            let running = backend.active_session().is_some();
            let read_until = || backend.1.read_until();
            let was_owed = *owed;
            match event {
                Click => {
                    updater::clear_install_when_ready();
                    assert!(sparkle.install());
                    *owed = !quitting && installs == 0;
                    if *owed && !was_owed && backend.active_session().is_some() {
                        *limit = read_until();
                        assert!(limit.is_some(), "{order:?}");
                    }
                }
                Reply if running => {
                    backend.complete_next(if *packaged {
                        Session::Ready(Self::release(101))
                    } else {
                        Session::Found(Self::release(101).offer)
                    });
                    *newest = Some(if *packaged { 101 } else { 100 });
                }
                LostReply if running => {
                    REFUSE_NEXT_TIMER.set(true);
                    backend.complete_next(Session::Found(Self::release(101).offer));
                    *owed = false;
                }
                Timeout if running && read_until().is_some() => {
                    let late = Failure::Unreachable("no answer in time".to_owned());
                    backend.complete_next(Session::Failed(late));
                    let staged = backend.ready(UpdateChannel::Stable);
                    *newest = staged.map(|ready| ready.offer.build);
                }
                Deliver => drain_deferred(),
                ScheduledCheck => drop(sparkle.begin(false)),
                QuitBegins if !quitting => {
                    coordinator.commit_quit_for_test();
                    coordinator.hold_for_quit();
                    *owed = false;
                }
                QuitCancelled if quitting => coordinator.quit_cancelled_by_engine(),
                QuitDeclined if !quitting => {
                    let attempt = coordinator.claim_quit_attempt(false).unwrap();
                    coordinator.end_quit_attempt(attempt);
                    *owed = false;
                }
                _ => {}
            }
            let button = updater::pending_update().expect("a button");
            assert!(button.downloaded, "{order:?}");
            assert!(backend.ready(UpdateChannel::Stable).is_some(), "{order:?}");
            let inner = backend.0.lock();
            let installed: Vec<u64> = inner.install_calls[installs..]
                .iter()
                .map(|(_, ready)| ready.offer.build)
                .collect();
            if was_owed {
                assert_eq!(inner.started_fetches.len(), reads, "{order:?}");
                if *owed && backend.active_session().is_some() {
                    assert_eq!(read_until(), *limit, "{order:?}");
                }
            }
            if *owed && !updater::install_when_ready() {
                *owed = false;
                assert_eq!(installed, Vec::from_iter(*newest), "{order:?}");
                let failed = SwitchEvent::finished(true, sparkle.current_session());
                assert!(newest.is_some() || take_noted().contains(&failed));
            } else {
                assert!(installed.is_empty(), "{order:?}");
            }
        }
    }

    fn run_click_orders(steps: usize, records: bool, mut finished: impl FnMut(&ClickRun<'_>)) {
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        let coordinator = test_coordinator(data.path().to_path_buf());
        for packaged in [true, false] {
            let mut waiting: Vec<Vec<ClickEvent>> = vec![Vec::new()];
            while let Some(order) = waiting.pop() {
                let mut run = ClickRun::start(&coordinator, packaged, records);
                for event in &order {
                    run.step(*event);
                }
                if order.len() < steps {
                    for event in CLICK_EVENTS {
                        if run.can_act(event) {
                            waiting.push([order.as_slice(), &[event]].concat());
                        } else {
                            run.idle_step(event);
                        }
                    }
                }
                run.finish();
                finished(&run);
            }
        }
    }

    #[derive(Default)]
    struct ClickCoverage {
        runs: usize,
        steps: HashSet<(bool, ClickStep)>,
        paths: HashSet<(bool, Vec<ClickStep>)>,
    }

    impl ClickCoverage {
        fn add(&mut self, run: &ClickRun<'_>) {
            let steps = run.recorded.as_ref().expect("a recorded run");
            let changes = steps.iter().filter(|(before, _, after)| before != after);
            self.runs += 1;
            self.paths
                .insert((run.packaged, changes.cloned().collect()));
            self.steps
                .extend(steps.iter().map(|step| (run.packaged, step.clone())));
        }
    }

    #[test]
    fn click_orders_without_idle_events_cover_every_full_order() {
        const STEPS: u32 = 3;
        let _guard = ResetGuard;
        let data = tempfile::tempdir().unwrap();
        let coordinator = test_coordinator(data.path().to_path_buf());
        let mut full = ClickCoverage::default();
        let orders = CLICK_EVENTS.len().pow(STEPS);
        for (code, packaged) in (0..orders).flat_map(|code| [(code, true), (code, false)]) {
            let mut run = ClickRun::start(&coordinator, packaged, true);
            for step in 0..STEPS {
                run.step(CLICK_EVENTS[code / CLICK_EVENTS.len().pow(step) % CLICK_EVENTS.len()]);
            }
            run.finish();
            full.add(&run);
        }
        let mut pruned = ClickCoverage::default();
        run_click_orders(STEPS as usize, true, |run| pruned.add(run));
        assert_eq!(full.runs, 2 * orders);
        assert!(pruned.runs < full.runs);
        assert_eq!(full.steps.symmetric_difference(&pruned.steps).next(), None);
        assert_eq!(full.paths.symmetric_difference(&pruned.paths).next(), None);
        for event in CLICK_EVENTS {
            let changes =
                |(_, (before, by, after)): &(bool, ClickStep)| *by == event && before != after;
            assert!(full.steps.iter().any(changes), "{event:?} never acted");
        }
    }

    #[test]
    fn every_order_of_click_reply_timeout_check_and_quit_ends_a_click_once() {
        run_click_orders(6, false, |_| {});
    }
}
