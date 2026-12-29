use super::worker::{Job, Worker};
use super::*;
use crate::windows::BrowserWindow;
use crate::{DataDir, WindowId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const HOME: &str = "https://a.test/home";
const AWAY: &str = "https://a.test/away";
const WAIT: Duration = Duration::from_secs(30);
const ROOMY: SnapshotLimits = SnapshotLimits {
    each: 4096,
    total: 1 << 20,
    count: 8,
};

#[derive(Clone, Default)]
struct FakeDisk {
    files: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    refuse_writes: Rc<Cell<bool>>,
    refuse_removals: Rc<Cell<bool>>,
}

impl SnapshotDisk for FakeDisk {
    fn read(&self, name: &str, _: usize) -> Option<Arc<[u8]>> {
        self.files.borrow().get(name).map(|p| p.as_slice().into())
    }

    fn write(&mut self, name: &str, picture: &[u8]) -> bool {
        let allowed = !self.refuse_writes.get();
        if allowed {
            let mut files = self.files.borrow_mut();
            files.insert(name.to_owned(), picture.to_vec());
        }
        allowed
    }

    fn remove(&mut self, name: &str) -> bool {
        let allowed = !self.refuse_removals.get();
        if allowed {
            self.files.borrow_mut().remove(name);
        }
        allowed
    }

    fn sweep(&mut self, keep: &[String]) -> bool {
        let mut files = self.files.borrow_mut();
        let refused = self.refuse_removals.get();
        files.retain(|name, _| refused || keep.contains(name));
        files.keys().all(|name| keep.contains(name))
    }
}

impl FakeDisk {
    fn pictures(&self) -> BTreeSet<Vec<u8>> {
        self.files.borrow().values().cloned().collect()
    }
}

struct Rig {
    state: BrowserState,
    snapshots: TabSnapshots,
    worker: Worker<FakeDisk>,
}

impl Rig {
    fn new(state: BrowserState, disk: FakeDisk, visible: &[TabId], limits: SnapshotLimits) -> Rig {
        let (snapshots, worker) = TabSnapshots::on(disk, &state, visible, limits);
        Rig {
            state,
            snapshots,
            worker,
        }
    }

    fn step(&mut self) -> bool {
        let job: Option<Job> = self.worker.jobs.try_recv().ok();
        let worked = job.is_some();
        if let Some(job) = job {
            self.worker.perform(job);
        }
        worked
    }

    fn drain(&mut self) {
        while self.step() {}
    }

    fn store(&self, tab: &TabId, trust: PageTrust, picture: &[u8]) -> bool {
        let page = SnapshotPage::of(self.state.tab(tab.as_str()).expect("an open tab"));
        self.snapshots
            .store(&self.state, page, trust, picture.into())
    }

    fn cached(&self, tab: &TabId) -> Option<Arc<[u8]>> {
        self.snapshots.cached(self.state.tab(tab.as_str())?)
    }

    fn relaunch(self, visible: &[TabId], limits: SnapshotLimits) -> Rig {
        let mut next = Rig::new(self.state, self.worker.disk, visible, limits);
        next.drain();
        next
    }
}

fn id(n: usize) -> TabId {
    TabId::new(format!("t{n}"))
}

fn add_window(state: &mut BrowserState, window: &str, kind: WindowKind, profile: &ProfileId) {
    let window = WindowId::new(window);
    let made = BrowserWindow::new(window.clone(), kind, profile.clone(), 0);
    Arc::make_mut(&mut state.windows).insert(window, Arc::new(made));
}

fn add_tab(state: &mut BrowserState, tab: TabId, window: &str, profile: &ProfileId, url: &str) {
    let made = Tab::new(tab.clone(), WindowId::new(window), profile.clone(), url, 0);
    Arc::make_mut(&mut state.tabs).insert(tab, Arc::new(made));
}

fn work() -> ProfileId {
    ProfileId::new("work")
}

fn open_tabs(count: usize) -> BrowserState {
    let mut state = BrowserState::default();
    add_window(&mut state, "w", WindowKind::Main, &work());
    for n in 0..count {
        add_tab(&mut state, id(n), "w", &work(), HOME);
    }
    state
}

fn go(state: &mut BrowserState, tab: &TabId, url: &str) {
    let tab = Arc::make_mut(&mut state.tabs)
        .get_mut(tab.as_str())
        .expect("an open tab");
    Arc::make_mut(tab).url = url.to_owned();
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Store(usize),
    Flag(usize),
    Navigate(usize),
    Close(usize),
    ForgetHome,
    ForgetProfile,
    Live(usize),
    Work,
}

const OPS: [Op; 13] = [
    Op::Store(0),
    Op::Store(1),
    Op::Flag(0),
    Op::Navigate(0),
    Op::Navigate(1),
    Op::Close(0),
    Op::Close(1),
    Op::ForgetHome,
    Op::ForgetProfile,
    Op::Live(0),
    Op::Live(1),
    Op::Work,
    Op::Work,
];

struct Walk {
    rig: Rig,
    current: BTreeMap<TabId, (String, u8)>,
    live: BTreeSet<TabId>,
    next: u8,
}

impl Walk {
    fn begin() -> Walk {
        let mut seed = Rig::new(open_tabs(2), FakeDisk::default(), &[], ROOMY);
        let mut current = BTreeMap::new();
        for n in 0..2 {
            assert!(seed.store(&id(n), PageTrust::Ordinary, &[n as u8]));
            current.insert(id(n), (HOME.to_owned(), n as u8));
        }
        seed.drain();
        let disk = seed.worker.disk;
        Walk {
            rig: Rig::new(seed.state, disk, &[id(0), id(1)], ROOMY),
            current,
            live: BTreeSet::new(),
            next: 2,
        }
    }

    fn apply(&mut self, op: Op) {
        let open = |rig: &Rig, n: usize| rig.state.tab(id(n).as_str()).map(|t| t.url.clone());
        match op {
            Op::Store(n) => {
                let Some(url) = open(&self.rig, n) else {
                    return;
                };
                assert!(self.rig.store(&id(n), PageTrust::Ordinary, &[self.next]));
                self.current.insert(id(n), (url, self.next));
                self.next += 1;
            }
            Op::Flag(n) => {
                if open(&self.rig, n).is_some() {
                    assert!(!self.rig.store(&id(n), PageTrust::Sensitive, &[99]));
                    self.current.remove(&id(n));
                }
            }
            Op::Navigate(n) => {
                let Some(url) = open(&self.rig, n) else {
                    return;
                };
                go(
                    &mut self.rig.state,
                    &id(n),
                    if url == HOME { AWAY } else { HOME },
                );
                self.rig.snapshots.retain_open(&self.rig.state);
                self.current.remove(&id(n));
            }
            Op::Close(n) => {
                Arc::make_mut(&mut self.rig.state.tabs).retain(|tab, _| *tab != id(n));
                self.rig.snapshots.retain_open(&self.rig.state);
                self.current.remove(&id(n));
            }
            Op::ForgetHome => {
                let urls = [format!("{HOME}#part")];
                self.rig.snapshots.forget_pages(&work(), &urls);
                self.current.retain(|_, (url, _)| url != HOME);
            }
            Op::ForgetProfile => {
                self.rig.snapshots.forget_profile(&work());
                self.current.clear();
            }
            Op::Live(n) => {
                self.rig.snapshots.live(&id(n));
                self.live.insert(id(n));
            }
            Op::Work => {
                self.rig.step();
            }
        }
    }

    fn check_painting(&self, path: &[Op]) {
        for tab in [id(0), id(1)] {
            if let Some(shown) = self.rig.cached(&tab) {
                assert!(!self.live.contains(&tab), "{path:?} painted over a page");
                let current = self.current.get(&tab).map(|(_, picture)| *picture);
                assert_eq!(current, Some(shown[0]), "{path:?} painted a dropped one");
            }
        }
    }
}

#[test]
fn no_order_of_events_and_disk_work_keeps_or_paints_a_dropped_snapshot() {
    const DEPTH: u32 = 4;
    for walk in 0..OPS.len().pow(DEPTH) {
        let path: Vec<Op> = (0..DEPTH)
            .map(|at| OPS[walk / OPS.len().pow(at) % OPS.len()])
            .collect();
        let mut walk = Walk::begin();
        for op in &path {
            walk.apply(*op);
            walk.check_painting(&path);
        }
        walk.rig.drain();
        walk.check_painting(&path);
        let expected: BTreeSet<Vec<u8>> = walk.current.values().map(|(_, p)| vec![*p]).collect();
        assert_eq!(walk.rig.worker.disk.pictures(), expected, "{path:?}");
        let next = walk.rig.relaunch(&[id(0), id(1)], ROOMY);
        for tab in [id(0), id(1)] {
            let painted = next.cached(&tab).map(|p| p[0]);
            let current = walk.current.get(&tab).map(|(_, p)| *p);
            assert_eq!(painted, current, "{path:?} after a relaunch");
        }
    }
}

#[test]
fn every_store_order_stays_in_budget_and_evicts_the_least_recently_used() {
    const TABS: usize = 4;
    const DEPTH: u32 = 6;
    let two = SnapshotLimits {
        each: 4096,
        total: 1 << 20,
        count: 2,
    };
    let tight = SnapshotLimits {
        each: HEADER_LEN + 10,
        total: 2 * (HEADER_LEN + 10),
        count: TABS,
    };
    for limits in [two, tight] {
        for walk in 0..TABS.pow(DEPTH) {
            let mut rig = Rig::new(open_tabs(TABS), FakeDisk::default(), &[], limits);
            let mut recent: Vec<usize> = Vec::new();
            for at in 0..DEPTH {
                let tab = walk / TABS.pow(at) % TABS;
                assert!(rig.store(&id(tab), PageTrust::Ordinary, &[tab as u8; 10]));
                recent.retain(|t| *t != tab);
                recent.push(tab);
                recent.drain(..recent.len().saturating_sub(2));
                if at % 2 == 0 {
                    rig.drain();
                }
            }
            rig.drain();
            let kept: BTreeSet<Vec<u8>> = recent.iter().map(|t| vec![*t as u8; 10]).collect();
            assert_eq!(rig.worker.disk.pictures(), kept, "{walk}");
        }
    }
}

#[test]
fn a_shown_page_outlasts_one_nobody_looked_at() {
    let two = SnapshotLimits { count: 2, ..ROOMY };
    let mut rig = Rig::new(open_tabs(3), FakeDisk::default(), &[], two);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"0"));
    assert!(rig.store(&id(1), PageTrust::Ordinary, b"1"));
    rig.drain();
    let mut rig = rig.relaunch(&[id(0), id(1)], two);
    assert_eq!(rig.cached(&id(0)).as_deref(), Some(&b"0"[..]));
    rig.snapshots.live(&id(0));
    assert!(rig.store(&id(2), PageTrust::Ordinary, b"2"));
    rig.drain();
    let kept = BTreeSet::from([b"0".to_vec(), b"2".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept);
}

