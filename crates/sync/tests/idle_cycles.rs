#[path = "idle_cycles/world.rs"]
mod world;

use rayon::prelude::*;
use world::{EDITS, Edit, Fault, PinEdit, Rng, Step, World};

const SEEDS: u64 = 1_000;
const STEPS: usize = 40;

struct Twins {
    devices: usize,
    skipping: World,
    always: World,
    trace: Vec<Step>,
}

impl Twins {
    fn new(seed: u64) -> Twins {
        Twins::of(2, seed)
    }

    fn of(devices: usize, seed: u64) -> Twins {
        Twins {
            devices,
            skipping: World::new(devices, seed, false),
            always: World::new(devices, seed, true),
            trace: Vec::new(),
        }
    }

    fn take(&mut self, step: Step) {
        self.trace.push(step);
        self.skipping.take(step);
        self.always.take(step);
        let (skipping, always) = (self.skipping.shown(), self.always.shown());
        if skipping == always {
            return;
        }
        let at = skipping.lines().zip(always.lines()).find(|(a, b)| a != b);
        let trace = &self.trace;
        panic!("a skipped extraction changed sync after {trace:?}\n{at:#?}");
    }

    fn take_all(&mut self, steps: impl IntoIterator<Item = Step>) {
        for step in steps {
            self.take(step);
        }
    }

    fn skipped(&self) -> usize {
        self.always.extracts() - self.skipping.extracts()
    }
}

fn cycles(devices: &[usize]) -> Vec<Step> {
    let cycle = |device: &usize| Step::Cycle(*device, Fault::None);
    devices.iter().map(cycle).collect()
}

fn seeds() -> u64 {
    let wanted = std::env::var("IDLE_CYCLE_SEEDS").ok();
    wanted.and_then(|n| n.parse().ok()).unwrap_or(SEEDS)
}

#[test]
fn skipping_settled_extractions_never_changes_what_sync_does() {
    let skipped: usize = (0..seeds())
        .into_par_iter()
        .map(|seed| {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let mut twins = Twins::new(seed);
            twins.take_all((0..STEPS).map(|_| Step::random(&mut rng, 2)));
            twins.take_all(cycles(&[0, 1, 0, 1, 0, 1]));
            twins.skipped()
        })
        .sum();
    assert!(
        skipped > seeds() as usize * 20,
        "only {skipped} were skipped"
    );
}

fn twins_with_pins(seed: u64, place: Place) -> Twins {
    with_pins(Twins::new(seed), place)
}

fn with_pins(mut twins: Twins, place: Place) -> Twins {
    let everyone: Vec<usize> = (0..twins.devices).collect();
    let kind = match place {
        Place::Folder => Edit::PinnedFolder,
        Place::Row => Edit::Row,
        Place::Tile => Edit::Tile,
    };
    twins.take_all(cycles(&everyone.repeat(2)));
    twins.take(Step::Edit(0, kind, 0));
    twins.take(Step::Edit(0, Edit::PinnedFolder, 1));
    twins.take_all(cycles(&everyone.repeat(3)));
    twins
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Folder,
    Row,
    Tile,
}

const PLACES: [Place; 3] = [Place::Folder, Place::Row, Place::Tile];

#[test]
fn skipping_never_changes_what_happens_to_sleeping_and_changed_pins() {
    let skipped: usize = (0..seeds())
        .into_par_iter()
        .map(|seed| {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let mut twins = twins_with_pins(seed, PLACES[seed as usize % 3]);
            let before = twins.skipped();
            twins.take_all((0..STEPS).map(|_| Step::random_with_pins(&mut rng, 2)));
            twins.take_all(cycles(&[0, 1, 0, 1, 0, 1]));
            twins.skipped() - before
        })
        .sum();
    assert!(
        skipped > seeds() as usize * 10,
        "only {skipped} were skipped"
    );
}

