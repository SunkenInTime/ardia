use std::cell::Cell;

use super::*;

const NOW: Millis = 1_790_000_000_000;
const HOUR: Millis = 3_600_000;
const DAY: Millis = 24 * HOUR;

thread_local! {
    static WALL: Cell<Millis> = const { Cell::new(0) };
    static PASSED: Cell<Millis> = const { Cell::new(0) };
    static LOOKS: Cell<usize> = const { Cell::new(0) };
    static JUMP_ONCE_BEGUN: Cell<Millis> = const { Cell::new(0) };
}

#[derive(Default)]
struct StuckFiles {
    clock_jumps: Cell<Millis>,
    none_damaged: bool,
}

impl Transport for StuckFiles {
    fn write(&self, _: &str, _: &str) -> Result<String, TransportError> {
        unreachable!()
    }

    fn read(&self, _: &str, _: &[String]) -> Result<Listing, TransportError> {
        WALL.set(WALL.get() + self.clock_jumps.take());
        let mut files = Listing {
            pending: vec!["slow".to_owned()],
            present: vec!["slow".to_owned(), "damaged".to_owned()],
            ..Listing::default()
        };
        if !self.none_damaged {
            files.damaged.push(("damaged".to_owned(), 0));
        }
        Ok(files)
    }

    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

fn wall() -> Millis {
    LOOKS.set(LOOKS.get() + 1);
    if LOOKS.get() == 3 {
        WALL.set(WALL.get() + JUMP_ONCE_BEGUN.take());
    }
    WALL.get()
}

fn round(state: &mut ScopeState, folder: &StuckFiles) {
    LOOKS.set(0);
    let mut adapters: Vec<Box<dyn Adapter>> = Vec::new();
    let mut clock = Clock::with_now("ME", None, || WALL.get());
    sync_scope(SyncScopeArgs {
        scope: "app",
        state,
        transport: folder,
        adapters: &mut adapters,
        clock: &mut clock,
        device: "ME",
        now: &wall,
        options: ScopeOptions {
            through_sleep: &|| PASSED.get(),
            ..ScopeOptions::default()
        },
    })
    .unwrap();
    assert_eq!(JUMP_ONCE_BEGUN.get(), 0);
}

fn joining() -> ScopeState {
    ScopeState {
        await_remote: Some(true),
        seen: BTreeMap::from([("OTHER".to_owned(), NOW)]),
        ..ScopeState::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Jump {
    Never,
    Before(Millis),
    OnceBegun(Millis),
    WhileReading(Millis),
}

#[derive(Clone, Copy, Debug)]
enum Then {
    Saves,
    GoesBack,
    SavesAndRestarts,
}

fn app(state: ScopeState) -> IndexMap<String, ScopeState> {
    IndexMap::from([("app".to_owned(), state)])
}

#[test]
fn the_waits_take_a_day_of_real_time_whatever_the_clock_does() {
    let mut steps = Vec::new();
    let jumps = [-5 * DAY, 5 * DAY].map(|by| {
        [
            Jump::Before(by),
            Jump::OnceBegun(by),
            Jump::WhileReading(by),
        ]
    });
    for passes in [HOUR, 11 * HOUR, 23 * HOUR] {
        for jump in jumps.as_flattened().iter().chain([&Jump::Never]) {
            for then in [Then::Saves, Then::GoesBack, Then::SavesAndRestarts] {
                steps.push((passes, *jump, then));
            }
        }
    }
    let (mut over, mut tried) = (0, 0);
    for code in 0..steps.len().pow(3) * 2 {
        let (none_damaged, code) = (code % 2 == 0, code / 2);
        let steps = [0, 1, 2].map(|at| steps[code / steps.len().pow(at) % steps.len()]);
        let folder = StuckFiles {
            none_damaged,
            ..StuckFiles::default()
        };
        WALL.set(NOW);
        PASSED.set(7);
        let mut live = app(joining());
        round(&mut live["app"], &folder);
        let mut saved = live.clone();
        let mut passed = 0;
        for (passes, jump, then) in steps {
            passed += passes;
            PASSED.set(7 + passed);
            WALL.set(WALL.get() + passes);
            match jump {
                Jump::Never => {}
                Jump::Before(by) => WALL.set(WALL.get() + by),
                Jump::OnceBegun(by) => JUMP_ONCE_BEGUN.set(by),
                Jump::WhileReading(by) => folder.clock_jumps.set(by),
            }
            round(&mut live["app"], &folder);
            let state = &live["app"];
            let is_over = passed > DAY;
            let case = format!("{steps:?} after {passed}, {none_damaged}");
            assert_eq!(state.damaged.is_empty(), is_over || none_damaged, "{case}");
            assert_eq!(holds_back(state, WALL.get(), DAY), !is_over, "{case}");
            assert_eq!(state.joined, is_over, "{case}");
            match then {
                Then::GoesBack => restore_saved(&mut live, saved.clone()),
                Then::Saves | Then::SavesAndRestarts => {
                    saved = live.clone();
                    let states = live.iter_mut().map(|(name, state)| (name.as_str(), state));
                    note_saved_waits(&saved, states);
                }
            }
            if matches!(then, Then::SavesAndRestarts) {
                live = saved.clone();
                round(&mut live["app"], &folder);
                saved = live.clone();
            }
            over += usize::from(is_over);
        }
        tried += 1;
    }
    assert_eq!(tried, 2 * 63_usize.pow(3));
    assert!(over > 100_000, "{over}");
}

#[test]
fn a_clock_that_drifts_a_little_moves_nothing_until_it_adds_up() {
    let mut state = ScopeState {
        await_since: Some(NOW),
        ..ScopeState::default()
    };
    let mut moves = 0;
    for (second, moved) in [(0, 0), (30, 0), (59, 0), (61, 61), (100, 61), (-20, -20)] {
        state.follow_clock(NOW + second * 1000, 0);
        moves += state.take_clock_moves();
        assert_eq!(state.await_since, Some(NOW + moved * 1000), "{second}");
        assert_eq!(moves, moved * 1000, "{second}");
    }
}

#[test]
fn going_back_to_a_copy_from_before_a_jump_moves_its_waits_once() {
    for jump in [-5 * DAY, 5 * DAY] {
        for noticed in [false, true] {
            let mut state = ScopeState::default();
            state.damaged.insert("file".to_owned(), NOW);
            state.follow_clock(NOW, 0);
            let mut live = IndexMap::from([("app".to_owned(), state)]);
            let before = IndexMap::from([("app".to_owned(), live["app"].clone_with_clock())]);
            if noticed {
                live["app"].follow_clock(NOW + jump, 0);
            }
            put_back(&mut live, before);
            live["app"].follow_clock(NOW + jump, 0);
            assert_eq!(live["app"].damaged["file"], NOW + jump, "{jump}, {noticed}");
            assert_eq!(live["app"].take_clock_moves(), jump, "{jump}, {noticed}");
        }
    }
}
