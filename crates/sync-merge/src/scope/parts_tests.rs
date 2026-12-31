use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::json;

use super::*;
use crate::format_hlc;

pub(in crate::scope) const NOW: Millis = 1_790_000_000_000;
const ROOM: u64 = 100;

fn now() -> Millis {
    NOW
}

fn stamp(second: i64, device: &str) -> Hlc {
    format_hlc(NOW - 100_000 + second * 1_000, 0, device)
}

fn log(device: &str, seq: u64, key: &str, value: Value, second: i64) -> SyncFile {
    let op = Op {
        k: key.into(),
        h: stamp(second, device),
        v: value,
    };
    SyncFile::Log(LogFile {
        v: 1,
        kind: "log".into(),
        device: device.into(),
        seq,
        at: NOW - 100_000 + second * 1_000,
        ops: vec![op],
    })
}

fn with(file: SyncFile, key: &str, value: Value) -> SyncFile {
    let SyncFile::Log(mut log) = file else {
        unreachable!()
    };
    log.ops.push(Op {
        k: key.into(),
        h: log.ops[0].h.clone(),
        v: value,
    });
    SyncFile::Log(log)
}

fn snapshot(device: &str, vv: &[(&str, u64)], of: &[(&SyncFile, &str)]) -> SyncFile {
    let records = of.iter().map(|(file, key)| {
        let SyncFile::Log(log) = file else {
            unreachable!()
        };
        let op = log.ops.iter().find(|op| op.k == *key).unwrap();
        let record = SyncRecord {
            h: op.h.clone(),
            v: op.v.clone(),
            o: (log.device.clone(), log.seq),
        };
        ((*key).to_owned(), record)
    });
    SyncFile::Snapshot(SnapshotFile {
        v: 1,
        kind: "snapshot".into(),
        device: device.into(),
        at: NOW - 1_000,
        vv: vv.iter().map(|(d, seq)| ((*d).into(), *seq)).collect(),
        seen: BTreeMap::new(),
        records: records.collect(),
    })
}

