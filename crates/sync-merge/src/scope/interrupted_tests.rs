use super::parts::tests::{
    Apply, Device, NOW, Shelf, files, order_of, round_at, round_when, split_into, splits,
};
use super::*;

const ROUND: Millis = 15_000;
const DAY: Millis = 86_400_000;

fn joined() -> Device {
    let mut device = Device::new();
    device.state.joined = true;
    device
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    Here,
    Downloading,
    Gone,
}

const ALL: [Now; 3] = [Now::Here, Now::Downloading, Now::Gone];

impl Shelf {
    fn put(&self, id: &str, now: Now) {
        let only = |wanted| (now == wanted).then(|| id.to_owned()).into_iter().collect();
        self.away.replace(only(Now::Downloading));
        self.gone.replace(only(Now::Gone));
    }
}

fn without_interruption(
    files: &[(String, String)],
    rounds: &[Now],
    id: &str,
) -> Vec<(ScopeState, Vec<Apply>)> {
    let mut device = joined();
    let shelf = Shelf::whole(files);
    let round = |now: &Now| {
        shelf.put(id, *now);
        let (done, applied) = round_at(&mut device, &shelf, NOW);
        assert!(done);
        (device.state.clone(), applied)
    };
    rounds.iter().map(round).collect()
}

fn only_here(files: &[(String, String)]) -> Vec<String> {
    let nobody_else_has_it = |id: &String| {
        let mut device = joined();
        let shelf = Shelf::whole(files);
        shelf.put(id, Now::Gone);
        assert!(round_at(&mut device, &shelf, NOW).0);
        let payload = &files.iter().find(|(name, _)| name == id).unwrap().1;
        let file = Outline::of(id.clone(), payload);
        !file.place().unwrap().is_merged(&device.state)
    };
    let ids = files.iter().map(|(id, _)| id.clone());
    ids.filter(nobody_else_has_it).collect()
}

#[test]
fn a_file_the_cloud_takes_back_between_the_two_reads_holds_back_every_change() {
    let files = files();
    let order = order_of(&Device::new(), &files);
    let needed = only_here(&files);
    assert_eq!(
        needed,
        ["file-3", "file-5"],
        "an older value and a deletion"
    );
    let mut tried = 0;
    for id in &order {
        for code in 0..27 {
            let later = [0, 1, 2].map(|round| ALL[code / 3_usize.pow(round) % 3]);
            let rounds = [later.as_slice(), &[Now::Here]].concat();
            let control = without_interruption(&files, &rounds, id);
            for parts in splits(&order) {
                let case = format!("{id} {later:?} of {parts:?}");
                let shelf = split_into(&files, &parts);
                shelf.leaves.set(Some(id.clone()));
                let mut device = joined();
                assert_eq!(
                    round_at(&mut device, &shelf, NOW),
                    (false, vec![]),
                    "{case}"
                );
                assert!(device.state.records.is_empty(), "{case}");

                let mut complete = false;
                for (n, now) in rounds.iter().enumerate() {
                    shelf.put(id, *now);
                    let at = NOW + ROUND * (n as Millis + 1);
                    let (done, applied) = round_at(&mut device, &shelf, at);
                    assert!(done, "{case}");
                    let (state, as_usual) = &control[n];
                    let merged = |state: &ScopeState| {
                        let (records, vv) = (state.records.clone(), state.vv.clone());
                        (records, vv, state.extra.clone())
                    };
                    assert_eq!(merged(&device.state), merged(state), "{case}");
                    assert_eq!(device.state.files, state.files, "{case}");
                    let was_complete = complete;
                    complete |= *now == Now::Here || !needed.contains(id);
                    assert_eq!(device.state.waits_for_lost_files(), !complete, "{case}");
                    if complete {
                        assert_eq!(device.state, *state, "{case}");
                    }
                    if !complete {
                        assert!(applied.is_empty(), "{case}: {applied:?}");
                    } else if was_complete {
                        assert_eq!(applied, *as_usual, "{case}");
                    } else {
                        let [(visible, keys)] = applied.as_slice() else {
                            panic!("{case}: {applied:?}")
                        };
                        assert_eq!(*visible, state.visible("kv:"), "{case}");
                        let before = control[..=n].iter().flat_map(|(_, applied)| applied);
                        let mut usual = before.flat_map(|(_, keys)| keys);
                        assert!(usual.all(|key| keys.contains(key)), "{case}");
                    }
                }
                assert!(device.state.unapplied.is_empty(), "{case}");
                tried += 1;
            }
        }
    }
    assert_eq!(tried, 7 * 27 * 64);
}