#[test]
fn a_page_and_a_change_that_arrives_both_survive_with_idle_cycles_in_between() {
    let changes = [
        PinEdit::Rename(1),
        PinEdit::Icon(1),
        PinEdit::IntoFolder(1),
        PinEdit::Home(1),
        PinEdit::Remove,
    ];
    let cases: Vec<_> = PLACES
        .into_iter()
        .flat_map(|place| changes.map(|change| (place, change)))
        .flat_map(|(place, change)| (0..24).map(move |way| (place, change, way)))
        .collect();
    cases.par_iter().for_each(|&(place, change, way)| {
        let (sleeps, restarts, idle_first) = (way % 3, way / 3 % 4, way / 12 == 1);
        let mut twins = twins_with_pins(1, place);
        let goes_on = Step::Pin(1, PinEdit::GoOn(1), 0);
        let sleep = Step::Pin(1, PinEdit::Sleep, 0);
        let restart = |at| (restarts == at).then_some(Step::Restart(1));
        let mut steps = vec![Step::Pin(0, change, 0)];
        steps.extend(cycles(&[0]));
        if idle_first {
            steps.push(Step::Cycle(1, Fault::FolderGone));
        }
        steps.push(goes_on);
        steps.extend((sleeps == 1).then_some(sleep));
        steps.extend(restart(1));
        if idle_first {
            steps.extend([Step::Cycle(1, Fault::PullFails); 2]);
        }
        steps.extend(cycles(&[1]));
        steps.extend((sleeps == 2).then_some(sleep));
        steps.extend(restart(2));
        steps.extend(cycles(&[1, 1, 0, 0, 1, 1]));
        steps.extend(restart(3));
        steps.extend(cycles(&[1, 0, 1, 0]));
        twins.take_all(steps);
        let world = &twins.skipping;
        let case = format!(
            "{place:?} {change:?} sleeps {sleeps} restarts {restarts} {:?}",
            twins.trace
        );
        for device in [0, 1] {
            let pins = world.pins(device);
            let has = |f: &dyn Fn(&world::Pin) -> bool| pins.iter().any(f);
            let survives = match change {
                PinEdit::Rename(_) => has(&|p| p.name.as_deref() == Some("alice named it 1")),
                PinEdit::Icon(_) => has(&|p| p.icon.as_deref() == Some("alice1")),
                PinEdit::IntoFolder(_) => has(&|p| p.folder.as_deref() == Some("moved 1")),
                PinEdit::Remove => pins.len() == 1,
                PinEdit::Home(_) => has(&|p| p.home == "https://home1.test/"),
                _ => pins.len() == 2,
            };
            assert!(survives, "device {device}: {pins:#?} {case}");
        }
        if matches!(change, PinEdit::Rename(_) | PinEdit::Icon(_)) {
            assert!(world.sent(r#""ti":"bob went on to 1""#), "{case}");
            let kept = world.pins(1);
            assert!(
                kept.iter().any(|p| p.url == "https://on1.bob.test/"),
                "{kept:#?} {case}"
            );
        }
    });
}

fn homes(world: &World, device: usize) -> Vec<String> {
    let mut homes: Vec<String> = world.pins(device).into_iter().map(|p| p.home).collect();
    homes.sort();
    homes
}

fn three_with_pins(seed: u64, place: Place, folder_stays: bool) -> Twins {
    let mut twins = with_pins(Twins::of(3, seed), place);
    if folder_stays && place == Place::Folder {
        twins.take(Step::Pin(0, PinEdit::IntoSameFolder, 0));
        twins.take_all(cycles(&[0, 1, 2, 0, 1, 2]));
    }
    twins
}

fn removal_that_loses(change: PinEdit, goes_on: bool, arrives_late: bool) -> Vec<Step> {
    let mut steps = vec![Step::Pin(2, PinEdit::Remove, 0)];
    steps.extend(cycles(&[2, 1, 2, 1]));
    steps.extend(goes_on.then_some(Step::Pin(0, PinEdit::GoOn(1), 0)));
    steps.push(Step::Pin(0, change, 0));
    if arrives_late {
        steps.extend([Step::Cycle(0, Fault::Late); 4]);
    }
    steps
}

#[test]
fn a_removed_pin_that_comes_back_keeps_its_own_address_with_idle_cycles_and_restarts() {
    let orders: [&[usize]; 6] = [
        &[0, 1, 2],
        &[0, 1, 1],
        &[0, 2, 2],
        &[0, 1, 2, 1, 2],
        &[0, 2, 1, 1, 2],
        &[0, 0, 2, 1],
    ];
    let mut cases = Vec::new();
    for (place, order) in PLACES.into_iter().flat_map(|p| orders.map(|o| (p, o))) {
        for change in [PinEdit::IntoFolder(1), PinEdit::Rename(1)] {
            cases.extend((0..32).map(|way| (place, order, change, way)));
        }
    }
    cases.par_iter().for_each(|&(place, order, change, way)| {
        let [goes_on, arrives_late, shares_tabs] = [1, 2, 4].map(|bit| way & bit != 0);
        let restarts = way / 8;
        let mut twins = three_with_pins(u64::from(shares_tabs), place, true);
        let had = homes(&twins.skipping, 0);
        assert_eq!(had.len(), 2);
        twins.take_all(removal_that_loses(change, goes_on, arrives_late));
        for (i, step) in cycles(order).into_iter().enumerate() {
            twins.take(step);
            let restart = (restarts > 0 && i + 1 == restarts).then(|| Step::Restart(order[i]));
            twins.take_all(restart);
        }
        let case = |twins: &Twins| format!("{place:?} {:?}", twins.trace);
        let own = twins.skipping.records(0, "pgh:").len();
        let in_folders = twins.skipping.pins(0);
        let in_folders = in_folders.iter().filter(|p| p.folder.is_some()).count();
        assert_eq!(own, in_folders, "an address is missing: {}", case(&twins));
        twins.take_all(cycles(&[0, 1, 2, 0, 1, 2]));
        for device in 0..3 {
            let now = homes(&twins.skipping, device);
            assert_eq!(now, had, "device {device}: {}", case(&twins));
        }
        twins.take(Step::Pin(2, PinEdit::GoOn(3), 0));
        twins.take_all(cycles(&[2, 1, 0, 1, 2, 0, 1, 2]));
        for device in 0..3 {
            let now = homes(&twins.skipping, device);
            assert_eq!(now, had, "device {device}: {}", case(&twins));
        }
        let pages = twins.skipping.records(0, "pin:t:");
        let on = |page: &serde_json::Value| page["ti"] == "carol went on to 3";
        assert!(pages.iter().any(on), "{pages:?} {}", case(&twins));
        assert!(twins.skipped() > 0);
    });
}

#[test]
fn an_address_removed_after_its_pin_settled_goes_out_in_the_same_cycle() {
    for restarts in [false, true] {
        let mut twins = three_with_pins(1, Place::Folder, true);
        twins.take_all(removal_that_loses(PinEdit::Rename(1), false, true));
        let before = twins.skipped();
        twins.take(Step::Cycle(0, Fault::Late));
        assert!(twins.skipped() > before, "the pin isn't settled");
        twins.take_all(restarts.then_some(Step::Restart(0)));
        assert_eq!(twins.skipping.records(1, "pgh:").len(), 1);
        twins.take(Step::Cycle(0, Fault::None));
        let there = twins.skipping.records(0, "pgh:");
        assert_eq!(there.len(), 2, "{there:?} {:?}", twins.trace);
    }
}

#[test]
fn skipping_never_changes_how_removed_pins_come_back() {
    let skipped: usize = (0..seeds())
        .into_par_iter()
        .map(|seed| {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let place = PLACES[seed as usize % 3];
            let mut twins = three_with_pins(seed, place, rng.below(2) == 0);
            let before = twins.skipped();
            let change = [PinEdit::IntoFolder(1), PinEdit::Rename(1)][rng.below(2)];
            let (goes_on, arrives_late) = (rng.below(2) == 0, rng.below(2) == 0);
            twins.take_all(removal_that_loses(change, goes_on, arrives_late));
            twins.take_all((0..STEPS).map(|_| Step::random_with_pins(&mut rng, 3)));
            twins.take_all(cycles(&[0, 1, 2, 0, 1, 2]));
            twins.skipped() - before
        })
        .sum();
    assert!(
        skipped > seeds() as usize * 10,
        "only {skipped} were skipped"
    );
}

#[test]
fn a_page_that_waited_for_the_others_files_goes_out_in_the_same_cycle() {
    for (place, fails) in PLACES.into_iter().flat_map(|p| [(p, false), (p, true)]) {
        let mut twins = twins_with_pins(1, place);
        let mut steps = cycles(&[1, 1]);
        steps.push(Step::Pin(1, PinEdit::GoOn(2), 0));
        if fails {
            steps.extend([Step::Cycle(1, Fault::PullFails); 3]);
        }
        twins.take_all(steps);
        assert!(!twins.skipping.sent(r#""ti":"bob went on to 2""#));
        twins.take(Step::Cycle(1, Fault::None));
        let sent = twins.skipping.sent(r#""ti":"bob went on to 2""#);
        assert!(sent, "{place:?}, {:?}", twins.trace);
    }
}

#[test]
fn every_short_order_of_edits_faults_and_cycles_matches() {
    let cycle = |device| Step::Cycle(device, Fault::None);
    let mut steps = vec![
        cycle(0),
        cycle(1),
        Step::Restart(0),
        Step::Wait(11 * 60_000),
        Step::Wait(-3_600_000),
    ];
    let faults = [
        Fault::WriteFails,
        Fault::LostAck,
        Fault::Late,
        Fault::FolderGone,
        Fault::PullFails,
    ];
    steps.extend(faults.map(|fault| Step::Cycle(0, fault)));
    let edits = [
        Edit::Title,
        Edit::Navigate,
        Edit::Close,
        Edit::Tile,
        Edit::PinnedFolder,
        Edit::ShareTabs,
        Edit::SyncPins,
    ];
    for edit in edits {
        steps.extend([0, 1].map(|device| Step::Edit(device, edit, 1)));
    }
    let orders: Vec<[Step; 3]> = steps
        .iter()
        .flat_map(|a| steps.iter().map(move |b| (*a, *b)))
        .flat_map(|(a, b)| steps.iter().map(move |c| [a, b, *c]))
        .collect();
    orders.par_iter().for_each(|order| {
        let mut twins = Twins::new(7);
        twins.take_all(cycles(&[0, 1, 0, 1, 0, 1]));
        for step in order {
            twins.take_all([*step, cycle(0)]);
        }
        twins.take_all(cycles(&[1, 0, 1, 0]));
    });
}

#[test]
fn an_idle_cycle_extracts_no_pins_and_no_open_tabs() {
    let mut world = World::new(2, 1, false);
    for edit in [Edit::Tile, Edit::PinnedFolder, Edit::Open, Edit::Folder] {
        world.take(Step::Edit(0, edit, 2));
    }
    for device in [0, 1, 0, 1, 0, 1, 0, 0] {
        world.take(Step::Cycle(device, Fault::None));
    }
    let before = world.extracts();
    world.take(Step::Cycle(0, Fault::None));
    assert_eq!(world.extracts() - before, 0, "nothing changed");
    world.take(Step::Edit(0, Edit::Title, 1));
    world.take(Step::Cycle(0, Fault::None));
    assert!(world.extracts() > before, "a title changed");
}

#[test]
fn whatever_happened_idle_cycles_skip_everything_again() {
    let mut steps = vec![Step::Wait(-3_600_000)];
    for device in [0, 1] {
        let faults = [
            Fault::WriteFails,
            Fault::LostAck,
            Fault::Late,
            Fault::FolderGone,
            Fault::PullFails,
        ];
        steps.extend([Step::Restart(device), Step::Rebase(device)]);
        steps.extend(faults.map(|fault| Step::Cycle(device, fault)));
        for pick in 0..4 {
            steps.extend(EDITS.map(|edit| Step::Edit(device, edit, pick)));
            for edit in PinEdit::all(pick) {
                steps.push(Step::Pin(device, edit, pick));
                steps.push(Step::CycleWhile(device, edit, pick));
            }
        }
    }
    let quiet = cycles(&[0, 1].repeat(4));
    let left: Vec<String> = steps
        .par_iter()
        .filter_map(|step| {
            let mut twins = twins_with_pins(1, Place::Folder);
            twins.take_all(quiet.clone());
            twins.take(*step);
            twins.take_all(quiet.clone());
            twins.take(Step::Wait(11 * 60_000));
            twins.take_all(quiet.clone());
            let before = twins.skipping.extracts();
            twins.take_all(cycles(&[0, 1]));
            let built = twins.skipping.extracts() - before;
            (built > 0).then(|| format!("{built} after {step:?}"))
        })
        .collect();
    assert!(left.is_empty(), "{left:#?}");
}

#[test]
fn a_tab_opened_elsewhere_just_before_a_restart_settles_a_day_later() {
    let mut twins = twins_with_pins(1, Place::Folder);
    twins.take(Step::Edit(0, Edit::Open, 0));
    twins.take_all(cycles(&[0, 1]));
    twins.take(Step::Restart(1));
    let quiet = cycles(&[1].repeat(6));
    let mut built = |wait| {
        twins.take(Step::Wait(wait));
        twins.take_all(quiet.clone());
        let before = twins.skipping.extracts();
        twins.take(Step::Cycle(1, Fault::None));
        twins.skipping.extracts() - before
    };
    assert_eq!(built(0), 2, "only the open tabs, before and after the pull");
    assert_eq!(built(86_400_000), 0);
}

#[test]
fn open_tabs_turned_off_while_a_title_rests_settle() {
    let mut twins = Twins::new(1);
    let quiet = cycles(&[0, 1].repeat(4));
    twins.take_all(quiet.clone());
    for title in [1, 5] {
        twins.take(Step::Edit(0, Edit::Title, title));
        twins.take_all(cycles(&[0, 0]));
    }
    assert!(!twins.skipping.sent("(5) alice"), "the title rests");
    twins.take(Step::Edit(0, Edit::ShareTabs, 0));
    twins.take_all(quiet);
    let before = twins.skipping.extracts();
    twins.take_all(cycles(&[0, 1]));
    assert_eq!(twins.skipping.extracts(), before);
}

#[test]
fn a_loose_pin_renamed_while_no_window_was_open_arrives_once_one_opens() {
    for place in [Place::Row, Place::Tile] {
        let mut twins = twins_with_pins(1, place);
        twins.take(Step::Edit(1, Edit::CloseWindow, 0));
        assert_eq!(twins.skipping.windows(1), 0);
        twins.take(Step::Pin(0, PinEdit::Rename(1), 0));
        twins.take_all(cycles(&[0, 1, 0, 1]));
        twins.take(Step::Edit(1, Edit::OpenWindow, 0));
        assert_eq!(twins.skipping.windows(1), 1);
        let quiet = cycles(&[0, 1].repeat(4));
        twins.take_all(quiet);
        let named = |p: &world::Pin| p.name.as_deref() == Some("alice named it 1");
        let pins = twins.skipping.pins(1);
        assert!(pins.iter().any(named), "{place:?}: {pins:#?}");
        let before = twins.skipping.extracts();
        twins.take_all(cycles(&[0, 1]));
        assert_eq!(twins.skipping.extracts(), before, "{place:?}");
    }
}

#[test]
fn a_resting_title_goes_out_when_its_rest_ends_without_another_edit() {
    for (pin, tab) in [(true, 0), (false, 1)] {
        let mut twins = Twins::new(1);
        let mut take = |steps: &[Step], title: &str| {
            twins.take_all(steps.iter().copied());
            twins.skipping.sent(title)
        };
        let cycle = Step::Cycle(0, Fault::None);
        let title = |pick| Step::Edit(0, Edit::Title, pick);
        if pin {
            take(&[Step::Edit(0, Edit::Tile, tab)], "");
        }
        take(&[cycle; 4], "");
        assert!(take(
            &[title(tab + 2), cycle, cycle],
            &format!("({}) alice", tab + 2)
        ));
        let resting = format!("({}) alice", tab + 4);
        assert!(
            !take(&[title(tab + 4), cycle, cycle, cycle], &resting),
            "pin: {pin}"
        );
        assert!(
            take(&[Step::Wait(11 * 60_000), cycle], &resting),
            "pin: {pin}"
        );
    }
}
