use std::time::Duration;

const TRY_AGAIN: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(60),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Read(u64);

#[derive(Clone, Default)]
pub(crate) struct Reads {
    latest: u64,
    failed: usize,
}

impl Reads {
    pub(super) fn ask(&mut self) -> Read {
        self.latest += 1;
        self.failed = 0;
        Read(self.latest)
    }

    pub(super) fn is_latest(&self, read: Read) -> bool {
        self.latest == read.0
    }

    pub(super) fn failed(&mut self, read: Read) -> Option<Duration> {
        if !self.is_latest(read) {
            return None;
        }
        let wait = TRY_AGAIN.get(self.failed).copied();
        self.failed += 1;
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct World {
        reads: Reads,
        installed: u32,
        announced: u32,
        saved: u32,
        timers: Vec<Read>,
        asked: Vec<(Read, u32)>,
        gave_up: bool,
    }

    #[derive(Default)]
    struct Seen {
        ends: u32,
        gave_up: u32,
    }

    const CHANGES: u32 = 3;

    impl World {
        fn save(&mut self, listed: u32) {
            assert!(listed >= self.saved, "an older list replaced a newer one");
            assert!(
                listed >= self.announced,
                "a list from before a change was saved after it"
            );
            self.saved = listed;
        }

        fn explore(&self, seen: &mut Seen) {
            let mut moved = false;
            let mut go = |step: &dyn Fn(&mut World)| {
                let mut next = self.clone();
                step(&mut next);
                moved = true;
                next.explore(seen);
            };
            if self.installed < CHANGES {
                go(&|world| world.installed += 1);
            }
            if self.announced < self.installed {
                go(&|world| {
                    world.announced = world.installed;
                    let read = world.reads.ask();
                    world.gave_up = false;
                    world.timers.push(read);
                });
            }
            for at in 0..self.timers.len() {
                go(&|world| {
                    let read = world.timers.remove(at);
                    if world.reads.is_latest(read) {
                        world.asked.push((read, world.installed));
                    }
                });
            }
            for at in 0..self.asked.len() {
                go(&|world| {
                    let (read, listed) = world.asked.remove(at);
                    if world.reads.is_latest(read) {
                        world.save(listed);
                    }
                });
                go(&|world| {
                    let (read, _) = world.asked.remove(at);
                    let latest = world.reads.is_latest(read);
                    match world.reads.failed(read) {
                        Some(_) => world.timers.push(read),
                        None => world.gave_up |= latest,
                    }
                });
            }
            if !moved {
                seen.ends += 1;
                seen.gave_up += u32::from(self.gave_up);
                assert!(
                    self.gave_up || self.saved == self.installed,
                    "a change was never saved although a read worked"
                );
            }
        }
    }

    #[test]
    fn every_order_of_changes_timers_and_replies_ends_with_the_newest_list() {
        let mut seen = Seen::default();
        World::default().explore(&mut seen);
        assert!(seen.gave_up > 0 && seen.ends > seen.gave_up);
    }

    #[test]
    fn a_read_that_fails_is_tried_again_until_the_next_change_starts_over() {
        let mut reads = Reads::default();
        let first = reads.ask();
        for wait in TRY_AGAIN {
            assert_eq!(reads.failed(first), Some(wait));
        }
        assert_eq!(reads.failed(first), None);
        let second = reads.ask();
        assert_eq!(reads.failed(first), None);
        assert_eq!(reads.failed(second), Some(TRY_AGAIN[0]));
    }
}
