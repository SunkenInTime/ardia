use std::path::PathBuf;
use std::sync::{Arc, Weak};

use ui::host::UpdateChannel;

use super::progress::DesktopLabels;
use super::{AUTOMATIC_DOWNLOADS_KEY, DesktopUpdateDriver, data_dir};
use crate::coordinator::AppCoordinator;
use crate::linux_update_kind as kind;
use crate::linux_updates::{self as updates, Backend, Install, Offer, Ready};
use crate::net::Transport;
use crate::updater::lifecycle::SessionBackend;

const LABELS: DesktopLabels = DesktopLabels {
    platform: "Linux",
    downloads: "linux_update_downloads",
    download_failures: "linux_update_download_failures",
    check_failures: "linux_update_check_failures",
    checks: "linux_update_checks",
};

pub(super) use LinuxDriver as ActiveDriver;

pub(crate) struct LinuxDriver;

impl DesktopUpdateDriver for LinuxDriver {
    type Backend = Backend;

    const AUTOMATIC_DOWNLOADS_PREF: &'static str = AUTOMATIC_DOWNLOADS_KEY;
    const LABELS: DesktopLabels = LABELS;

    fn available() -> bool {
        data_dir().is_some()
    }

    fn start_backend(downloads: PathBuf, transport: Arc<dyn Transport>) -> Option<Self::Backend> {
        Some(Backend::new(
            kind::feed()?,
            crate::control_peer::remembered_executable()
                .and_then(std::path::Path::parent)
                .map(PathBuf::from),
            updates::helper_env(|name| std::env::var(name).ok()),
            downloads,
            transport,
        ))
    }

    fn info_string(key: &str, _peek: bool) -> Option<String> {
        kind::info_string(key, data_dir().is_some())
    }

    fn clear_offer() {
        kind::clear_found();
    }

    fn has_offer_on_other_channel(current: UpdateChannel) -> bool {
        kind::has_other_channel_found(current)
    }

    fn record_offer(channel: UpdateChannel, install: Install, offer: &Offer) {
        kind::set_found(channel, install, offer.clone());
    }

    fn on_found_install_after(install: &Install, offer: &Offer) {
        if offer.package.is_none() {
            kind::show_offer(install, offer);
        }
    }

    fn installing(backend: &Self::Backend) -> bool {
        backend.active_session().is_none() && backend.busy()
    }

    fn installed_awaiting_relaunch() -> bool {
        kind::installed_awaiting_relaunch()
    }

    fn handle_installed_relaunch() -> bool {
        if kind::installed_awaiting_relaunch() {
            kind::quit_to_relaunch();
            true
        } else {
            false
        }
    }

    fn handle_install_without_ready(channel: UpdateChannel) -> bool {
        kind::show_found_steps(channel)
    }

