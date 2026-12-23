use std::path::Path;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ardia_ui::host::UpdateChannel;

use super::{Failure, Held, note_block};

pub(crate) const START_LIMIT: Duration = Duration::from_secs(10);
pub(super) const INSTALLER_ARGS: [&str; 4] = [
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/relaunch=1",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitInstall {
    Started,
    Refused,
    Unanswered,
    SessionEnding,
}

pub(crate) fn answer_within<T: Send + 'static>(
    limit: Duration,
    start: impl FnOnce(&AtomicBool) -> T + Send + 'static,
) -> std::io::Result<Option<T>> {
    let gave_up = Arc::new(AtomicBool::new(false));
    let (answer, answered) = std::sync::mpsc::sync_channel(1);
    let late = Arc::clone(&gave_up);
    crate::counted::thread_under("ardia-next-start", crate::counted::token(), move || {
        let _ = answer.send(start(&late));
    })?;
    let answer = answered.recv_timeout(limit).ok();
    gave_up.store(true, Ordering::Release);
    Ok(answer)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn start_or_retry<T>(
    gave_up: &AtomicBool,
    ways: [u32; 2],
    mut start: impl FnMut(u32) -> std::io::Result<T>,
) -> std::io::Result<T> {
    let [first, second] = ways;
    start(first).or_else(|refused| {
        if gave_up.load(Ordering::Acquire) {
            Err(refused)
        } else {
            start(second)
        }
    })
}

pub fn install_after_saving(held: Held, session_ending: impl FnOnce() -> bool) -> QuitInstall {
    let build = held.ready().offer.build;
    if session_ending() {
        log::info!("[updater] the held update waits for the next quit");
        return QuitInstall::SessionEnding;
    }
    let installer = held.ready().path.clone();
    let failure = match answer_within(START_LIMIT, move |gave_up| held.run(gave_up)) {
        Ok(Some(Ok(()))) => {
            log::info!("[updater] started the installer for build {build} as Ardia quits");
            return QuitInstall::Started;
        }
        Ok(None) => {
            log::warn!(
                "[updater] Windows hadn't started the installer for build {build} after {START_LIMIT:?}, so Ardia ends without waiting for it"
            );
            return QuitInstall::Unanswered;
        }
        Ok(Some(Err(failure))) => failure,
        Err(problem) => Failure::Launch(problem.to_string()),
    };
    log::warn!(
        "[updater] the installer for build {build} didn't start: {}",
        failure.describe()
    );
    note_block(&installer, &failure);
    QuitInstall::Refused
}

pub enum HeldAtQuit {
    Nothing,
    SessionEnding,
    Update(Held),
}

pub fn held_at_quit(
    app: &crate::coordinator::AppCoordinator,
    session_ending: impl FnOnce() -> bool,
    channel: UpdateChannel,
) -> HeldAtQuit {
    if session_ending() {
        if app.disarm_held_update("Windows is ending the session") {
            log::info!("[updater] the held update waits for the next quit");
        }
        return HeldAtQuit::SessionEnding;
    }
    match app.take_update_for_committed_quit(channel) {
        Some(held) => {
            crate::updater::note_update_at_quit(held.ready().offer.build);
            HeldAtQuit::Update(held)
        }
        None => HeldAtQuit::Nothing,
    }
}

pub fn reopens_after(install: QuitInstall, session_ending: impl FnOnce() -> bool) -> bool {
    install == QuitInstall::Refused && !session_ending()
}

#[cfg(windows)]
pub fn session_ending() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

#[cfg(not(windows))]
pub fn session_ending() -> bool {
    false
}

#[cfg(windows)]
pub(super) fn spawn_installer(
    path: &Path,
    args: &[&str],
    in_background: bool,
    gave_up: &AtomicBool,
) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_BREAKAWAY_FROM_JOB,
    };
    let priority = if in_background {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        0
    };
    let start = |flags: u32| {
        Command::new(path)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags | priority)
            .spawn()
    };
    start_or_retry(gave_up, [CREATE_BREAKAWAY_FROM_JOB, 0], start)
}

#[cfg(not(windows))]
pub(super) fn spawn_installer(
    _path: &Path,
    _args: &[&str],
    _in_background: bool,
    _gave_up: &AtomicBool,
) -> std::io::Result<Child> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the Windows installer runs only on Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installer_start_that_never_answers_ends_the_wait_and_forbids_a_second_try() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel();
        let answer = answer_within(Duration::from_millis(50), move |gave_up| {
            let _ = held.recv_timeout(Duration::from_secs(60));
            let mut tries = Vec::new();
            let _ = start_or_retry(gave_up, [1, 2], |way| {
                tries.push(way);
                Err::<(), _>(std::io::Error::other("refused"))
            });
            let _ = tell.send(tries);
        });
        assert!(matches!(answer, Ok(None)), "the quit goes on without it");
        release.send(()).unwrap();
        assert_eq!(
            told.recv_timeout(Duration::from_secs(60)).unwrap(),
            [1],
            "two installers never start at once"
        );
    }

    #[test]
    fn an_installer_start_is_tried_a_second_way_only_after_a_real_refusal() {
        for (first_works, expected) in [(true, vec![1]), (false, vec![1, 2])] {
            let mut tries = Vec::new();
            let started = start_or_retry(&AtomicBool::new(false), [1, 2], |way| {
                tries.push(way);
                if way == 2 || first_works {
                    Ok(())
                } else {
                    Err(std::io::Error::other("refused"))
                }
            });
            assert!(started.is_ok());
            assert_eq!(tries, expected);
        }
    }
}