#[test]
fn a_picture_that_was_read_outlasts_one_nobody_read() {
    let two = SnapshotLimits { count: 2, ..ROOMY };
    let mut rig = Rig::new(open_tabs(3), FakeDisk::default(), &[], two);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"0"));
    assert!(rig.store(&id(1), PageTrust::Ordinary, b"1"));
    rig.drain();
    let mut rig = rig.relaunch(&[id(0), id(1)], two);
    assert_eq!(rig.cached(&id(0)).as_deref(), Some(&b"0"[..]));
    assert!(rig.store(&id(2), PageTrust::Ordinary, b"2"));
    rig.drain();
    let kept = BTreeSet::from([b"0".to_vec(), b"2".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept);
    assert_eq!(rig.cached(&id(0)).as_deref(), Some(&b"0"[..]));
}

#[test]
fn an_oversized_or_empty_picture_is_refused() {
    for (each, total) in [(HEADER_LEN + 4, 4096), (4096, HEADER_LEN + 4)] {
        let limits = SnapshotLimits {
            each,
            total,
            count: 8,
        };
        let rig = Rig::new(open_tabs(1), FakeDisk::default(), &[], limits);
        assert!(rig.store(&id(0), PageTrust::Ordinary, &[1; 4]));
        assert!(!rig.store(&id(0), PageTrust::Ordinary, &[1; 5]));
        assert!(!rig.store(&id(0), PageTrust::Ordinary, &[]));
    }
}

