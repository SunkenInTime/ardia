use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use base64::Engine as _;
use serde_json::Value;
use ui::host::UpdateChannel;

use super::progress::DesktopLabels;
use super::{
    AUTOMATIC_CHECKS_KEY, DesktopUpdateDriver, attached_coordinator, data_dir, default_string,
    drop_offer, held_update_dropped_with, later, later_on, set_default_string, with_prefs,
};
use crate::coordinator::AppCoordinator;
use crate::net::Transport;
use crate::updater::{self, Updater};
use crate::windows_updates::{self as updates, Backend, Failure, Install, Offer};

pub(crate) const INSTALL_FAILED_KEY: &str = "ACUpdateInstallFailedBuild";
const INSTALL_RETRY_AFTER: Duration = Duration::from_secs(60);

const LABELS: DesktopLabels = DesktopLabels {
    platform: "Windows",
    downloads: "windows_update_downloads",
    download_failures: "windows_update_download_failures",
    check_failures: "windows_update_check_failures",
    checks: "windows_update_checks",
};

thread_local! {
    static INSTALL: RefCell<Option<Option<Install>>> = const { RefCell::new(None) };
    static OFFERED: Cell<Option<(UpdateChannel, u64)>> = const { Cell::new(None) };
    static INSTALLING: Cell<bool> = const { Cell::new(false) };
}

fn install() -> Option<Install> {
    INSTALL.with(|slot| {
        slot.borrow_mut()
            .get_or_insert_with(updates::read_current_install)
            .clone()
    })
}

fn peek_install() -> Option<Install> {
    INSTALL
        .with(|slot| slot.borrow().clone())
        .unwrap_or_else(updates::read_current_install)
}

fn noted_update() -> Option<(u64, u64)> {
    let note = default_string(INSTALL_FAILED_KEY)?;
    let (from, to) = note.split_once(" to ")?;
    Some((from.parse().ok()?, to.parse().ok()?))
}

fn feed() -> updates::Feed {
    updates::Feed::release(Updater::feed_override())
}

fn drop_offer_if(drops: impl FnOnce(UpdateChannel, u64) -> bool) {
    if OFFERED
        .with(Cell::get)
        .is_some_and(|(channel, build)| drops(channel, build))
    {
        drop_offer::<WindowsDriver>();
        updater::settle_now();
        updater::notify_updates();
    }
}