pub(in crate::scope) fn files() -> Vec<(String, String)> {
    let older = log("C", 1, "kv:gone", json!("older"), 1);
    let set = log("A", 1, "kv:gone", json!("set, then deleted"), 2);
    let first = with(
        log("A", 2, "kv:one", json!("first"), 3),
        "kv:gone",
        Value::Null,
    );
    let newer = with(
        log("B", 1, "kv:one", json!("again"), 5),
        "kv:two",
        json!("on"),
    );
    let removed = log("A", 3, "kv:two", Value::Null, 6);
    let early = snapshot("A", &[("A", 1)], &[(&set, "kv:gone")]);
    let late = snapshot(
        "B",
        &[("A", 2), ("B", 1)],
        &[(&newer, "kv:one"), (&newer, "kv:two")],
    );
    [newer, late, set, older, early, removed, first]
        .iter()
        .enumerate()
        .map(|(n, file)| {
            let payload = match file {
                SyncFile::Log(log) => log_payload(log),
                SyncFile::Snapshot(snapshot) => snapshot_payload(snapshot),
            };
            (format!("file-{n}"), payload)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
    Fails,
    NothingRead,
    OneMissing,
}

pub(in crate::scope) struct Shelf {
    files: Vec<(String, String)>,
    sizes: Option<HashMap<String, u64>>,
    trouble: Cell<Option<(usize, Trouble)>>,
    pub(in crate::scope) away: RefCell<HashSet<String>>,
    pub(in crate::scope) gone: RefCell<HashSet<String>>,
    pub(in crate::scope) removed: RefCell<HashSet<String>>,
    pub(in crate::scope) leaves: Cell<Option<String>>,
    pub(in crate::scope) never_twice: RefCell<HashSet<String>>,
    pub(in crate::scope) read_at_once: Cell<usize>,
    pub(in crate::scope) fails: Cell<bool>,
    reads: RefCell<Vec<Vec<String>>>,
}

impl Shelf {
    pub(in crate::scope) fn whole(files: &[(String, String)]) -> Shelf {
        Shelf {
            files: files.to_vec(),
            sizes: None,
            trouble: Cell::new(None),
            away: RefCell::default(),
            gone: RefCell::default(),
            removed: RefCell::default(),
            leaves: Cell::new(None),
            never_twice: RefCell::default(),
            read_at_once: Cell::new(0),
            fails: Cell::new(false),
            reads: RefCell::default(),
        }
    }

    fn in_parts(files: &[(String, String)], sizes: HashMap<String, u64>) -> Shelf {
        Shelf {
            sizes: Some(sizes),
            ..Shelf::whole(files)
        }
    }

    fn list(&self, known: &[String]) -> Result<Listing, TransportError> {
        if self.fails.get() {
            return Err(TransportError::Failed("away".into()));
        }
        let (gone, removed) = (self.gone.borrow(), self.removed.borrow());
        let listed = self.files.iter();
        let listed = listed.filter(|(id, _)| !gone.contains(id) && !removed.contains(id));
        let new = listed.clone().filter(|(id, _)| !known.contains(id));
        let away = self.away.borrow();
        let (away, here): (Vec<_>, Vec<_>) = new.cloned().partition(|(id, _)| away.contains(id));
        Ok(Listing {
            files: here,
            pending: away.into_iter().map(|(id, _)| id).collect(),
            present: listed.map(|(id, _)| id.clone()).collect(),
            ..Listing::default()
        })
    }
}

impl Transport for Shelf {
    fn write(&self, _: &str, _: &str) -> Result<String, TransportError> {
        unreachable!()
    }

    fn remove(&self, _: &str, ids: &[String]) -> Result<(), TransportError> {
        self.removed.borrow_mut().extend(ids.iter().cloned());
        Ok(())
    }

    fn read(&self, _: &str, known: &[String]) -> Result<Listing, TransportError> {
        self.read_at_once.set(self.read_at_once.get() + 1);
        self.list(known)
    }

    fn part_bytes(&self) -> u64 {
        ROOM
    }

    fn overview(&self, _: &str, known: &[String]) -> Result<Overview, TransportError> {
        let mut listing = self.list(known)?;
        let Some(sizes) = &self.sizes else {
            return Ok(Overview::whole(listing));
        };
        let files = std::mem::take(&mut listing.files).into_iter();
        let outlined = files.map(|(id, payload)| Outline {
            bytes: sizes[&id],
            ..Outline::of(id, &payload)
        });
        Ok(Overview {
            too_much_at_once: outlined.collect(),
            listing,
        })
    }

    fn overview_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<Overview, TransportError> {
        let known: Vec<String> = known.keys().cloned().collect();
        self.overview(scope, &known)
    }

    fn read_files(&self, _: &str, ids: &[String]) -> Result<Vec<(String, String)>, TransportError> {
        self.away.borrow_mut().extend(self.leaves.take());
        let nth = self.reads.borrow().len();
        self.reads.borrow_mut().push(ids.to_vec());
        let trouble = self.trouble.get().filter(|(at, _)| *at == nth);
        let missing = match trouble {
            Some((_, Trouble::Fails)) => return Err(TransportError::Failed("away".into())),
            Some((_, Trouble::NothingRead)) => return Ok(Vec::new()),
            Some((_, Trouble::OneMissing)) => ids.get(ids.len() / 2),
            None => None,
        };
        let (away, never_twice) = (self.away.borrow(), self.never_twice.borrow());
        let wanted = ids
            .iter()
            .filter(|id| Some(*id) != missing && !away.contains(*id) && !never_twice.contains(*id));
        let find = |id: &String| self.files.iter().find(|(name, _)| name == id).cloned();
        Ok(wanted.filter_map(find).collect())
    }
}

#[derive(Clone)]
pub(in crate::scope) struct Device {
    pub(in crate::scope) state: ScopeState,
    clock: Hlc,
}

impl Device {
    pub(in crate::scope) fn new() -> Device {
        Device {
            state: ScopeState::default(),
            clock: Clock::with_now("ME", None, now).last(),
        }
    }

    fn pulls(&mut self, shelf: &Shelf) -> Result<Vec<String>, TransportError> {
        let mut clock = Clock::with_now("ME", Some(&self.clock), now);
        let options = ScopeOptions::default();
        let changed = pull(&mut self.state, shelf, "app", &mut clock, NOW, &options);
        self.clock = clock.last();
        changed.map(|keys| keys.into_iter().collect())
    }

    fn assert_same(&self, other: &Device, case: &str) {
        assert_eq!(self.state, other.state, "{case}");
        assert_eq!(self.state.files, other.state.files, "{case}");
        assert_eq!(self.state.seen, other.state.seen, "{case}");
        assert_eq!(self.state.pending, other.state.pending, "{case}");
        assert_eq!(self.state.damaged, other.state.damaged, "{case}");
    }
}

pub(in crate::scope) fn order_of(device: &Device, files: &[(String, String)]) -> Vec<String> {
    let sizes = files.iter().map(|(id, _)| (id.clone(), ROOM)).collect();
    let shelf = Shelf::in_parts(files, sizes);
    device.clone().pulls(&shelf).unwrap();
    shelf.reads.take().into_iter().flatten().collect()
}

pub(in crate::scope) fn splits(order: &[String]) -> Vec<Vec<Vec<String>>> {
    let cuts = order.len().saturating_sub(1);
    (0..1_u32 << cuts)
        .map(|code| {
            let mut parts = vec![vec![]];
            for (n, id) in order.iter().enumerate() {
                if n > 0 && code >> (n - 1) & 1 == 1 {
                    parts.push(vec![]);
                }
                parts.last_mut().unwrap().push(id.clone());
            }
            parts
        })
        .collect()
}

pub(in crate::scope) fn split_into(files: &[(String, String)], parts: &[Vec<String>]) -> Shelf {
    let mut sizes = HashMap::new();
    for part in parts {
        for (n, id) in part.iter().enumerate() {
            let rest = part.len() as u64 - 1;
            sizes.insert(id.clone(), if n == 0 { ROOM - rest } else { 1 });
        }
    }
    Shelf::in_parts(files, sizes)
}

fn devices_that_know_some(files: &[(String, String)]) -> Vec<(Device, Vec<(String, String)>)> {
    (0..1_u32 << files.len())
        .map(|code| {
            let known = |n: usize| code >> n & 1 == 1;
            let of = |wanted: bool| {
                let some = files.iter().enumerate();
                some.filter(move |(n, _)| known(*n) == wanted)
                    .map(|(_, file)| file.clone())
                    .collect::<Vec<_>>()
            };
            let mut device = Device::new();
            device.pulls(&Shelf::whole(&of(true))).unwrap();
            (device, of(false))
        })
        .collect()
}

#[test]
fn every_split_merges_exactly_what_one_go_merges() {
    let files = files();
    let mut tried = 0;
    for (device, new) in devices_that_know_some(&files) {
        let mut whole = device.clone();
        let changed = whole.pulls(&Shelf::whole(&files)).unwrap();
        let order = order_of(&device, &files);
        assert_eq!(order.len(), new.len());
        if new.is_empty() {
            continue;
        }
        for parts in splits(&order) {
            let shelf = split_into(&files, &parts);
            let mut split = device.clone();
            let case = format!("{parts:?}");
            assert_eq!(split.pulls(&shelf).unwrap(), changed, "{case}");
            assert_eq!(*shelf.reads.borrow(), parts, "each file is read once");
            split.assert_same(&whole, &case);
            assert_eq!(split.clock, whole.clock, "{case}");
            assert_eq!(split.state.unapplied, whole.state.unapplied, "{case}");
            shelf.reads.take();
            assert!(split.pulls(&shelf).unwrap().is_empty(), "{case}");
            assert!(shelf.reads.take().is_empty(), "{case}: nothing is left");
            tried += 1;
        }
    }
    assert_eq!(tried, (3_u32.pow(7) - 1) / 2);
}

#[test]
fn the_order_of_these_files_matters() {
    let files = files();
    let (late, early) = (files[1].clone(), files[4].clone());
    let ends_with = |rounds: &[Vec<(String, String)>]| {
        let mut device = Device::new();
        device.pulls(&Shelf::whole(&files[3..4])).unwrap();
        let mut there = files[3..4].to_vec();
        for new in rounds {
            there.extend(new.iter().cloned());
            device.pulls(&Shelf::whole(&there)).unwrap();
        }
        device.state.records.contains_key("kv:gone")
    };
    let together = ends_with(&[vec![late.clone(), early.clone()]]);
    assert!(!together);
    assert_eq!(
        ends_with(&[vec![early.clone()], vec![late.clone()]]),
        together
    );
    assert_ne!(ends_with(&[vec![late], vec![early]]), together);
}

#[test]
fn an_interrupted_round_leaves_no_trace_and_the_next_one_merges_everything() {
    let files = files();
    let mut tried = 0;
    for (mut device, new) in devices_that_know_some(&files) {
        if new.is_empty() {
            continue;
        }
        for key in ["kv:one", "kv:two", "kv:gone"] {
            let skipped = &mut device.state.skipped_oversized;
            skipped.insert(key.to_owned(), "an older stamp".to_owned());
        }
        let mut whole = device.clone();
        let changed = whole.pulls(&Shelf::whole(&files)).unwrap();
        for parts in splits(&order_of(&device, &files)) {
            for at in 0..parts.len() {
                for trouble in [Trouble::Fails, Trouble::NothingRead, Trouble::OneMissing] {
                    let case = format!("{trouble:?} at {at} of {parts:?}");
                    let shelf = split_into(&files, &parts);
                    shelf.trouble.set(Some((at, trouble)));
                    let mut device = device.clone();
                    let all = files.iter().map(|(id, _)| (id.clone(), NOW - 1));
                    device.state.damaged = all.collect();
                    let before = device.clone();
                    let problem = device.pulls(&shelf).unwrap_err();
                    let cancelled = problem == TransportError::Cancelled;
                    assert_eq!(cancelled, trouble != Trouble::Fails, "{case}");
                    assert_eq!(shelf.reads.take().len(), at + 1, "{case}");
                    device.assert_same(&before, &case);
                    assert!(device.state.unapplied.is_empty(), "{case}");
                    assert!(device.state.waits_for_lost_files(), "{case}");

                    shelf.trouble.set(None);
                    device.state.damaged.clear();
                    assert_eq!(device.pulls(&shelf).unwrap(), changed, "{case}");
                    device.assert_same(&whole, &case);
                    assert_eq!(device.clock, whole.clock, "{case}");
                    assert!(!device.state.waits_for_lost_files(), "{case}");
                    tried += 1;
                }
            }
        }
    }
    assert!(tried > 5_000, "{tried}");
}

pub(in crate::scope) type Apply = (IndexMap<String, Value>, Vec<String>);
type Applied = Rc<RefCell<Vec<Apply>>>;

struct Applying(Applied);

impl Adapter for Applying {
    fn prefix(&self) -> &str {
        "kv:"
    }

    fn extract(&mut self, _: &ExtractContext) -> Option<Extraction> {
        None
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        _: &ApplyRecords,
    ) -> bool {
        let changed = changed.iter().cloned().collect();
        self.0.borrow_mut().push((visible.clone(), changed));
        true
    }
}

fn round(device: &mut Device, shelf: &Shelf) -> (bool, Vec<Apply>) {
    round_at(device, shelf, NOW)
}

pub(in crate::scope) fn round_at(
    device: &mut Device,
    shelf: &Shelf,
    at: Millis,
) -> (bool, Vec<Apply>) {
    round_when(device, shelf, at, at)
}

thread_local! {
    static PASSED: Cell<Millis> = const { Cell::new(0) };
}

pub(in crate::scope) fn round_when(
    device: &mut Device,
    shelf: &Shelf,
    at: Millis,
    passed: Millis,
) -> (bool, Vec<Apply>) {
    PASSED.set(passed);
    let applied = Applied::default();
    let mut adapters: Vec<Box<dyn Adapter>> = vec![Box::new(Applying(applied.clone()))];
    let mut clock = Clock::with_now("ME", Some(&device.clock), now);
    let done = sync_scope(SyncScopeArgs {
        scope: "app",
        state: &mut device.state,
        transport: shelf,
        adapters: &mut adapters,
        clock: &mut clock,
        device: "ME",
        now: &|| at,
        options: ScopeOptions {
            through_sleep: &|| PASSED.get(),
            ..ScopeOptions::default()
        },
    });
    device.clock = clock.last();
    (done.is_ok(), applied.take())
}

#[test]
fn nothing_is_applied_before_every_part_is_merged() {
    let files = files();
    let joined = || {
        let mut device = Device::new();
        device.state.joined = true;
        device
    };
    let (done, whole) = round(&mut joined(), &Shelf::whole(&files));
    assert!(done);
    let [(wanted, wanted_keys)] = whole.as_slice() else {
        panic!("{whole:?}")
    };
    let order = order_of(&Device::new(), &files);
    for parts in splits(&order) {
        for at in 0..parts.len() {
            for trouble in [Trouble::Fails, Trouble::NothingRead, Trouble::OneMissing] {
                let case = format!("{trouble:?} at {at} of {parts:?}");
                let shelf = split_into(&files, &parts);
                shelf.trouble.set(Some((at, trouble)));
                let mut device = joined();
                assert_eq!(round(&mut device, &shelf), (false, vec![]), "{case}");
                shelf.trouble.set(None);
                shelf.reads.take();
                let (done, applied) = round(&mut device, &shelf);
                assert!(done, "{case}");
                let [(visible, keys)] = applied.as_slice() else {
                    panic!("{case}: {applied:?}")
                };
                assert_eq!((visible, keys), (wanted, wanted_keys), "{case}");
            }
        }
    }
}

#[test]
fn parts_stay_within_their_size_and_a_bigger_file_goes_alone() {
    let place = Place::Log {
        device: "A".into(),
        seq: 1,
    };
    for code in 0..6_usize.pow(5) {
        let sizes: Vec<u64> = (0..5)
            .map(|n| [1, 2, 40, 60, 100, 250][code / 6_usize.pow(n) % 6])
            .collect();
        let file = |(n, bytes): (usize, &u64)| Outline {
            id: n.to_string(),
            bytes: *bytes,
            place: None,
        };
        let files = sizes.iter().enumerate().map(file);
        let made = parts(files.map(|file| (file, place.clone())).collect(), ROOM);
        assert_eq!(made.concat(), ["0", "1", "2", "3", "4"]);
        for part in made {
            let bytes: u64 = part
                .iter()
                .map(|id| sizes[id.parse::<usize>().unwrap()])
                .sum();
            assert!(bytes <= ROOM || part.len() == 1, "{sizes:?}: {part:?}");
        }
    }
}

#[test]
fn a_set_aside_file_can_recover_without_restarting_the_wait() {
    let cases: Value = serde_json::from_str(include_str!("file_health_cases.json")).unwrap();
    let mut state = ScopeState::default();
    let mut clock = Clock::with_now("ME", None, now);
    let mut files = Vec::new();
    for step in cases
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .as_array()
        .unwrap()
    {
        let id = step[1].as_str().unwrap();
        let (seq, value) = if id == "a" {
            (1, "theirs")
        } else {
            (2, "late")
        };
        let SyncFile::Log(file) = log("A", seq, id, json!(value), seq as i64) else {
            unreachable!()
        };
        let payload = if step[2] == "damaged" {
            String::new()
        } else {
            log_payload(&file)
        };
        files.truncate(seq as usize - 1);
        files.push((id.to_owned(), payload));
        let shelf = Shelf::whole(&files);
        if step[2] == "pending" {
            shelf.away.borrow_mut().insert(id.to_owned());
        }
        pull(
            &mut state,
            &shelf,
            "app",
            &mut clock,
            NOW + step[0].as_i64().unwrap(),
            &ScopeOptions::default(),
        )
        .unwrap();
        assert_eq!(json!(state.files.get(id).map(|file| &file.k)), step[3]);
        assert_eq!(state.pending, step[4].as_u64().unwrap());
        assert_eq!(state.pending_since.is_some(), state.pending > 0);
        assert_eq!(!state.damaged.is_empty(), step[5].as_bool().unwrap());
        assert_eq!(
            json!(state.records.get(id).map(|record| &record.v)),
            step[6]
        );
    }
}
