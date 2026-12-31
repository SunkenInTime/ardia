use std::io;
use std::time::Duration;

const STAGED_WRITE_PREFIX: &str = ".replace-";
const PAUSES_MS: [u64; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

pub fn retry_windows_rename(
    mut rename: impl FnMut() -> io::Result<()>,
    mut pause: impl FnMut(Duration),
) -> io::Result<()> {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    for wait in PAUSES_MS {
        let Err(error) = rename() else {
            return Ok(());
        };
        match error.raw_os_error() {
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => {
                pause(Duration::from_millis(wait));
            }
            _ => return Err(error),
        }
    }
    rename()
}

pub fn is_staged_write(name: &str) -> bool {
    name.strip_prefix(STAGED_WRITE_PREFIX).is_some_and(|rest| {
        rest.len() == 32
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn target_mark(target: &str) -> String {
    let mark = target
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |mark, byte| {
            (mark ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{STAGED_WRITE_PREFIX}{mark:016x}")
}

pub(crate) fn staged_name(target: &str, unique: u64) -> String {
    format!("{}{unique:016x}", target_mark(target))
}

pub(crate) trait Swaps {
    type Found;

    fn open(&mut self) -> io::Result<Option<Self::Found>>;
    fn names(&mut self) -> io::Result<Vec<String>>;
    fn is_held(&mut self, staged: &str) -> bool;
    fn pause(&mut self, wait: Duration);

    fn is_swapping(&mut self, name: &str) -> bool {
        let names = self.names().unwrap_or_default();
        let mark = target_mark(name);
        names.iter().any(|listed| {
            let staged = is_staged_write(listed) && listed.starts_with(&mark);
            listed.eq_ignore_ascii_case(name) || staged && self.is_held(listed)
        })
    }
}

pub(crate) fn once_swapped<S: Swaps>(name: &str, swaps: &mut S) -> io::Result<Option<S::Found>> {
    for wait in PAUSES_MS {
        if let Some(found) = swaps.open()? {
            return Ok(Some(found));
        }
        if !swaps.is_swapping(name) {
            break;
        }
        swaps.pause(Duration::from_millis(wait));
    }
    swaps.open()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const NAME: &str = "current";
    const BUDGET: Duration = Duration::from_millis(255);

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Stage(u32),
        DropOldName,
        Publish(u32),
        Discard(u32),
        Delete,
    }
    use Step::{Delete, Discard, DropOldName, Publish, Stage};

    #[derive(Clone, Debug, Default)]
    struct World {
        current: Option<u32>,
        between_names: bool,
        staged: BTreeMap<String, bool>,
        unlistable: bool,
        steps: Vec<Step>,
        done: usize,
        chosen: Vec<usize>,
        taken: Vec<(usize, usize)>,
        waited: Duration,
    }

    fn staged(version: u32) -> String {
        staged_name(NAME, version.into())
    }

    impl World {
        fn new(current: Option<u32>, steps: &[Step]) -> Self {
            Self {
                current,
                steps: steps.to_vec(),
                ..Self::default()
            }
        }

        fn with_leftover(mut self) -> Self {
            self.staged.insert(staged(99), false);
            self
        }

        fn beside_another_write(mut self) -> Self {
            self.staged.insert(staged_name("other", 7), true);
            self
        }

        fn writer_moves(&mut self) {
            let left = self.steps.len() - self.done;
            let moves = self.chosen.get(self.taken.len()).copied().unwrap_or(0);
            self.taken.push((moves, left));
            for step in self.steps[self.done..self.done + moves].iter().copied() {
                match step {
                    Stage(version) => {
                        self.staged.insert(staged(version), true);
                    }
                    DropOldName => {
                        self.current = None;
                        self.between_names = true;
                    }
                    Publish(version) => {
                        self.staged.remove(&staged(version));
                        self.current = Some(version);
                        self.between_names = false;
                    }
                    Discard(version) => {
                        self.staged.remove(&staged(version));
                    }
                    Delete => self.current = None,
                }
            }
            self.done += moves;
        }
    }

    impl Swaps for World {
        type Found = u32;

        fn open(&mut self) -> io::Result<Option<u32>> {
            self.writer_moves();
            Ok(self.current)
        }

        fn names(&mut self) -> io::Result<Vec<String>> {
            self.writer_moves();
            if self.unlistable {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let current = self.current.map(|_| NAME.to_owned());
            Ok(self.staged.keys().cloned().chain(current).collect())
        }

        fn is_held(&mut self, staged: &str) -> bool {
            self.writer_moves();
            self.staged.get(staged).is_none_or(|held| *held)
        }

        fn pause(&mut self, wait: Duration) {
            self.writer_moves();
            self.waited += wait;
        }
    }

    fn in_every_order(start: &World, mut check: impl FnMut(&World, Option<u32>)) {
        let mut chosen = Vec::new();
        loop {
            let mut world = start.clone();
            world.chosen = chosen;
            let read = once_swapped(NAME, &mut world).unwrap();
            assert!(world.waited <= BUDGET, "{world:?}");
            check(&world, read);
            let mut taken = world.taken;
            while taken.last().is_some_and(|(moves, left)| moves == left) {
                taken.pop();
            }
            let Some((moves, _)) = taken.pop() else {
                return;
            };
            chosen = taken.into_iter().map(|(moves, _)| moves).collect();
            chosen.push(moves + 1);
        }
    }

    #[test]
    fn a_file_that_is_replaced_is_found_in_every_order_of_steps() {
        let once = [Stage(2), DropOldName, Publish(2)];
        let twice = [once.as_slice(), &[Stage(3), DropOldName, Publish(3)]].concat();
        for steps in [once.as_slice(), &twice] {
            for start in [
                World::new(Some(1), steps),
                World::new(Some(1), steps).with_leftover(),
            ] {
                let (mut found_after_a_wait, mut gave_up) = (false, false);
                in_every_order(&start, |world, read| {
                    found_after_a_wait |= read.is_some() && world.waited > Duration::ZERO;
                    if read.is_none() {
                        gave_up = true;
                        assert!(world.between_names, "missed a finished swap: {world:?}");
                        assert_eq!(world.waited, BUDGET, "gave up early: {world:?}");
                    }
                });
                assert!(found_after_a_wait && gave_up);
            }
        }
    }

    #[test]
    fn a_first_write_is_found_in_every_order_once_it_is_there() {
        for start in [
            World::new(None, &[Stage(1), Publish(1)]),
            World::new(None, &[Stage(1), Publish(1)]).with_leftover(),
        ] {
            in_every_order(&start, |world, read| {
                assert_eq!(read.is_some(), world.done == 2, "{world:?}");
            });
        }
    }

    #[test]
    fn a_missing_file_is_missing_at_once_in_every_order() {
        let mut unlistable = World::new(None, &[Stage(1)]);
        unlistable.unlistable = true;
        for start in [
            World::new(None, &[]),
            World::new(None, &[]).with_leftover(),
            World::new(None, &[]).beside_another_write(),
            World::new(Some(1), &[Delete]),
            World::new(Some(1), &[Delete]).beside_another_write(),
            World::new(Some(1), &[Delete]).with_leftover(),
            unlistable,
        ] {
            in_every_order(&start, |world, _| {
                assert_eq!(world.waited, Duration::ZERO, "{world:?}");
            });
        }
    }

    #[test]
    fn a_staged_name_belongs_to_its_target_whatever_its_case() {
        let name = staged_name("Current", 1);
        assert!(is_staged_write(&name));
        assert!(name.starts_with(&target_mark(NAME)));
        assert!(!name.starts_with(&target_mark("previous")));
        assert_ne!(name, staged_name("Current", 2));
    }

    #[test]
    fn a_write_that_is_given_up_leaves_the_file_missing_in_every_order() {
        let start = World::new(None, &[Stage(1), Discard(1)]);
        in_every_order(&start, |world, read| assert_eq!(read, None, "{world:?}"));
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    #[test]
    fn every_sequence_of_windows_locks_stops_at_the_first_settled_move_or_the_budget() {
        let locks = [5, 32, 33];
        for count in 0..=8 {
            for mut order in 0..locks.len().pow(count) {
                let mut errors = Vec::new();
                for _ in 0..count {
                    errors.push(locks[order % locks.len()]);
                    order /= locks.len();
                }
                for last in [None, Some(2), Some(80), Some(183), Some(87), Some(112)]
                    .into_iter()
                    .chain(locks.into_iter().map(Some).filter(|_| count == 8))
                {
                    let mut attempts = errors.iter().copied().map(Some).chain([last]);
                    let mut elapsed = Duration::ZERO;
                    let result = retry_windows_rename(
                        || match attempts.next().expect("retried a settled move") {
                            Some(code) => Err(io::Error::from_raw_os_error(code)),
                            None => Ok(()),
                        },
                        |delay| elapsed += delay,
                    );
                    assert_eq!(attempts.next(), None);
                    assert_eq!(result.err().map(|e| e.raw_os_error().unwrap()), last);
                    assert_eq!(elapsed, Duration::from_millis((1 << count) - 1));
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_download_moves_once_a_reader_shares_delete_again() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("setup.exe.partial");
        let ready = dir.path().join("setup.exe");
        std::fs::write(&partial, b"verified").unwrap();
        let mut held = Some(
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&partial)
                .unwrap(),
        );
        retry_windows_rename(
            || std::fs::rename(&partial, &ready),
            |_| {
                assert!(!ready.exists());
                drop(held.take());
            },
        )
        .unwrap();
        assert!(held.is_none());
        assert!(!partial.exists());
        assert_eq!(std::fs::read(ready).unwrap(), b"verified");
    }
}