pub(crate) fn held_for_quit(
    backend: &Backend,
    channel: UpdateChannel,
    build: u64,
    held: Result<updates::Held, updates::Failure>,
) {
    match held {
        Ok(held) => {
            log::info!(
                "[updater] build {} is verified and held; it installs once Ardia has quit",
                held.ready().offer.build
            );
            let kept = attached_coordinator().upgrade().is_some_and(|coordinator| {
                coordinator.hold_update_for_quit(held, updater::current_channel())
            });
            if kept {
                later(
                    INSTALL_RETRY_AFTER,
                    held_update_dropped_with::<WindowsDriver>,
                );
            } else {
                held_update_dropped_with::<WindowsDriver>();
            }
        }
        Err(failure) => {
            held_update_dropped_with::<WindowsDriver>();
            backend.forget_ready_of(channel, build);
            if channel != updater::current_channel() {
                log::info!(
                    "[updater] a {} update that no longer applies failed its check: {}",
                    updater::channel_name(channel),
                    failure.describe()
                );
            } else {
                telemetry::counts::count("windows_update_install_failures");
                log::warn!(
                    "[updater] the Windows update didn't install: {}",
                    failure.describe()
                );
                drop_offer_if(|offered_on, offered| offered_on == channel && offered == build);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn attach_for_test(data_dir: Option<PathBuf>, install: Option<Install>) {
    super::set_attached_for_test(data_dir);
    INSTALL.with(|slot| *slot.borrow_mut() = Some(install));
}

#[cfg(test)]
pub(crate) fn deliver(
    backend: &Backend,
    channel: UpdateChannel,
    session_id: u64,
    session: updates::Session,
) {
    use crate::updater::lifecycle::UpdateInstaller as _;
    let install = backend.installer.install();
    super::deliver_outcome::<WindowsDriver>(backend, channel, session_id, install, session);
}

pub(super) use WindowsDriver as ActiveDriver;

pub(crate) struct WindowsDriver;

impl crate::windows_updates::TellsClickFailure for Backend {
    fn tell_click_failed(&self, failure: &Failure, offered: bool) {
        let notice = updates::fetch_failure_notice(failure, offered);
        if let Some(coordinator) = attached_coordinator().upgrade() {
            coordinator.tell_update_notice(notice);
        }
    }
}

impl DesktopUpdateDriver for WindowsDriver {
    type Backend = Backend;

    const AUTOMATIC_DOWNLOADS_PREF: &'static str = AUTOMATIC_CHECKS_KEY;
    const LABELS: DesktopLabels = LABELS;

    fn available() -> bool {
        data_dir().is_some() && peek_install().is_some()
    }

    fn start_backend(downloads: PathBuf, transport: Arc<dyn Transport>) -> Option<Self::Backend> {
        Some(Backend::new(install()?, feed(), downloads, transport))
    }

    fn info_string(key: &str, peek: bool) -> Option<String> {
        let refused_override = Updater::feed_override()
            .is_some_and(|feed| !update_core::is_valid_windows_published_under(&feed));
        if refused_override || data_dir().is_none() {
            return None;
        }
        let current = if peek { peek_install() } else { install() };
        current?;
        match key {
            "SUFeedURL" => Some(feed().base),
            "SUPublicEDKey" => Some(base64::engine::general_purpose::STANDARD.encode(feed().key)),
            _ => None,
        }
    }

    fn on_held_update_dropped() {
        INSTALLING.with(|installing| installing.set(false));
    }

    fn note_update_at_quit(build: u64) {
        if let Some(running) = install() {
            set_default_string(INSTALL_FAILED_KEY, &format!("{} to {build}", running.build));
        }
    }

    fn after_launch(coordinator: &AppCoordinator) {
        let installed = install().map_or(0, |install| install.build);
        let noted = noted_update();
        let failed = noted
            .filter(|(from, _)| *from == installed)
            .map(|(_, to)| to);
        let changed_since = noted.is_some() && failed.is_none();
        if default_string(INSTALL_FAILED_KEY).is_some() {
            with_prefs(|prefs| prefs.set(INSTALL_FAILED_KEY, Value::Null));
        }
        let blocked = data_dir()
            .and_then(|dir| {
                updates::take_blocked_note(&dir.join(updates::DOWNLOADS_FOLDER), installed)
            })
            .filter(|(build, _)| !changed_since && failed.is_none_or(|failed| failed <= *build));
        let notice = if let Some((build, code)) = blocked {
            log::info!("[updater] build {build} was refused before it changed anything ({code})");
            updates::blocked_notice(code)
        } else if let Some(build) = failed {
            log::info!(
                "[updater] the update to build {build} chosen when Ardia last quit didn't happen"
            );
            updates::install_failure_notice()
        } else {
            return;
        };
        coordinator.once_a_window_is_visible(|coordinator| {
            if !coordinator.show_update_notice(notice) {
                log::info!("[updater] no window to tell about the failed update");
            }
        });
    }

    fn on_channel_switched(channel: UpdateChannel) {
        if let Some(coordinator) = attached_coordinator().upgrade() {
            coordinator.drop_held_update_off_channel(channel);
        }
    }

    fn clear_offer() {
        OFFERED.with(|offered| offered.set(None));
    }

    fn has_offer_on_other_channel(current: UpdateChannel) -> bool {
        OFFERED
            .with(Cell::get)
            .is_some_and(|(channel, _)| channel != current)
    }

    fn record_offer(channel: UpdateChannel, _install: Install, offer: &Offer) {
        OFFERED.with(|offered| offered.set(Some((channel, offer.build))));
    }

    fn installing(_backend: &Self::Backend) -> bool {
        INSTALLING.with(Cell::get)
    }

    fn install_ready(
        coordinator: Weak<AppCoordinator>,
        backend: &Self::Backend,
        ready: updates::Ready,
        channel: UpdateChannel,
    ) {
        let (after, app) = (backend.clone(), coordinator.clone());
        if INSTALLING.with(|installing| installing.replace(true)) {
            return;
        }
        let started = crate::counted::thread_under(
            "windows-update-install",
            crate::counted::token(),
            move || {
                let build = ready.offer.build;
                let held = updates::hold(&ready, channel);
                later_on(&coordinator, Duration::ZERO, move || {
                    held_for_quit(&after, channel, build, held)
                });
            },
        );
        if let Err(problem) = started {
            INSTALLING.with(|installing| installing.set(false));
            log::warn!("[updater] couldn't check the Windows update before installing: {problem}");
            if let Some(app) = app.upgrade() {
                app.show_update_notice(updates::install_failure_notice());
            }
        }
    }
}
