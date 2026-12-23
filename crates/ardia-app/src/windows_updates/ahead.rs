use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::at_quit::{INSTALLER_ARGS, session_ending};
use super::{Failure, Install, Offer, Ready, launch_failure, open_verified};
use crate::plugins::after_update::os::{self, Group};

const UNPACK_ARG: &str = "/prepare=1";
const READY_LIST: &str = r"Ardia.update\ready\ardia-ready-files.txt";
const UNPACK_FOLDER: &str = "unpack";
const UNPACK_DEADLINE: Duration = Duration::from_secs(5 * 60);
const UNPACK_POLL: Duration = Duration::from_millis(100);
const STOP_POLLS: u32 = 50;

static TRIED_BUILD: AtomicU64 = AtomicU64::new(0);

fn unpack_command(installer: &Path, temporary: &Path) -> Command {
    let mut command = Command::new(installer);
    command
        .args(INSTALLER_ARGS)
        .arg(UNPACK_ARG)
        .env("TEMP", temporary)
        .env("TMP", temporary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    os::prepare_with_low_priority(&mut command);
    command
}

fn stamp(install: &Install, offer: &Offer) -> String {
    format!("{} {}", offer.version, install.cpu.name())
}

fn unpacked(install: &Install, offer: &Offer) -> bool {
    std::fs::read_to_string(install.folder.join(READY_LIST))
        .is_ok_and(|list| list.lines().next() == Some(stamp(install, offer).as_str()))
}

fn remove_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::remove_dir(folder)
        .or_else(|_| std::fs::remove_dir_all(folder))
        .or_else(|error| match error.kind() {
            ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        })
}

fn ends_with_ardia(
    command: &mut Command,
    deadline: Duration,
    ardia_ends: impl Fn() -> bool,
) -> std::io::Result<bool> {
    let (mut child, group) = Group::adopt(command.spawn()?)?;
    group.start()?;
    let started = Instant::now();
    while !group.leader_exited() && started.elapsed() < deadline && !ardia_ends() {
        std::thread::sleep(UNPACK_POLL);
    }
    let finished = group.leader_exited();
    group.stop(true);
    let _ = child.wait();
    for _ in 0..STOP_POLLS {
        if group.members_left() == 0 {
            break;
        }
        std::thread::sleep(UNPACK_POLL);
    }
    Ok(finished)
}

fn first_try(tried: &AtomicU64, build: u64) -> bool {
    tried.swap(build, Ordering::Relaxed) != build
}

fn unpack(install: &Install, ready: &Ready) -> Result<bool, Failure> {
    if unpacked(install, &ready.offer) {
        return Ok(true);
    }
    if !first_try(&TRIED_BUILD, ready.offer.build) {
        return Ok(false);
    }
    let (folder, file, run_path) = open_verified(ready)?;
    let temporary = run_path.with_file_name(UNPACK_FOLDER);
    let finished = remove_folder(&temporary)
        .and_then(|()| std::fs::create_dir(&temporary))
        .and_then(|()| {
            ends_with_ardia(
                &mut unpack_command(&run_path, &temporary),
                UNPACK_DEADLINE,
                session_ending,
            )
        });
    if let Err(problem) = remove_folder(&temporary) {
        log::warn!("[updater] the installer's temporary files are still there: {problem}");
    }
    drop((folder, file));
    if !finished.map_err(|error| launch_failure(&error))? {
        log::warn!("[updater] the installer was stopped before it had unpacked the update");
    }
    Ok(unpacked(install, &ready.offer))
}

pub fn unpack_or_note(install: &Install, ready: &Ready) {
    let build = ready.offer.build;
    match unpack(install, ready) {
        Ok(true) => log::info!("[updater] build {build} is unpacked and waits for Ardia to quit"),
        Ok(false) => {
            log::info!(
                "[updater] build {build} wasn't unpacked ahead; it unpacks after Ardia quits"
            )
        }
        Err(failure) => log::warn!(
            "[updater] build {build} wasn't unpacked ahead: {}",
            failure.describe()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_updates::this_cpu;
    #[cfg(unix)]
    use std::io::Read;

    fn install_in(folder: &Path) -> Install {
        Install {
            folder: folder.to_path_buf(),
            version: "0.2.51".to_owned(),
            build: 7300,
            cpu: this_cpu(),
        }
    }

    fn offer(version: &str) -> Offer {
        Offer {
            version: version.to_owned(),
            build: 7400,
            url: String::new(),
            sha256: [0; 32],
            bytes: 1,
        }
    }

    #[test]
    fn an_installer_that_cant_unpack_ahead_waits_for_ardia_instead_of_closing_it() {
        let command = unpack_command(Path::new("setup"), Path::new("elsewhere"));
        let args: Vec<_> = command.get_args().collect();
        assert!(args.iter().any(|arg| *arg == "/relaunch=1"));
        assert_eq!(args.last().unwrap(), &UNPACK_ARG);
    }

    #[cfg(unix)]
    #[test]
    fn everything_the_installer_started_ends_when_ardia_ends_or_the_time_is_up() {
        for deadline in [Duration::from_secs(60), Duration::ZERO] {
            let folder = tempfile::tempdir().unwrap();
            let running = folder.path().join("running");
            let (mut open_while_alive, output) = std::io::pipe().unwrap();
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "sleep 60 & : > \"$0\"; wait"])
                .arg(&running)
                .stdout(output);
            os::prepare_with_low_priority(&mut command);
            let started = Instant::now();
            assert!(!ends_with_ardia(&mut command, deadline, || running.exists()).unwrap());
            drop(command);
            open_while_alive.read_to_end(&mut Vec::new()).unwrap();
            assert!(started.elapsed() < Duration::from_secs(50));
        }
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exit 7"]);
        os::prepare_with_low_priority(&mut command);
        assert!(ends_with_ardia(&mut command, Duration::from_secs(60), || false).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_temporary_folder_goes_without_the_files_behind_it() {
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("kept");
        std::fs::create_dir(&kept).unwrap();
        std::fs::write(kept.join("file"), "mine").unwrap();
        let temporary = folder.path().join(UNPACK_FOLDER);
        std::os::unix::fs::symlink(&kept, &temporary).unwrap();
        remove_folder(&temporary).unwrap();
        assert!(!temporary.exists() && kept.join("file").exists());
        remove_folder(&temporary).unwrap();
    }

    #[test]
    fn only_the_offered_version_for_this_cpu_counts_as_unpacked() {
        let folder = tempfile::tempdir().unwrap();
        let install = install_in(folder.path());
        assert!(!unpacked(&install, &offer("0.2.52")));
        let list = folder.path().join(READY_LIST);
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        let cpu = this_cpu().name();
        std::fs::write(&list, format!("0.2.52 {cpu}\r\n10|chrome.dll\r\n")).unwrap();
        assert!(unpacked(&install, &offer("0.2.52")));
        assert!(!unpacked(&install, &offer("0.2.53")));
        assert!(!unpacked(&install, &offer("0.2.5")));
        std::fs::write(&list, "0.2.52 other\r\n10|chrome.dll\r\n").unwrap();
        assert!(!unpacked(&install, &offer("0.2.52")));
        std::fs::write(&list, "").unwrap();
        assert!(!unpacked(&install, &offer("0.2.52")));
    }

    #[test]
    fn a_build_that_didnt_unpack_is_tried_once_until_another_is_offered() {
        let tried = AtomicU64::new(0);
        assert!(first_try(&tried, 7400));
        assert!(!first_try(&tried, 7400));
        assert!(first_try(&tried, 7500));
    }
}
