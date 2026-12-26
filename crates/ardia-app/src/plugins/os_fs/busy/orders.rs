use super::{RETRY_DELAYS_MS, publish};
use std::cell::RefCell;
use std::io;
use std::time::Duration;

const SHARING_VIOLATION: i32 = 32;
const DISK_FAILED: i32 = 1117;
const TRANSACTIONAL_CONFLICT: i32 = 6800;
const TRANSACTIONS_UNSUPPORTED: i32 = 6805;
const TWO_LOOKS: usize = 4;
const ATTEMPTS: usize = RETRY_DELAYS_MS.len() + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Text {
    Old,
    New,
}
use Text::{New, Old};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    Free,
    HeldByAnotherProgram,
    WithTwoNames,
    WithoutTransactions,
    NotThereYet,
}
use Pointer::{Free, HeldByAnotherProgram, NotThereYet, WithTwoNames, WithoutTransactions};

#[derive(Clone, Debug)]
struct World {
    pointer: Pointer,
    readers_block: bool,
    files: Vec<Text>,
    named: Option<usize>,
    opened: Option<usize>,
    looks: Vec<Option<Text>>,
    reader_steps: usize,
    attempts: usize,
    waited: Duration,
    commit_broke: bool,
    renamed: bool,
    chosen: Vec<usize>,
    taken: Vec<(usize, usize)>,
}

impl World {
    fn new(pointer: Pointer, readers_block: bool) -> Self {
        let there = pointer != NotThereYet;
        Self {
            pointer,
            readers_block,
            files: vec![Old; usize::from(there)],
            named: there.then_some(0),
            opened: None,
            looks: Vec::new(),
            reader_steps: TWO_LOOKS,
            attempts: 0,
            waited: Duration::ZERO,
            commit_broke: false,
            renamed: false,
            chosen: Vec::new(),
            taken: Vec::new(),
        }
    }

    fn choose(&mut self, last: usize) -> usize {
        let choice = self.chosen.get(self.taken.len()).copied().unwrap_or(0);
        self.taken.push((choice, last));
        choice
    }

    fn reader_step(&mut self) {
        if self.reader_steps.is_multiple_of(2) {
            self.opened = self.named;
        } else {
            self.looks
                .push(self.opened.take().map(|file| self.files[file]));
        }
        self.reader_steps -= 1;
    }

    fn reader_moves(&mut self) {
        for _ in 0..self.choose(self.reader_steps) {
            self.reader_step();
        }
    }

    fn rewrite(&mut self) -> io::Result<bool> {
        self.reader_moves();
        self.attempts += 1;
        let failed = |code| Err(io::Error::from_raw_os_error(code));
        match self.pointer {
            NotThereYet => return Err(io::ErrorKind::NotFound.into()),
            WithoutTransactions => return failed(TRANSACTIONS_UNSUPPORTED),
            WithTwoNames => return Ok(false),
            HeldByAnotherProgram => return failed(SHARING_VIOLATION),
            Free if self.readers_block && self.opened.is_some() => {
                return failed(SHARING_VIOLATION);
            }
            Free => {}
        }
        self.reader_moves();
        match self.choose(2) {
            0 => {
                self.files[self.named.unwrap()] = New;
                Ok(true)
            }
            1 => failed(TRANSACTIONAL_CONFLICT),
            _ => {
                self.commit_broke = true;
                failed(DISK_FAILED)
            }
        }
    }

    fn replace(&mut self) -> io::Result<()> {
        self.renamed = true;
        self.reader_moves();
        if self.choose(1) == 1 {
            return Err(io::Error::from_raw_os_error(DISK_FAILED));
        }
        self.named = None;
        self.reader_moves();
        self.files.push(New);
        self.named = Some(self.files.len() - 1);
        Ok(())
    }

    fn pause(&mut self, wait: Duration) {
        self.waited += wait;
        self.reader_moves();
    }
}

fn in_every_order(start: &World, mut check: impl FnMut(&World, bool)) {
    let mut chosen = Vec::new();
    loop {
        let world = RefCell::new(World {
            chosen,
            ..start.clone()
        });
        let published = publish(
            || world.borrow_mut().rewrite(),
            || world.borrow_mut().replace(),
            |wait| world.borrow_mut().pause(wait),
        )
        .is_ok();
        let mut world = world.into_inner();
        while world.reader_steps > 0 {
            world.reader_step();
        }
        check(&world, published);
        let mut taken = world.taken;
        while taken.last().is_some_and(|(choice, last)| choice == last) {
            taken.pop();
        }
        let Some((choice, _)) = taken.pop() else {
            return;
        };
        chosen = taken.into_iter().map(|(choice, _)| choice).collect();
        chosen.push(choice + 1);
    }
}

fn holds_in_every_order(world: &World, published: bool) {
    let before = (world.pointer != NotThereYet).then_some(Old);
    let now = world.named.map(|file| world.files[file]);
    let seen: Vec<Text> = world.looks.iter().copied().flatten().collect();
    assert_eq!(now, if published { Some(New) } else { before }, "{world:?}");
    assert!(published || !seen.contains(&New), "{world:?}");
    assert!(seen.is_sorted(), "a reader went back: {world:?}");
    assert!(world.attempts <= ATTEMPTS, "{world:?}");
    assert!(world.waited <= Duration::from_millis(63), "{world:?}");
    if before.is_some() && !world.renamed {
        assert_eq!(seen.len(), 2, "the name went away: {world:?}");
    }
}

#[test]
fn a_pointer_that_can_change_in_one_step_is_never_missed_in_any_order() {
    for readers_block in [false, true] {
        let (mut waited, mut changed_between_looks, mut gave_up) = (false, false, false);
        in_every_order(&World::new(Free, readers_block), |world, published| {
            holds_in_every_order(world, published);
            let used_up = world.attempts == ATTEMPTS;
            assert!(
                !world.renamed || world.commit_broke || used_up,
                "gave up early: {world:?}"
            );
            waited |= !world.renamed && world.waited > Duration::ZERO;
            changed_between_looks |= !world.renamed && world.looks == [Some(Old), Some(New)];
            gave_up |= world.renamed && !world.commit_broke;
        });
        assert!(waited && changed_between_looks && gave_up);
    }
}

#[test]
fn a_pointer_that_cant_change_in_one_step_is_renamed_in_every_order() {
    for (pointer, attempts) in [
        (HeldByAnotherProgram, ATTEMPTS),
        (WithTwoNames, 1),
        (WithoutTransactions, 1),
        (NotThereYet, 1),
    ] {
        let (mut renamed, mut kept) = (false, false);
        in_every_order(&World::new(pointer, false), |world, published| {
            holds_in_every_order(world, published);
            assert!(world.renamed, "{world:?}");
            assert_eq!(world.attempts, attempts, "{world:?}");
            renamed |= published;
            kept |= !published;
        });
        assert!(renamed && kept);
    }
}