#[test]
fn a_late_picture_of_a_page_the_tab_left_is_refused_and_keeps_the_new_one() {
    let mut rig = Rig::new(open_tabs(1), FakeDisk::default(), &[], ROOMY);
    let left = SnapshotPage::of(rig.state.tab("t0").expect("a tab"));
    go(&mut rig.state, &id(0), AWAY);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"away"));
    let late: Arc<[u8]> = b"home".as_slice().into();
    let ordinary = PageTrust::Ordinary;
    assert!(!rig.snapshots.store(&rig.state, left, ordinary, late));
    rig.drain();
    let kept = BTreeSet::from([b"away".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept);
}

#[test]
fn a_refused_write_leaves_no_older_picture() {
    let mut rig = Rig::new(open_tabs(1), FakeDisk::default(), &[], ROOMY);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"old"));
    rig.drain();
    rig.worker.disk.refuse_writes.set(true);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"new"));
    rig.drain();
    assert!(rig.worker.disk.pictures().is_empty());
}

#[test]
fn nothing_new_is_written_until_a_refused_removal_goes_through() {
    let one = SnapshotLimits { count: 1, ..ROOMY };
    let mut rig = Rig::new(open_tabs(3), FakeDisk::default(), &[], one);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"0"));
    rig.drain();
    rig.worker.disk.refuse_removals.set(true);
    for n in [1, 2, 0] {
        assert!(rig.store(&id(n), PageTrust::Ordinary, b"later"));
        rig.drain();
        let kept = BTreeSet::from([b"0".to_vec()]);
        assert_eq!(rig.worker.disk.pictures(), kept, "never over one file");
    }
    rig.worker.disk.refuse_removals.set(false);
    assert!(rig.store(&id(1), PageTrust::Ordinary, b"1"));
    rig.drain();
    let kept = BTreeSet::from([b"1".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept, "the refused one is gone");
}

