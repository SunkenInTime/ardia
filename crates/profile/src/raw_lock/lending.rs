pub const FREE: u64 = 0;
pub const HELD: u64 = 1;
const AWAITED: u64 = 1 << 32;
const LOW: u64 = 1 << 33;
const LENDING: u64 = 1 << 34;
const LENT: u64 = 1 << 35;
pub const LEND_DONE: u64 = LENDING | LENT;

pub const fn held_by_low(thread: u32) -> u64 {
    LOW | thread as u64
}

pub const fn is_low(word: u64) -> bool {
    word & (LOW | LENDING | LENT) != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Take {
    Hold(u64),
    Await(u64),
    Lend(u64, u32),
    Sleep,
}

pub const fn take(seen: u64, me: u64) -> Take {
    if seen == FREE {
        Take::Hold(me)
    } else if seen & LOW != 0 && !is_low(me) {
        Take::Lend(seen ^ LOW | LENDING | AWAITED, seen as u32)
    } else if seen & AWAITED == 0 {
        Take::Await(seen | AWAITED)
    } else {
        Take::Sleep
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Give {
    Free { wake: bool, lent: bool },
    LenderFirst,
}

pub const fn give(seen: u64) -> Give {
    if seen & LENDING != 0 {
        Give::LenderFirst
    } else {
        Give::Free {
            wake: seen & AWAITED != 0,
            lent: seen & LENT != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Loans {
    holds: u32,
    raised: bool,
}

impl Loans {
    pub const NONE: Self = Loans {
        holds: 0,
        raised: false,
    };

    pub const fn took(self) -> Self {
        Loans {
            holds: self.holds + 1,
            raised: self.raised,
        }
    }

    pub const fn gave(self, lent: bool) -> (Self, bool) {
        let holds = self.holds - 1;
        let raised = self.raised || lent;
        let lower = holds == 0 && raised;
        (
            Loans {
                holds,
                raised: raised && !lower,
            },
            lower,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    enum Op {
        Take(usize),
        Give(usize),
    }

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    enum At {
        Next,
        Taking(usize, u64),
        Asleep(usize),
        Raising(usize, usize),
        LendDone(usize),
        Giving(usize, u64),
        AsleepGiving(usize),
        Waking(usize, bool),
        WakingLent(usize),
    }

    #[derive(Clone, PartialEq, Eq, Hash, Debug)]
    struct One {
        at: At,
        done: usize,
        raised: bool,
        loans: Loans,
        holds: [bool; 2],
    }

    #[derive(Clone, PartialEq, Eq, Hash, Debug)]
    struct World {
        words: [u64; 2],
        all: Vec<One>,
    }

    struct Thread {
        low: bool,
        ops: &'static [Op],
    }

    fn me(threads: &[Thread], who: usize) -> u64 {
        if threads[who].low {
            held_by_low(4 * (who as u32 + 1))
        } else {
            HELD
        }
    }

    fn step(threads: &[Thread], world: &World, who: usize) -> Option<World> {
        let mut next = world.clone();
        let low = threads[who].low;
        let one = &mut next.all[who];
        match world.all[who].at {
            At::Next => match *threads[who].ops.get(one.done)? {
                Op::Take(lock) => one.at = At::Taking(lock, world.words[lock]),
                Op::Give(lock) => one.at = At::Giving(lock, world.words[lock]),
            },
            At::Taking(lock, seen) => {
                let now = world.words[lock];
                let word = &mut next.words[lock];
                match take(seen, me(threads, who)) {
                    _ if now != seen => one.at = At::Taking(lock, now),
                    Take::Hold(to) => {
                        *word = to;
                        one.at = At::Next;
                        one.done += 1;
                        one.holds[lock] = true;
                        if low {
                            one.loans = one.loans.took();
                        }
                    }
                    Take::Await(to) => {
                        *word = to;
                        one.at = At::Taking(lock, to);
                    }
                    Take::Lend(to, thread) => {
                        *word = to;
                        one.at = At::Raising(lock, thread as usize / 4 - 1);
                    }
                    Take::Sleep => one.at = At::Asleep(lock),
                }
            }
            At::Asleep(_) | At::AsleepGiving(_) => return None,
            At::Raising(lock, holder) => {
                one.at = At::LendDone(lock);
                next.all[holder].raised = true;
            }
            At::LendDone(lock) => {
                next.words[lock] ^= LEND_DONE;
                one.at = At::WakingLent(lock);
            }
            At::Giving(lock, seen) => {
                let now = world.words[lock];
                match give(seen) {
                    _ if now != seen => one.at = At::Giving(lock, now),
                    Give::LenderFirst => one.at = At::AsleepGiving(lock),
                    Give::Free { wake, lent } => {
                        next.words[lock] = FREE;
                        one.holds[lock] = false;
                        let mut lower = false;
                        if is_low(seen) {
                            (one.loans, lower) = one.loans.gave(lent);
                        }
                        one.at = At::Waking(lock, lower);
                        if !wake && !lower {
                            one.at = At::Next;
                            one.done += 1;
                        }
                    }
                }
            }
            At::Waking(lock, lower) => {
                if lower {
                    one.raised = false;
                }
                one.at = At::Next;
                one.done += 1;
                wake_all(&mut next, lock);
            }
            At::WakingLent(lock) => {
                one.at = At::Taking(lock, world.words[lock]);
                wake_all(&mut next, lock);
            }
        }
        Some(next)
    }

    fn wake_all(world: &mut World, lock: usize) {
        for one in &mut world.all {
            one.at = match one.at {
                At::Asleep(on) if on == lock => At::Taking(lock, world.words[lock]),
                At::AsleepGiving(on) if on == lock => At::Giving(lock, world.words[lock]),
                at => at,
            };
        }
    }

    fn check(threads: &[Thread], world: &World) {
        for lock in 0..2 {
            let holders = world.all.iter().filter(|one| one.holds[lock]).count();
            assert!(holders <= 1, "two threads hold one lock: {world:?}");
            let waits = |who: usize| !threads[who].low && world.all[who].at == At::Asleep(lock);
            if (0..threads.len()).any(waits) {
                let moves = |who: usize| {
                    let one = &world.all[who];
                    let frees = one.holds[lock]
                        || matches!(one.at, At::Waking(on, _) | At::WakingLent(on)
                            | At::LendDone(on) | At::Raising(on, _) if on == lock);
                    frees && (!threads[who].low || one.raised)
                };
                assert!(
                    (0..threads.len()).any(moves),
                    "an urgent thread sleeps and only low ones can let it go on: {world:?}"
                );
            }
        }
        for (thread, one) in threads.iter().zip(&world.all) {
            let idle = one.at == At::Next && one.holds == [false; 2];
            assert!(
                !(thread.low && idle && one.raised),
                "a low thread stays raised after its last lock: {world:?}"
            );
        }
    }

    fn explore(threads: &[Thread]) -> usize {
        let one = One {
            at: At::Next,
            done: 0,
            raised: false,
            loans: Loans::NONE,
            holds: [false; 2],
        };
        let first = World {
            words: [FREE; 2],
            all: vec![one; threads.len()],
        };
        let mut seen = HashSet::from([first.clone()]);
        let mut open = vec![first];
        while let Some(world) = open.pop() {
            check(threads, &world);
            let mut stuck = true;
            for who in 0..threads.len() {
                if let Some(next) = step(threads, &world, who) {
                    stuck = false;
                    if seen.insert(next.clone()) {
                        open.push(next);
                    }
                }
            }
            let ended = threads
                .iter()
                .zip(&world.all)
                .all(|(thread, one)| one.done == thread.ops.len());
            assert!(!stuck || ended, "nobody can go on: {world:?}");
            assert!(!ended || world.words == [FREE; 2]);
        }
        seen.len()
    }

    const TWICE: &[Op] = &[Op::Take(0), Op::Give(0), Op::Take(0), Op::Give(0)];
    const ONCE: &[Op] = &[Op::Take(0), Op::Give(0)];
    const SECOND: &[Op] = &[Op::Take(1), Op::Give(1)];
    const BOTH: &[Op] = &[Op::Take(0), Op::Take(1), Op::Give(1), Op::Give(0)];
    const CROSSED: &[Op] = &[Op::Take(0), Op::Take(1), Op::Give(0), Op::Give(1)];

    fn thread(low: bool, ops: &'static [Op]) -> Thread {
        Thread { low, ops }
    }

    #[test]
    fn in_every_order_an_urgent_thread_never_waits_for_a_low_one_that_stays_low() {
        let sizes = [
            explore(&[thread(false, TWICE), thread(true, TWICE)]),
            explore(&[
                thread(false, TWICE),
                thread(true, TWICE),
                thread(true, ONCE),
            ]),
            explore(&[
                thread(false, ONCE),
                thread(false, ONCE),
                thread(true, TWICE),
            ]),
        ];
        assert!(sizes.iter().all(|size| *size > 40), "{sizes:?}");
    }

    #[test]
    fn a_low_thread_with_two_locks_stays_raised_until_it_gave_back_both() {
        for ops in [BOTH, CROSSED] {
            let size = explore(&[
                thread(false, ONCE),
                thread(false, SECOND),
                thread(true, ops),
            ]);
            assert!(size > 40, "{size}");
        }
    }
}