fn with_a_lost_deletion() -> (Device, Shelf, String) {
    let files = files();
    let id = only_here(&files).pop().unwrap();
    let order = order_of(&Device::new(), &files);
    let shelf = split_into(&files, &splits(&order)[63]);
    shelf.leaves.set(Some(id.clone()));
    let mut device = joined();
    assert!(!round_at(&mut device, &shelf, NOW).0);
    (device, shelf, id)
}

#[test]
fn a_lost_file_holds_back_changes_for_a_day_at_most_and_other_waiting_files_never_do() {
    for now in [Now::Downloading, Now::Gone] {
        let (mut device, shelf, id) = with_a_lost_deletion();
        shelf.put(&id, now);
        for at in [ROUND, DAY / 2, DAY] {
            assert_eq!(round_at(&mut device, &shelf, NOW + at), (true, vec![]));
        }
        assert!(!device.state.unapplied.is_empty());
        let (done, applied) = round_at(&mut device, &shelf, NOW + DAY + 1);
        assert_eq!((done, applied.len()), (true, 1), "{now:?}");
        assert!(device.state.unapplied.is_empty());
        assert!(!shelf.removed.borrow().is_empty());
        assert!(!shelf.removed.borrow().contains(&id), "it was never read");

        let ordinary = Shelf::whole(&files());
        ordinary.put(&id, now);
        let (done, applied) = round_at(&mut joined(), &ordinary, NOW);
        assert_eq!((done, applied.len()), (true, 1), "{now:?}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Round {
    Works,
    Fails,
    NeverStarts,
}

#[test]
fn a_lost_file_holds_back_changes_for_a_day_of_real_time_whatever_the_clock_does() {
    const HOUR: Millis = 3_600_000;
    let mut steps = Vec::new();
    for passes in [HOUR, 11 * HOUR, 23 * HOUR] {
        for jump in [0, -5 * DAY, 5 * DAY] {
            for round in [Round::Works, Round::Fails, Round::NeverStarts] {
                steps.push((passes, jump, round));
            }
        }
    }
    let (mut ended, mut tried) = (0, 0);
    for code in 0..steps.len().pow(3) {
        let steps = [0, 1, 2].map(|at| steps[code / steps.len().pow(at) % steps.len()]);
        let (mut device, shelf, _) = with_a_lost_deletion();
        let (mut now, mut passed) = (NOW, 0);
        for (passes, jump, round) in steps {
            now += passes + jump;
            passed += passes;
            if round == Round::NeverStarts {
                continue;
            }
            let fails = round == Round::Fails;
            shelf.fails.set(fails);
            assert_eq!(round_when(&mut device, &shelf, now, NOW + passed).0, !fails);
            let waits = device.state.waits_for_lost_files();
            assert_eq!(waits, fails || passed <= DAY, "{steps:?} after {passed}");
            if !waits {
                ended += 1;
                break;
            }
        }
        tried += 1;
    }
    assert_eq!(tried, 27 * 27 * 27);
    assert!(ended > 1_000, "{ended}");
}

#[test]
fn a_lost_file_that_comes_back_and_is_lost_again_does_not_start_the_day_again() {
    let (mut device, shelf, id) = with_a_lost_deletion();
    shelf.put(&id, Now::Here);
    shelf.leaves.set(Some(id));
    assert!(!round_at(&mut device, &shelf, NOW + DAY / 2).0);
    assert_eq!(round_at(&mut device, &shelf, NOW + DAY), (true, vec![]));
    assert!(device.state.waits_for_lost_files());
    let (done, applied) = round_at(&mut device, &shelf, NOW + DAY + 1);
    assert_eq!((done, applied.len()), (true, 1));
    assert!(!device.state.waits_for_lost_files());
}

#[test]
fn a_backlog_that_is_interrupted_again_and_again_goes_on_in_parts_without_the_lost_files() {
    let files = files();
    let order = order_of(&Device::new(), &files);
    let at = |round| NOW + ROUND * Millis::from(round);
    let mut tried = 0;
    for code in 1..(1_u32 << files.len()) {
        let picked = files.iter().enumerate();
        let picked = picked.filter(|(n, _)| code >> n & 1 == 1);
        let lost: HashSet<String> = picked.map(|(_, (id, _))| id.clone()).collect();
        let nothing_left = lost.len() == files.len();
        let without = Shelf::whole(&files);
        without.away.replace(lost.clone());
        let mut usual = joined();
        let (_, as_usual) = round_at(&mut usual, &without, NOW);
        let mut complete = usual.clone();
        without.away.take();
        assert!(round_at(&mut complete, &without, NOW).0);
        for parts in splits(&order) {
            let case = format!("{lost:?} of {parts:?}");
            let shelf = split_into(&files, &parts);
            shelf.never_twice.replace(lost.clone());
            let mut device = joined();
            for round in 0..MOST_INTERRUPTIONS {
                let interrupted = round_at(&mut device, &shelf, at(round));
                assert_eq!(interrupted, (false, vec![]), "{case}");
                assert!(device.state.records.is_empty(), "{case}");
            }
            let (done, applied) = round_at(&mut device, &shelf, at(MOST_INTERRUPTIONS));
            assert!(done, "{case}");
            assert_eq!(shelf.read_at_once.get(), 0, "{case}");
            assert_eq!(device.state.records, usual.state.records, "{case}");
            assert_eq!(device.state.vv, usual.state.vv, "{case}");
            assert_eq!(device.state.files, usual.state.files, "{case}");
            assert_eq!(device.state.pending, lost.len() as u64, "{case}");
            if device.state.waits_for_lost_files() {
                assert!(applied.is_empty(), "{case}: {applied:?}");
            } else {
                assert_eq!(applied, as_usual, "{case}");
            }

            if !nothing_left {
                shelf.never_twice.take();
            }
            assert!(round_at(&mut device, &shelf, at(MOST_INTERRUPTIONS + 1)).0);
            let at_once = usize::from(nothing_left);
            assert_eq!(shelf.read_at_once.get(), at_once, "{case}");
            assert_eq!(device.state.records, complete.state.records, "{case}");
            assert_eq!(device.state.vv, complete.state.vv, "{case}");
            assert!(device.state.unapplied.is_empty(), "{case}");
            assert!(!device.state.waits_for_lost_files(), "{case}");
            tried += 1;
        }
    }
    assert_eq!(tried, 127 * 64);
}

#[test]
fn a_new_file_that_is_missed_while_sync_goes_on_without_others_holds_changes_back_too() {
    let files = files();
    let [older, deletion]: [String; 2] = only_here(&files).try_into().unwrap();
    let at = |round| NOW + ROUND * Millis::from(round);
    for parts in splits(&order_of(&Device::new(), &files)) {
        let case = format!("{parts:?}");
        let shelf = split_into(&files, &parts);
        shelf
            .never_twice
            .replace([older.clone(), deletion.clone()].into());
        shelf.put(&deletion, Now::Gone);
        let mut device = joined();
        for round in 0..MOST_INTERRUPTIONS {
            assert!(!round_at(&mut device, &shelf, at(round)).0, "{case}");
        }
        shelf.put(&deletion, Now::Here);
        let goes_on = round_at(&mut device, &shelf, at(MOST_INTERRUPTIONS));
        assert_eq!(goes_on, (true, vec![]), "{case}");

        shelf.never_twice.take();
        shelf.put(&deletion, Now::Downloading);
        let without = round_at(&mut device, &shelf, at(MOST_INTERRUPTIONS + 1));
        assert_eq!(without, (true, vec![]), "{case}: the deletion is missing");
        shelf.put(&deletion, Now::Here);
        let (done, applied) = round_at(&mut device, &shelf, at(MOST_INTERRUPTIONS + 2));
        assert_eq!((done, applied.len()), (true, 1), "{case}");
    }
}

#[test]
fn an_undone_pull_lists_the_keys_it_put_back() {
    let record = |seq| SyncRecord {
        h: crate::format_hlc(NOW, seq, "there"),
        v: serde_json::json!(seq),
        o: ("there".into(), seq),
    };
    let mut state = ScopeState::default();
    state.put_record("pin:t:1", record(1));
    let before = Before::of(&mut state);
    state.put_record("pin:t:2", record(2));
    state.drop_record("pin:t:1");
    assert_eq!(state.records_with("pin:").len(), 1);
    let during = state.inputs(String::new());
    before.put_back(&mut state);
    assert_ne!(state.inputs(String::new()), during);
    let found = state.records_with("pin:");
    assert_eq!(found, [(&"pin:t:1".to_owned(), &record(1))]);
}