#[test]
fn a_file_that_stays_refused_waits_in_the_retry_list_once() {
    let mut rig = Rig::new(open_tabs(1), FakeDisk::default(), &[], ROOMY);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"old"));
    rig.drain();
    rig.worker.disk.refuse_removals.set(true);
    for _ in 0..5 {
        assert!(rig.store(&id(0), PageTrust::Ordinary, b"new"));
        rig.drain();
        assert_eq!(rig.worker.stuck.len(), 1);
    }
    rig.worker.disk.refuse_removals.set(false);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"new"));
    rig.drain();
    assert!(rig.worker.stuck.is_empty());
    let kept = BTreeSet::from([b"new".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept);
}

#[test]
fn nothing_is_written_until_the_launch_sweep_clears_what_it_left() {
    let one = SnapshotLimits { count: 1, ..ROOMY };
    let mut rig = Rig::new(open_tabs(2), FakeDisk::default(), &[], one);
    assert!(rig.store(&id(0), PageTrust::Ordinary, b"left over"));
    rig.drain();
    rig.worker.disk.refuse_removals.set(true);
    let mut rig = rig.relaunch(&[], one);
    assert!(rig.store(&id(1), PageTrust::Ordinary, b"early"));
    rig.drain();
    let kept = BTreeSet::from([b"left over".to_vec()]);
    assert_eq!(rig.worker.disk.pictures(), kept, "never over one file");
    rig.worker.disk.refuse_removals.set(false);
    for picture in [b"first", b"again"] {
        assert!(rig.store(&id(1), PageTrust::Ordinary, picture));
        rig.drain();
        let kept = BTreeSet::from([picture.to_vec()]);
        assert_eq!(rig.worker.disk.pictures(), kept, "the sweep is done");
    }
}

#[test]
fn a_real_folder_survives_a_relaunch_and_drops_what_it_does_not_know() {
    let dir = tempfile::tempdir().expect("a folder");
    let data = DataDir::new(dir.path());
    let folder = data.folder(FOLDER).expect("a name");
    let state = open_tabs(3);
    let open = |visible: &[TabId]| {
        let snapshots = TabSnapshots::open(&data, &state, visible, ROOMY).expect("a worker");
        assert!(snapshots.flush(WAIT));
        snapshots
    };
    let snapshots = open(&[]);
    for n in 0..3 {
        let page = SnapshotPage::of(state.tab(id(n).as_str()).expect("a tab"));
        let picture: Arc<[u8]> = vec![n as u8].into();
        assert!(snapshots.store(&state, page, PageTrust::Ordinary, picture));
    }
    assert!(snapshots.flush(WAIT));
    assert_eq!(folder.list("").len(), 3);
    drop(snapshots);
    let [whole, damaged] = [0, 1].map(|n| state.tab(id(n).as_str()).expect("a tab"));
    let path = folder.path(&SnapshotPage::of(damaged).file_name());
    std::fs::write(path.expect("a name"), b"ARTSv1 cut short").expect("a damaged file");
    std::fs::write(folder.root().join(".stray.tmp"), b"half").expect("a leftover");
    let snapshots = open(&[id(0), id(1)]);
    assert_eq!(snapshots.cached(whole).as_deref(), Some(&[0][..]));
    assert!(snapshots.cached(damaged).is_none());
    assert_eq!(folder.list(""), [SnapshotPage::of(whole).file_name()]);
    snapshots.live(&id(0));
    assert!(snapshots.cached(whole).is_none());
    snapshots.forget_profile(&work());
    assert!(snapshots.flush(WAIT));
    assert!(folder.list("").is_empty());
}