    fn install_ready(
        coordinator: Weak<AppCoordinator>,
        backend: &Self::Backend,
        ready: Ready,
        channel: UpdateChannel,
    ) {
        kind::install_ready(coordinator, backend, ready, channel);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::super::{
        ATTACHED, Attached, PREFS, Sparkle, channel_switched, default_string, deliver_outcome,
        remember_offer, set_default_string,
    };
    use super::*;
    use crate::linux_update_kind::{
        FOUND, Found, InstallKind, PackageManager, RELAUNCH, RpmRepositories, UpdateNotice,
        finish_install, installed_awaiting_relaunch, present_with, shows_steps, take_relaunch,
    };
    use crate::updater::{self, SwitchEvent, current_channel, set_pending};
    use crate::windows_updates::Prefs;

    use crate::relaunch::names_data_dir;

    static RELAUNCH_TESTS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    fn deliver(
        backend: &Backend,
        channel: UpdateChannel,
        session_id: u64,
        install: Install,
        session: updates::Session,
    ) {
        deliver_outcome::<LinuxDriver>(backend, channel, session_id, install, session);
    }

    fn keep_offer(
        channel: UpdateChannel,
        install: Install,
        offer: updates::Offer,
        downloaded: bool,
    ) {
        remember_offer::<LinuxDriver>(channel, install, &offer, downloaded);
    }

    fn notice(manager: Option<PackageManager>) -> UpdateNotice {
        UpdateNotice {
            message: "You have Ardia 0.2.51.".to_owned(),
            manager,
            ..kind::offer(
                &InstallKind::AppImage,
                PackageManager::Package,
                RpmRepositories::NONE,
                "0.2.51",
                "0.2.99",
                "0.2.99",
            )
        }
    }

    #[test]
    fn a_managed_offer_is_counted_only_when_its_alert_opens_under_the_check_consent() {
        let _started = crate::telemetry::test_client::start_isolated(true);
        let consent = telemetry::consent_now();
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut answers: Vec<Box<dyn FnMut(usize)>> = Vec::new();
        let carried = telemetry::counts::counting_under(consent.clone(), crate::counted::carried);
        telemetry::counts::counting_under(None, || {
            assert!(!present_with(
                notice(Some(PackageManager::Rpm)),
                carried.clone(),
                |_| Ok(()),
                |_, _| Err(anyhow::anyhow!("no display"))
            ));
            for (manager, choice) in [
                (PackageManager::Rpm, 0),
                (PackageManager::Rpm, 1),
                (PackageManager::Pacman, 0),
                (PackageManager::Pacman, 1),
                (PackageManager::Nix, 0),
            ] {
                let opened = opened.clone();
                assert!(present_with(
                    notice(Some(manager)),
                    carried.clone(),
                    move |url| {
                        opened.borrow_mut().push(url.to_owned());
                        Ok(())
                    },
                    |alert, answer| {
                        assert_eq!((alert.buttons.len(), alert.cancel), (2, 1));
                        answers.push(answer);
                        Ok(())
                    },
                ));
                assert!(present_with(
                    notice(Some(PackageManager::Rpm)),
                    carried.clone(),
                    |_| Ok(()),
                    |_, _| panic!("a second alert opened while one was up"),
                ));
                (answers.last_mut().unwrap())(choice);
            }
        });
        assert_eq!(
            *opened.borrow(),
            [
                kind::release_page("0.2.99"),
                kind::ARCH_INSTRUCTIONS.to_owned(),
                kind::NIX_INSTRUCTIONS.to_owned()
            ]
        );
        let counts = telemetry::counts::take(consent.as_ref());
        let field = |name: &str| {
            counts
                .get(name)
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
        };
        assert_eq!(field("linux_update_offers_rpm"), 2, "{counts:?}");
        assert_eq!(field("linux_update_release_page_opens"), 1, "{counts:?}");
        assert_eq!(field("linux_update_offers_pacman"), 2, "{counts:?}");
        assert_eq!(
            field("linux_update_arch_instructions_opens"),
            1,
            "{counts:?}"
        );
        assert_eq!(field("linux_update_offers_nix"), 1, "{counts:?}");
        assert_eq!(
            field("linux_update_nix_instructions_opens"),
            1,
            "{counts:?}"
        );
        assert_eq!(field("linux_update_notices_dismissed"), 2, "{counts:?}");
    }

    #[test]
    fn an_offer_from_the_channel_left_is_dropped_on_a_switch() {
        let _serial = RELAUNCH_TESTS.lock();
        set_pending(None);
        keep_offer(
            UpdateChannel::Nightly,
            Install {
                kind: InstallKind::Managed,
                manager: PackageManager::Rpm,
                repositories: RpmRepositories::NONE,
            },
            updates::Offer {
                version: "0.2.99-nightly.1".to_owned(),
                manifest: Vec::new(),
                signature: Vec::new(),
                package: None,
            },
            false,
        );
        assert!(updater::pending_update().is_some());
        channel_switched(UpdateChannel::Nightly);
        assert!(updater::pending_update().is_some());
        channel_switched(UpdateChannel::Stable);
        assert_eq!(updater::pending_update(), None);
        assert!(FOUND.with(|found| found.borrow().is_none()));
    }

    fn backend_in(lib: &std::path::Path, downloads: &std::path::Path) -> Backend {
        Backend::new(
            updates::Feed::release(),
            Some(lib.to_path_buf()),
            updates::helper_env(|_| None),
            downloads.to_path_buf(),
            crate::net::stub::StubTransport::new(Box::new(|_, _, _| crate::net::Reply::default())),
        )
    }

    fn ready_in(downloads: &std::path::Path) -> Ready {
        let folder = downloads.join("0.2.99");
        std::fs::create_dir_all(&folder).unwrap();
        Ready {
            offer: updates::Offer {
                version: "0.2.99".to_owned(),
                manifest: Vec::new(),
                signature: Vec::new(),
                package: None,
            },
            kind: update_core::PackageKind::Deb,
            folder,
        }
    }

    #[test]
    fn update_shows_steps_only_for_an_install_whose_kind_was_read() {
        let found = |kind| Found {
            channel: UpdateChannel::Stable,
            install: Install {
                kind,
                manager: PackageManager::Rpm,
                repositories: RpmRepositories::NONE,
            },
            offer: updates::Offer {
                version: "0.2.99".to_owned(),
                manifest: Vec::new(),
                signature: Vec::new(),
                package: None,
            },
        };
        assert!(shows_steps(
            &found(InstallKind::Managed),
            UpdateChannel::Stable
        ));
        assert!(!shows_steps(
            &found(InstallKind::Managed),
            UpdateChannel::Nightly
        ));
        for (kind, shows) in [
            (InstallKind::Unsupported("notRoot".to_owned()), true),
            (InstallKind::HelperFailed, false),
            (InstallKind::no_helper(), false),
        ] {
            assert_eq!(
                shows_steps(&found(kind.clone()), UpdateChannel::Stable),
                shows,
                "{kind:?}: an answer that can change is read again instead"
            );
        }
    }

    #[test]
    fn the_relaunch_names_the_data_folder_only_when_the_launch_did() {
        let launched = |scratch, data_dir_from_env| crate::coordinator::CoordinatorConfig {
            scratch,
            data_dir_from_env,
            ..crate::coordinator::CoordinatorConfig::default()
        };
        assert!(
            !names_data_dir(&launched(false, false)),
            "the default folder, or --data-dir over ARDIA_DATA_DIR naming it"
        );
        assert!(
            names_data_dir(&launched(false, true)),
            "ARDIA_DATA_DIR naming the default folder"
        );
        assert!(
            names_data_dir(&launched(true, false)),
            "a scratch folder from --data-dir"
        );
    }

    fn pending_downloaded() -> Option<bool> {
        updater::pending_update().map(|pending| pending.downloaded)
    }

    #[test]
    fn an_install_relaunches_only_through_the_quit_it_asked_for_and_failures_keep_the_right_state()
    {
        let _serial = RELAUNCH_TESTS.lock();
        use std::os::unix::fs::PermissionsExt;
        let lib = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let launcher = lib.path().join(updates::LAUNCHER);
        std::fs::write(&launcher, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        ATTACHED.with(|attached| {
            *attached.borrow_mut() = Some(Attached {
                coordinator: Weak::new(),
                data_dir: Some(data.path().to_path_buf()),
                scratch: false,
                named_data_dir: true,
                relaunch_flags: Default::default(),
                background: true,
            })
        });
        let downloads = data.path().join(updates::DOWNLOADS_FOLDER);
        let backend = backend_in(lib.path(), &downloads);
        *RELAUNCH.lock() = None;
        set_pending(None);

        finish_install(
            &backend,
            ready_in(&downloads),
            current_channel(),
            updates::Installed::Failed("cancelled"),
        );
        assert_eq!(
            pending_downloaded(),
            None,
            "a dismissed password prompt changes nothing"
        );
        assert!(!installed_awaiting_relaunch());

        finish_install(
            &backend,
            ready_in(&downloads),
            current_channel(),
            updates::Installed::Failed("checksum"),
        );
        assert_eq!(
            pending_downloaded(),
            Some(false),
            "a thrown-away download leaves the offer to download again"
        );
        let mut switch_after_discard = updater::SwitchCheck::default();
        switch_after_discard.handle(SwitchEvent::Ready {
            channel: current_channel(),
            version: Some("0.2.99".into()),
        });
        for event in updater::NOTED.with(|noted| std::mem::take(&mut *noted.borrow_mut())) {
            switch_after_discard.handle(event);
        }
        assert_eq!(switch_after_discard.report(), None);

        finish_install(
            &backend,
            ready_in(&downloads),
            current_channel(),
            updates::Installed::Failed("missing"),
        );
        assert_eq!(
            pending_downloaded(),
            Some(false),
            "a download the helper couldn't read is checked again"
        );
        assert!(
            downloads.join("0.2.99").exists(),
            "its files are kept for that check"
        );

        finish_install(
            &backend,
            ready_in(&downloads),
            current_channel(),
            updates::Installed::Done,
        );
        assert_eq!(
            pending_downloaded(),
            Some(true),
            "an installed update keeps the button lit until Ardia relaunches"
        );
        assert!(installed_awaiting_relaunch());
        channel_switched(UpdateChannel::Nightly);
        channel_switched(UpdateChannel::Stable);
        assert_eq!(
            pending_downloaded(),
            Some(true),
            "a channel switch doesn't hide an update that's already installed"
        );
        let sparkle = Sparkle::from_backend(backend.clone());
        assert!(sparkle.install());
        assert!(
            !backend.busy(),
            "Update after an install only asks to quit again"
        );
        sparkle.check_in_background();
        assert!(
            !backend.busy(),
            "no check runs while an installed update waits"
        );

        assert!(
            take_relaunch(false).is_none(),
            "another quit doesn't relaunch"
        );
        let relaunch = take_relaunch(true).expect("the quit to relaunch takes it");
        assert_eq!(relaunch.program, launcher);
        assert!(take_relaunch(true).is_none());
        let (lifeline, _keep) = std::io::pipe().unwrap();
        let command = relaunch.waiter(lifeline);
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&(
            crate::cli::DATA_DIR_ENV.to_owned(),
            Some(data.path().display().to_string())
        )));
        assert!(envs.contains(&(crate::cli::BACKGROUND_ENV.to_owned(), Some("1".to_owned()))));
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&launcher.display().to_string()), "{args:?}");

        finish_install(
            &backend,
            ready_in(&downloads),
            current_channel(),
            updates::Installed::Failed("notNewer"),
        );
        assert!(
            installed_awaiting_relaunch(),
            "an update already on disk relaunches instead of failing"
        );
        *RELAUNCH.lock() = None;
        ATTACHED.with(|attached| *attached.borrow_mut() = None);
        set_pending(None);
    }

    #[test]
    fn obsolete_session_deliver_does_not_clear_newer_sessions_install_request_or_pending() {
        let _serial = RELAUNCH_TESTS.lock();
        let lib = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let backend = backend_in(lib.path(), downloads.path());
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let started = backend.begin_with_progress(
            UpdateChannel::Stable,
            false,
            |_, _, _| {},
            move |session, _, _| {
                let _ = done_tx.send(session);
            },
        );
        let session_a = started.expect("session A started");
        assert_eq!(done_rx.recv().unwrap(), session_a);
        let (done_b_tx, done_b_rx) = std::sync::mpsc::channel();
        let session_b = backend
            .begin_with_progress(
                UpdateChannel::Stable,
                false,
                |_, _, _| {},
                move |session, _, _| {
                    let _ = done_b_tx.send(session);
                },
            )
            .expect("session B started");
        assert_eq!(done_b_rx.recv().unwrap(), session_b);
        assert_ne!(session_a, session_b);
        assert_eq!(backend.current_session(), session_b);

        let install = Install {
            kind: InstallKind::Managed,
            manager: PackageManager::Rpm,
            repositories: RpmRepositories::NONE,
        };
        let offer = updates::Offer {
            version: "0.2.99".to_owned(),
            manifest: Vec::new(),
            signature: Vec::new(),
            package: None,
        };
        let downloading = ui::host::PendingUpdate::downloading("0.2.100", 50, Some(100));
        set_pending(Some(downloading.clone()));
        updater::set_install_when_ready_for(Some(session_b));

        deliver(
            &backend,
            current_channel(),
            session_a,
            install.clone(),
            updates::Session::Found(offer),
        );
        deliver(
            &backend,
            current_channel(),
            session_a,
            install.clone(),
            updates::Session::UpToDate {
                newer_than_latest: false,
            },
        );
        deliver(
            &backend,
            current_channel(),
            session_a,
            install,
            updates::Session::Failed(crate::windows_updates::Failure::Status(503)),
        );
        assert_eq!(updater::pending_update(), Some(downloading));
        assert!(updater::install_when_ready());
        assert!(updater::take_install_when_ready_for(Some(session_b)));

        updater::clear_install_when_ready();
        set_pending(None);
    }

    #[test]
    fn manual_recheck_transfers_install_request_to_replacement_session() {
        let _serial = RELAUNCH_TESTS.lock();
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
        let lib = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let backend = backend_in(lib.path(), downloads.path());
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let session_a = backend
            .begin_with_progress(
                UpdateChannel::Stable,
                false,
                |_, _, _| {},
                move |session, _, _| {
                    let _ = done_tx.send(session);
                },
            )
            .expect("session A started");
        assert_eq!(done_rx.recv().unwrap(), session_a);
        assert_eq!(backend.current_session(), session_a);

        set_pending(Some(ui::host::PendingUpdate::downloading(
            "0.2.99",
            50,
            Some(100),
        )));
        updater::set_install_when_ready_for(Some(session_a));

        let sparkle = Sparkle::from_backend(backend.clone());
        sparkle.check();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while backend.busy() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!backend.busy());
        let session_b = backend.current_session();
        assert_ne!(session_b, session_a);

        let install = Install {
            kind: InstallKind::Managed,
            manager: PackageManager::Rpm,
            repositories: RpmRepositories::NONE,
        };
        deliver(
            &backend,
            current_channel(),
            session_a,
            install,
            updates::Session::Ready(ready_in(downloads.path())),
        );
        assert!(updater::install_when_ready_for(Some(session_b)));
        assert!(updater::take_install_when_ready_for(Some(session_b)));
        assert!(!updater::install_when_ready());

        updater::NOTED.with(|noted| noted.borrow_mut().clear());
        set_pending(None);
    }

    #[test]
    fn ready_delivery_settles_scheduled_check_before_auto_install() {
        let _serial = RELAUNCH_TESTS.lock();
        updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
        let lib = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let downloads = data.path().join(updates::DOWNLOADS_FOLDER);
        let backend = backend_in(lib.path(), &downloads);
        PREFS.with(|prefs| {
            *prefs.borrow_mut() = Some(Prefs::open(Some(data.path().join(updates::PREFS_FILE))));
        });
        set_default_string(updater::FAILURES_DEFAULTS_KEY, "3");

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let session_a = backend
            .begin_with_progress(
                UpdateChannel::Stable,
                false,
                |_, _, _| {},
                move |session, _, _| {
                    let _ = done_tx.send(session);
                },
            )
            .expect("session A started");
        assert_eq!(done_rx.recv().unwrap(), session_a);

        let mut updater_instance = updater::Updater::new(true, true);
        updater_instance.sparkle = Some(Sparkle::from_backend(backend.clone()));
        updater_instance.scheduled_check = Some(crate::update_cadence::Cadence::Normal);
        updater::UPDATER.with(|slot| *slot.borrow_mut() = Some(updater_instance));
        updater::NOTED.with(|noted| noted.borrow_mut().clear());
        updater::set_install_when_ready_for(Some(session_a));

        let install = Install {
            kind: InstallKind::Managed,
            manager: PackageManager::Rpm,
            repositories: RpmRepositories::NONE,
        };
        deliver(
            &backend,
            current_channel(),
            session_a,
            install,
            updates::Session::Ready(ready_in(&downloads)),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while backend.busy() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(backend.current_session(), session_a);
        assert_eq!(
            default_string(updater::FAILURES_DEFAULTS_KEY).as_deref(),
            Some("0")
        );
        updater::UPDATER.with(|slot| {
            assert_eq!(slot.borrow().as_ref().unwrap().scheduled_check, None);
            *slot.borrow_mut() = None;
        });
        PREFS.with(|prefs| *prefs.borrow_mut() = None);
        updater::NOTED.with(|noted| noted.borrow_mut().clear());
        updater::clear_install_when_ready();
        set_pending(None);
    }

    struct Running {
        app: Arc<AppCoordinator>,
        backend: Backend,
        lib: tempfile::TempDir,
        _data: tempfile::TempDir,
    }

    impl Running {
        fn start(
            staged: Option<&str>,
            answer: impl Fn(&str) -> crate::net::Reply + Send + Sync + 'static,
        ) -> Self {
            let lib = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            updates::tests::helper_script(
                lib.path(),
                &format!(
                    "[ \"$1\" = kind ] && echo appimage && exit\nbasename \"$2\" > '{0}.new'\nmv '{0}.new' '{0}'\necho 'failed busy'",
                    lib.path().join("installed").display()
                ),
            );
            let app = super::super::tests::test_coordinator_in(data.path().to_path_buf(), false);
            app.set_waker(|| {});
            app.start();
            super::super::attach_desktop(&app);
            let downloads = data.path().join(updates::DOWNLOADS_FOLDER);
            let backend = Backend::new(
                updates::tests::feed(),
                Some(lib.path().to_path_buf()),
                updates::helper_env(|_| None),
                downloads.clone(),
                crate::net::stub::StubTransport::new(Box::new(move |_, url, _| answer(url))),
            );
            updater::CHANNEL.with(|channel| channel.set(UpdateChannel::Stable));
            set_default_string(updater::CHANNEL_DEFAULTS_KEY, "stable");
            if let Some(version) = staged {
                let mut ready = ready_in(&downloads);
                ready.kind = update_core::PackageKind::AppImage;
                ready.offer.version = version.to_owned();
                ready.folder = downloads.join(version);
                backend.worker.0.lock().ready = Some((UpdateChannel::Stable, ready));
                set_pending(Some(ui::host::PendingUpdate::ready(version)));
            }
            let mut running = updater::Updater::new(true, true);
            running.sparkle = Some(Sparkle::from_backend(backend.clone()));
            updater::UPDATER.with(|slot| *slot.borrow_mut() = Some(running));
            Self {
                app,
                backend,
                lib,
                _data: data,
            }
        }

        fn ask(&self, command: ui::host::UpdateCommand) {
            updater::command(true, true, command);
        }

        fn installed(&self) -> Option<String> {
            let version = std::fs::read_to_string(self.lib.path().join("installed")).ok()?;
            Some(version.trim().split('+').next()?.to_owned())
        }

        fn notices(&self) -> Vec<String> {
            use crate::coordinator::ShellEffect;
            let effects = self.app.take_effects().into_iter();
            effects
                .filter_map(|effect| match effect {
                    ShellEffect::Platform(crate::shell::PlatformEffect::UpdateNotice(it, _)) => {
                        Some(it.message)
                    }
                    _ => None,
                })
                .collect()
        }

        fn reaches(&self, done: impl Fn() -> bool) -> bool {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while !done() && std::time::Instant::now() < deadline {
                self.app.pump();
                std::thread::sleep(Duration::from_millis(5));
            }
            done()
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                let ended = self.reaches(|| {
                    self.backend.active_session().is_none() && !self.backend.undelivered()
                });
                assert!(ended, "a check outlived its test");
            }
            updater::UPDATER.with(|slot| *slot.borrow_mut() = None);
            updater::NOTED.with(|noted| noted.borrow_mut().clear());
            updater::clear_install_when_ready();
            kind::clear_found();
            set_pending(None);
            ATTACHED.with(|attached| *attached.borrow_mut() = None);
            PREFS.with(|prefs| *prefs.borrow_mut() = None);
        }
    }

    #[test]
    fn a_click_after_a_switch_away_and_back_installs_before_the_waiting_check() {
        use ui::host::UpdateCommand::{Install, SetChannel};
        let _serial = RELAUNCH_TESTS.lock();
        for (package, installs) in [("intact", "9.9.9"), ("broken", "0.2.99")] {
            let appimage = update_core::PackageKind::AppImage;
            let mut files = updates::tests::release("9.9.9", &[(appimage, b"intact")]);
            files.last_mut().unwrap().1.body = package.into();
            let release = updates::tests::with_appcast(&[("9.9.9", false)], files);
            let download: Arc<parking_lot::Mutex<()>> = Arc::default();
            let held = download.clone();
            let run = Running::start(Some("0.2.99"), move |url| {
                let _arrives = url.ends_with(appimage.name()).then(|| held.lock());
                (release.handler)("GET", url, None)
            });
            let downloading = || updater::pending_update().is_some_and(|it| it.in_progress());
            let arrives = download.lock();
            updater::with(true, true, |updater| {
                updater.sparkle.as_ref().unwrap().check()
            });
            assert!(run.reaches(downloading));
            run.ask(SetChannel(UpdateChannel::Nightly));
            run.ask(SetChannel(UpdateChannel::Stable));
            assert!(!downloading());
            super::super::progress::deliver_desktop_progress(
                run.backend.active_session(),
                1,
                UpdateChannel::Stable,
                "9.9.9".to_owned(),
                1,
                6,
            );
            assert!(downloading());
            run.ask(Install);
            drop(arrives);
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while run.backend.busy() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(run.backend.undelivered(), "{package}");
            updater::retry_switch();
            assert!(run.reaches(|| run.installed().is_some()), "{package}");
            assert_eq!(run.installed().as_deref(), Some(installs));
            let checked = run.reaches(|| {
                updater::retry_switch();
                run.backend.current_session() == 2
            });
            assert!(checked, "the switch still gets its own check");
        }
    }

    #[test]
    fn a_clicked_update_that_fails_keeps_the_button_and_says_why() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use ui::host::UpdateCommand;
        let _serial = RELAUNCH_TESTS.lock();
        let appimage = update_core::PackageKind::AppImage;
        let appcast = updates::tests::feed().appcast_url().to_owned();
        for (breaks, status, body, reason) in [
            (
                appimage.name().to_owned(),
                500,
                &b""[..],
                "The download failed (status 500).",
            ),
            (
                appimage.name().to_owned(),
                200,
                &b"broken"[..],
                "The download didn't match the signed release.",
            ),
            (appcast, 503, &b""[..], "The server answered 503."),
        ] {
            let files = updates::tests::release("9.9.9", &[(appimage, b"intact")]);
            let release = updates::tests::with_appcast(&[("9.9.9", false)], files);
            let downloads = breaks == appimage.name();
            let broken = Arc::new(AtomicBool::new(false));
            let breaking = broken.clone();
            let served = Arc::new(AtomicBool::new(false));
            let replied = served.clone();
            let answering: Arc<parking_lot::Mutex<()>> = Arc::default();
            let held = answering.clone();
            let run = Running::start(None, move |url| {
                if breaking.load(Ordering::SeqCst) && url.ends_with(&breaks) {
                    let _arrives = held.lock();
                    replied.store(true, Ordering::SeqCst);
                    return crate::net::Reply {
                        status,
                        body: body.to_vec(),
                        ..Default::default()
                    };
                }
                (release.handler)("GET", url, None)
            });
            let check = || {
                updater::with(true, true, |updater| {
                    updater.sparkle.as_ref().unwrap().check_in_background()
                })
            };
            let delivered = || {
                served.load(Ordering::SeqCst)
                    && run.backend.active_session().is_none()
                    && !run.backend.undelivered()
                    && !run.backend.lost()
            };
            super::super::set_default_bool(AUTOMATIC_DOWNLOADS_KEY, false);
            check();
            assert!(run.reaches(|| pending_downloaded() == Some(false)));
            let offered = updater::pending_update();

            broken.store(true, Ordering::SeqCst);
            let arrives = answering.lock();
            run.ask(UpdateCommand::Install);
            let downloading = || updater::pending_update().is_some_and(|it| it.in_progress());
            assert!(!downloads || run.reaches(downloading), "{reason}");
            drop(arrives);
            assert!(run.reaches(delivered), "{reason}");
            assert_eq!(updater::pending_update(), offered, "{reason}");
            assert!(!updater::install_when_ready(), "{reason}");
            assert_eq!(run.installed(), None, "{reason}");
            let told = run.notices();
            assert_eq!(told.len(), 1, "{reason} {told:?}");
            assert!(told[0].starts_with(reason), "{told:?}");
            assert!(told[0].contains("Choose Update to try again"), "{told:?}");

            served.store(false, Ordering::SeqCst);
            super::super::set_default_bool(AUTOMATIC_DOWNLOADS_KEY, true);
            check();
            assert!(run.reaches(delivered), "{reason}");
            assert!(run.notices().is_empty(), "a background failure is quiet");
        }
    }

    #[test]
    fn a_click_on_a_shown_offer_asks_a_helper_that_can_run_again() {
        use ui::host::UpdateCommand;
        let _serial = RELAUNCH_TESTS.lock();
        let appimage = update_core::PackageKind::AppImage;
        let files = updates::tests::release("9.9.9", &[(appimage, b"intact")]);
        let release = updates::tests::with_appcast(&[("9.9.9", false)], files);
        let run = Running::start(None, move |url| (release.handler)("GET", url, None));
        let helper = run.lib.path().join(kind::HELPER_NAME);
        ::fs::fs_modes::set_mode(&helper, 0o644).unwrap();
        updater::with(true, true, |updater| {
            updater.sparkle.as_ref().unwrap().check()
        });
        assert!(run.reaches(|| pending_downloaded() == Some(false)));
        assert!(run.notices().is_empty());

        run.ask(UpdateCommand::Install);
        let told = RefCell::new(Vec::new());
        assert!(run.reaches(|| {
            told.borrow_mut().extend(run.notices());
            !told.borrow().is_empty()
        }));
        assert!(told.borrow()[0].contains("can't install updates by itself"));
        assert_eq!(run.installed(), None);

        ::fs::fs_modes::set_mode(&helper, 0o755).unwrap();
        run.ask(UpdateCommand::Install);
        assert!(run.reaches(|| run.installed().is_some()));
        assert_eq!(run.installed().as_deref(), Some("9.9.9"));
    }

    #[test]
    fn an_install_that_cant_start_is_told() {
        let _serial = RELAUNCH_TESTS.lock();
        let _started = crate::telemetry::test_client::start_isolated(true);
        let run = Running::start(Some("0.2.99"), |_| crate::net::Reply::default());
        let ready = run.backend.ready(UpdateChannel::Stable).unwrap();
        assert!(
            run.backend
                .worker
                .start_install_with("held", || {}, |_| Ok(()))
        );
        kind::install_ready(
            Arc::downgrade(&run.app),
            &run.backend,
            ready,
            UpdateChannel::Stable,
        );
        let counts = telemetry::counts::take(telemetry::consent_now().as_ref());
        assert_eq!(
            counts
                .get("linux_update_install_failures")
                .and_then(serde_json::Value::as_u64),
            Some(1)
        );
    }

    #[test]
    fn a_click_on_a_ready_button_ends_in_time_even_when_its_package_was_just_dropped() {
        use ui::host::{PendingUpdate, UpdateCommand};
        let _serial = RELAUNCH_TESTS.lock();
        let silence: Arc<parking_lot::Mutex<()>> = Arc::default();
        let unanswered = silence.lock();
        let held = silence.clone();
        let nothing_newer = updates::tests::with_appcast(&[("0.2.1", false)], Vec::new());
        let feeds = std::sync::atomic::AtomicU32::new(0);
        let appcast = updates::tests::feed().appcast_url().to_owned();
        let run = Running::start(Some("0.2.99"), move |url| {
            if url == appcast && feeds.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 {
                drop(held.lock());
            }
            (nothing_newer.handler)("GET", url, None)
        });
        super::super::set_default_bool(AUTOMATIC_DOWNLOADS_KEY, false);
        updater::with(true, true, |updater| {
            updater.sparkle.as_ref().unwrap().check_in_background()
        });
        while run.backend.busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(run.backend.ready(UpdateChannel::Stable).is_none());
        assert_eq!(pending_downloaded(), Some(true));
        run.ask(UpdateCommand::Install);
        assert_eq!(run.backend.active_session(), Some(2));
        assert!(run.reaches(|| updater::pending_update().is_none()));
        assert!(!run.backend.busy() && !updater::install_when_ready());

        set_pending(Some(PendingUpdate::available("0.2.99")));
        run.ask(UpdateCommand::Install);
        assert_eq!(run.backend.active_session(), Some(3));
        assert_eq!(
            run.backend.worker.read_until(),
            None,
            "with nothing downloaded there is no package to fall back to"
        );
        drop(unanswered);
    }
}
