use std::io;
use std::path::Path;
use std::time::Duration;

const LONGEST_WAIT: Duration = Duration::from_secs(2);
const FIRST_PAUSE: Duration = Duration::from_millis(5);
const LONGEST_PAUSE: Duration = Duration::from_millis(200);

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    once_free(|| std::fs::rename(from, to))
}

pub fn once_free<T>(work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    once_free_with(work, held_for_a_moment, std::thread::sleep)
}

#[cfg(windows)]
fn held_for_a_moment(problem: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    };
    problem.raw_os_error().is_some_and(|code| {
        [
            ERROR_ACCESS_DENIED,
            ERROR_SHARING_VIOLATION,
            ERROR_LOCK_VIOLATION,
        ]
        .contains(&code.cast_unsigned())
    })
}

#[cfg(not(windows))]
fn held_for_a_moment(_: &io::Error) -> bool {
    false
}

fn once_free_with<T>(
    mut work: impl FnMut() -> io::Result<T>,
    held: impl Fn(&io::Error) -> bool,
    mut sleep: impl FnMut(Duration),
) -> io::Result<T> {
    let mut pause = FIRST_PAUSE;
    let mut waited = Duration::ZERO;
    loop {
        match work() {
            Err(problem) if held(&problem) && waited < LONGEST_WAIT => {
                sleep(pause);
                waited += pause;
                pause = (pause * 2).min(LONGEST_PAUSE);
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tries_again_while_a_file_is_held_and_gives_up_after_a_while() {
        let mut tries = 0;
        let held = || io::Error::other("held");
        let done = once_free_with(
            || {
                tries += 1;
                if tries < 4 { Err(held()) } else { Ok(tries) }
            },
            |_| true,
            |_| {},
        );
        assert_eq!(done.unwrap(), 4);

        let mut slept = Duration::ZERO;
        let never: io::Result<()> =
            once_free_with(|| Err(held()), |_| true, |pause| slept += pause);
        assert!(never.is_err());
        assert!(slept >= LONGEST_WAIT && slept < LONGEST_WAIT + LONGEST_PAUSE);

        let other: io::Result<()> =
            once_free_with(|| Err(held()), |_| false, |_| panic!("nothing to wait for"));
        assert!(other.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_moves_once_a_scanner_lets_go_of_a_file_in_it() {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("staged"), dir.path().join("placed"));
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("plugin.json"), "{}").unwrap();
        let scanned = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(from.join("plugin.json"))
            .unwrap();
        let refused = std::fs::rename(&from, &to).unwrap_err();
        assert!(held_for_a_moment(&refused), "{refused}");
        let mut scanned = Some(scanned);
        let mut pauses = 0;
        once_free_with(
            || std::fs::rename(&from, &to),
            held_for_a_moment,
            |_| {
                pauses += 1;
                if pauses == 3 {
                    scanned.take();
                }
            },
        )
        .unwrap();
        assert_eq!(pauses, 3);
        assert!(to.join("plugin.json").exists());
    }
}
