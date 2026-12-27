use std::cell::{Cell, RefCell};

use super::*;

const NOW: Millis = 1_790_000_000_000;
const MINUTE: Millis = 60_000;
const IDS: [&str; 5] = ["A", "B", "C", "D", "E"];

thread_local! {
    static CLOCK: Cell<Millis> = const { Cell::new(0) };
}

#[derive(Default)]
struct Folder(RefCell<Vec<String>>);

impl Transport for Folder {
    fn write(&self, _: &str, payload: &str) -> Result<String, TransportError> {
        self.0.borrow_mut().push(payload.to_owned());
        Ok(format!("snapshot {}", self.0.borrow().len()))
    }

    fn read(&self, _: &str, _: &[String]) -> Result<Listing, TransportError> {
        unreachable!()
    }

    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

fn file(d: &str, k: FileKind, s: Option<u64>, at: Millis) -> FileMeta {
    let vv = (k == FileKind::Snapshot).then(BTreeMap::new);
    let (d, b) = (d.to_owned(), Some(100));
    FileMeta { d, k, s, vv, at, b }
}

fn due(devices: &[&str], newest: Option<&str>) -> ScopeState {
    let mut state = ScopeState::default();
    let old = NOW - 60 * MINUTE;
    for device in devices {
        state.vv.insert((*device).to_owned(), 41);
        for s in 1..=41 {
            let log = file(device, FileKind::Log, Some(s), old);
            state.files.insert(format!("{device}{s}"), log);
        }
    }
    if let Some(device) = newest {
        let snapshot = file(device, FileKind::Snapshot, None, old);
        state.files.insert("old snapshot".to_owned(), snapshot);
    }
    state
}

fn writes(state: &mut ScopeState, folder: &Folder, device: &str, minute: Millis) -> bool {
    CLOCK.set(minute * MINUTE);
    let mut options = ScopeOptions {
        through_sleep: &|| CLOCK.get(),
        ..ScopeOptions::default()
    };
    let now = NOW + minute * MINUTE;
    compact(state, folder, "app", device, now, &mut options, false).unwrap()
}

#[test]
fn one_snapshot_is_written_whichever_computers_are_on_and_whoever_wrote_the_last_one() {
    let mut tried = 0;
    for count in 1..=IDS.len() {
        let devices = &IDS[..count];
        let newest = devices.iter().copied().map(Some).chain([None, Some("Z")]);
        for newest in newest {
            for on in 1..1_u32 << count {
                for arrives_after in [0, 1, 5] {
                    let on = |n: &usize| on & (1 << n) != 0;
                    let folder = Folder::default();
                    let mut states: Vec<_> = devices.iter().map(|_| due(devices, newest)).collect();
                    let mut written: Vec<(Millis, &str)> = Vec::new();
                    for minute in 0..=12 {
                        for n in (0..count).filter(on) {
                            for (at, by) in &written {
                                if minute > at + arrives_after {
                                    let mut new =
                                        file(by, FileKind::Snapshot, None, NOW + at * MINUTE);
                                    new.vv = Some(states[n].vv.clone());
                                    states[n].files.insert(format!("new from {by}"), new);
                                }
                            }
                            if writes(&mut states[n], &folder, devices[n], minute) {
                                written.push((minute, devices[n]));
                            }
                        }
                    }
                    let case = format!("{devices:?}, last by {newest:?}, {written:?}");
                    if arrives_after == 5 {
                        assert!(!written.is_empty(), "{case}");
                    } else {
                        assert_eq!(written.len(), 1, "{case}");
                    }
                    let last_is_on = (0..count).filter(on).any(|n| Some(devices[n]) == newest);
                    if last_is_on {
                        assert_eq!(written[0], (0, newest.unwrap()), "{case}");
                    }
                    tried += 1;
                }
            }
        }
    }
    assert_eq!(tried, 3 * (3 + 3 * 4 + 7 * 5 + 15 * 6 + 31 * 7));
}

#[test]
fn nobody_waits_longer_than_ten_minutes_however_many_computers_there_are() {
    let many: Vec<String> = (0..30).map(|n| format!("{n:02}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for device in &many {
        let (mut state, folder) = (due(&many, Some("00")), Folder::default());
        let first = (0..60).find(|at| writes(&mut state, &folder, device, *at));
        assert!(first.is_some_and(|at| at <= 10), "{device}: {first:?}");
    }
}

#[test]
fn a_wait_starts_over_once_a_snapshot_has_arrived() {
    let (mut state, folder) = (due(&["A", "B"], Some("A")), Folder::default());
    assert!(!writes(&mut state, &folder, "B", 0));
    let arrived = file("A", FileKind::Snapshot, None, NOW + MINUTE);
    state.files.insert("new".to_owned(), arrived);
    assert!(!writes(&mut state, &folder, "B", 5));
    assert!(!writes(&mut state, &folder, "B", 11), "due again");
    assert!(!writes(&mut state, &folder, "B", 12));
    assert!(writes(&mut state, &folder, "B", 13));
}

#[test]
fn a_computer_waits_its_turn_after_the_newest_snapshot_however_it_sleeps_or_reloads() {
    let minutes = [0, 5, 10, 11, 12, 13, 14, 15];
    for looks in 0..1_u32 << minutes.len() {
        for reloads in [false, true] {
            let (state, folder) = (due(&["A", "B"], Some("A")), Folder::default());
            let mut scopes = IndexMap::from([("app".to_owned(), state)]);
            let mut looked: Vec<Millis> = Vec::new();
            let mut wrote = None;
            for (n, minute) in minutes.into_iter().enumerate() {
                if minute == 5 {
                    let arrived = file("A", FileKind::Snapshot, None, NOW + MINUTE);
                    scopes["app"].files.insert("new".to_owned(), arrived);
                }
                if looks & (1 << n) == 0 || wrote.is_some() {
                    continue;
                }
                if reloads {
                    let saved = scopes.clone();
                    put_back(&mut scopes, saved);
                }
                looked.push(minute);
                if writes(&mut scopes["app"], &folder, "B", minute) {
                    wrote = Some(minute);
                }
            }
            let due_at = minutes.into_iter().enumerate();
            let due_at: Vec<Millis> = due_at
                .filter(|(n, minute)| looks & (1 << n) != 0 && *minute >= 11)
                .map(|(_, minute)| minute)
                .collect();
            let turn = due_at.first().map(|first| first + 2);
            let expected = due_at.iter().copied().find(|at| Some(*at) >= turn);
            assert_eq!(wrote, expected, "looked at {looked:?}, reloads: {reloads}");
        }
    }
}
