use super::*;
use proptest::prelude::*;

#[test]
fn a_delete_the_disk_refuses_removes_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let page = LocalPage {
        url: "https://a.example/".to_owned(),
        visit_count: 1,
        ..LocalPage::default()
    };
    let pages = [StorablePage::new(Browsing::Regular, &page).unwrap()];
    let store = LocalStore::open(folder.path()).unwrap();
    store.record_history(store.sync_ticket(), &pages).unwrap();
    let refuse_writes = "PRAGMA query_only = ON";
    store.disk.lock().execute_batch(refuse_writes).unwrap();

    assert!(store.delete_url(&page.url).is_err());
    assert!(store.query_instant("", 0, 9).is_empty());
    assert!(!folder.path().join(DATABASE_FILE).exists());

    store.record_history(store.sync_ticket(), &pages).unwrap();
    assert_eq!(store.query_instant("a.ex", 0, 9), [page]);
    drop(store);
    let next = LocalStore::open(folder.path()).unwrap();
    assert!(next.query_instant("", 0, 9).is_empty());
}

#[test]
fn replacing_the_history_keeps_a_changed_icon() {
    let folder = tempfile::tempdir().unwrap();
    let store = LocalStore::open(folder.path()).unwrap();
    let mut page = seen(&(0, 1, 0, 1_000));
    for icon in ["https://a.example/old.png", "https://a.example/new.png"] {
        page.favicon_url = Some(icon.to_owned());
        store
            .replace_history(&storable([page.clone()].into_iter()))
            .unwrap();
        assert_eq!(store.query_instant("", 0, 9), [page.clone()]);
    }
}

#[test]
fn nothing_is_stored_while_a_refused_delete_is_still_on_disk() {
    let folder = tempfile::tempdir().unwrap();
    let pages = storable([seen(&(0, 1, 0, 1_000))].into_iter());
    let store = LocalStore::open(folder.path()).unwrap();
    store.record_history(store.sync_ticket(), &pages).unwrap();
    let refuse_writes = "PRAGMA query_only = ON";
    store.disk.lock().execute_batch(refuse_writes).unwrap();
    let stuck = folder.path().join(format!("{DATABASE_FILE}-journal"));
    fs::create_dir(&stuck).unwrap();

    assert!(store.delete_url(URLS[0]).is_err());
    assert!(store.record_history(store.sync_ticket(), &pages).is_err());
    assert!(store.clear_all().is_err());
    assert!(store.query_instant("", 0, 9).is_empty());

    fs::remove_dir(&stuck).unwrap();
    store.record_history(store.sync_ticket(), &pages).unwrap();
    assert_eq!(store.query_instant("", 0, 9).len(), 1);
}

#[test]
fn a_ticket_from_before_a_reopen_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let store = LocalStore::open(folder.path()).unwrap();
    let asked = store.sync_ticket();
    store.clear_all().unwrap();
    drop(store);
    let store = LocalStore::open(folder.path()).unwrap();
    let late = store.record_history(asked, &[]);
    assert!(matches!(late, Err(LocalStoreError::Refused(_))));
}

#[test]
fn a_ticket_taken_while_a_delete_is_still_running_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let store = LocalStore::open(folder.path()).unwrap();
    let during = Mutex::new(None);
    let work: Work<'_> = &|_| {
        *during.lock() = Some(store.sync_ticket());
        Ok(Vec::new())
    };
    store.write(Change::Deletion, work).unwrap();
    let asked = during.lock().unwrap();
    assert!(store.record_history(asked, &[]).is_err());
    assert!(store.record_history(store.sync_ticket(), &[]).is_ok());
}

const URLS: [&str; 5] = [
    "https://a.example/",
    "https://www.a.example/two",
    "https://a.example/one",
    "https://sub.a.example/",
    "https://b.example:8080/",
];
const HOSTS: [&str; 3] = ["a.example", "sub.a.example", "b.example"];
const HOST_OF: [usize; 5] = [0, 0, 0, 1, 2];

type Seen = (usize, u32, u32, Millis);

#[derive(Clone, Debug)]
enum Step {
    Record(Vec<Seen>),
    Replace(Vec<Seen>),
    Bookmark(Vec<usize>),
    DeleteUrl(usize),
    DeleteHost(usize),
    DeleteSince(Millis),
    Clear,
    Ask,
    Answer(Vec<Seen>),
    Reopen,
}

struct World<'a> {
    folder: &'a Path,
    store: LocalStore,
    asked: Option<SyncTicket>,
    stale: bool,
    pages: BTreeMap<usize, LocalPage>,
}

fn without_syncing(folder: &Path) -> LocalStore {
    let store = LocalStore::open(folder).unwrap();
    let conn = store.disk.lock();
    conn.execute_batch("PRAGMA synchronous = OFF").unwrap();
    drop(conn);
    store
}

fn seen(&(at, visit_count, typed_count, last_visit_ms): &Seen) -> LocalPage {
    LocalPage {
        url: URLS[at].to_owned(),
        visit_count,
        typed_count,
        last_visit_ms,
        ..LocalPage::default()
    }
}

fn storable(pages: impl Iterator<Item = LocalPage>) -> Vec<StorablePage> {
    pages
        .map(|page| StorablePage::new(Browsing::Regular, &page).unwrap())
        .collect()
}

impl<'a> World<'a> {
    fn new(folder: &'a Path) -> Self {
        discard(&folder.join(DATABASE_FILE)).unwrap();
        World {
            folder,
            store: without_syncing(folder),
            asked: None,
            stale: false,
            pages: BTreeMap::new(),
        }
    }

    fn state(&self) -> String {
        let waiting = self.asked.map(|_| self.stale);
        format!("{waiting:?} {:?}", self.pages)
    }

    fn learn(&mut self, history: &[Seen]) {
        for row in history {
            let mut page = seen(row);
            page.is_bookmark = self.pages.get(&row.0).is_some_and(|page| page.is_bookmark);
            page.visit_count = page.visit_count.max(page.typed_count);
            if page.visit_count == 0 {
                page.last_visit_ms = 0;
            }
            self.pages.insert(row.0, page);
        }
        self.settle();
    }

    fn settle(&mut self) {
        self.pages
            .retain(|_, page| page.is_bookmark || page.visit_count > 0);
    }

    fn forget(&mut self, gone: impl Fn(usize, &LocalPage) -> bool) {
        for (&at, page) in &mut self.pages {
            if gone(at, page) {
                (page.visit_count, page.typed_count, page.last_visit_ms) = (0, 0, 0);
            }
        }
        self.settle();
        self.stale = true;
    }

    fn take(&mut self, step: &Step) {
        match step {
            Step::Record(history) => {
                let rows = storable(history.iter().map(seen));
                let now = self.store.sync_ticket();
                self.store.record_history(now, &rows).unwrap();
                self.learn(history);
            }
            Step::Replace(history) => {
                let rows = storable(history.iter().map(seen));
                self.store.replace_history(&rows).unwrap();
                self.forget(|at, _| history.iter().all(|row| row.0 != at));
                self.learn(history);
            }
            Step::Bookmark(marks) => {
                let rows = storable(marks.iter().map(|&at| seen(&(at, 0, 0, 0))));
                self.store.replace_bookmarks(&rows).unwrap();
                for page in self.pages.values_mut() {
                    page.is_bookmark = false;
                }
                for &at in marks {
                    let known = self.pages.entry(at);
                    known.or_insert_with(|| seen(&(at, 0, 0, 0))).is_bookmark = true;
                }
                self.settle();
            }
            &Step::DeleteUrl(gone) => {
                self.store.delete_url(URLS[gone]).unwrap();
                self.forget(|at, _| at == gone);
            }
            &Step::DeleteHost(host) => {
                self.store.delete_host(HOSTS[host]).unwrap();
                self.forget(|at, _| HOST_OF[at] == host);
            }
            &Step::DeleteSince(from) => {
                self.store.delete_since(from).unwrap();
                self.forget(|_, page| page.last_visit_ms >= from);
            }
            Step::Clear => {
                self.store.clear_all().unwrap();
                self.pages.clear();
                self.stale = true;
            }
            Step::Ask => {
                self.asked = Some(self.store.sync_ticket());
                self.stale = false;
            }
            Step::Answer(history) => {
                let Some(asked) = self.asked.take() else {
                    return;
                };
                let rows = storable(history.iter().map(seen));
                let answer = self.store.record_history(asked, &rows);
                assert_eq!(answer.is_err(), self.stale, "{answer:?}");
                if !self.stale {
                    self.learn(history);
                }
            }
            Step::Reopen => {
                self.reopen();
                self.stale = true;
            }
        }
    }

    fn reopen(&mut self) {
        let closed = LocalStore {
            path: PathBuf::new(),
            disk: Mutex::new(load(Path::new(":memory:")).unwrap().0),
            pages: RwLock::default(),
            deletions: AtomicU64::new(0),
            still_on_disk: AtomicBool::new(false),
        };
        drop(std::mem::replace(&mut self.store, closed));
        self.store = without_syncing(self.folder);
    }

    fn check(&self, after: &[Step]) {
        let kept = self.store.query_instant("", 0, usize::MAX);
        let kept: BTreeMap<_, _> = kept.into_iter().map(|p| (p.url.clone(), p)).collect();
        let expected = self.pages.values().map(|p| (p.url.clone(), p.clone()));
        assert_eq!(kept, expected.collect(), "after {after:?}");
    }

    fn check_erased(&self, after: &[Step]) {
        for suffix in ["", "-wal"] {
            let file = self.folder.join(format!("{DATABASE_FILE}{suffix}"));
            let bytes = fs::read(file).unwrap_or_default();
            for (at, url) in URLS.iter().enumerate() {
                let left = crate::suggest::finder(url).find(&bytes).is_some();
                let kept = self.pages.values().any(|page| page.url.starts_with(url));
                assert!(kept || !left, "{at} left in {suffix:?} after {after:?}");
            }
        }
    }
}

#[test]
fn every_reachable_state_survives_every_step() {
    let (old, new) = (1_000, 2_000);
    let mut steps = vec![Step::Clear, Step::Ask, Step::Reopen];
    for at in 0..2 {
        for row in [
            (at, 2, 0, old),
            (at, 1, 1, new),
            (at, 0, 1, new),
            (at, 0, 0, new),
        ] {
            steps.push(Step::Record(vec![row]));
        }
        steps.push(Step::Answer(vec![(at, 1, 1, new)]));
        steps.push(Step::DeleteUrl(at));
    }
    steps.extend([vec![], vec![0], vec![1], vec![0, 1]].map(Step::Bookmark));
    steps.extend([vec![], vec![(0, 2, 0, old)]].map(Step::Replace));
    steps.push(Step::Replace(vec![(0, 1, 1, new), (1, 2, 0, old)]));
    steps.extend([0, 2].map(Step::DeleteHost));
    steps.extend([0, new, new + 1].map(Step::DeleteSince));

    let folder = tempfile::tempdir().unwrap();
    let mut known = std::collections::BTreeSet::from([World::new(folder.path()).state()]);
    let mut waiting = std::collections::VecDeque::from([Vec::<Step>::new()]);
    let mut walked = 0;
    while let Some(path) = waiting.pop_front() {
        for step in &steps {
            let mut world = World::new(folder.path());
            path.iter().for_each(|step| world.take(step));
            world.take(step);
            let path = [path.as_slice(), std::slice::from_ref(step)].concat();
            world.check(&path);
            if !matches!(step, Step::Record(_) | Step::Answer(_) | Step::Ask) {
                world.check_erased(&path);
            }
            if known.insert(world.state()) {
                waiting.push_back(path.clone());
            }
            world.reopen();
            world.check(&path);
            walked += 1;
        }
    }
    assert_eq!((known.len(), walked), (108, 108 * steps.len()));
}

fn history() -> impl Strategy<Value = Vec<Seen>> {
    prop::collection::vec((0..URLS.len(), 0..5_u32, 0..3_u32, 1..7_i64), 1..4)
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => history().prop_map(Step::Record),
        1 => history().prop_map(Step::Replace),
        2 => prop::collection::hash_set(0..URLS.len(), 0..4)
            .prop_map(|marks| Step::Bookmark(marks.into_iter().collect())),
        1 => (0..URLS.len()).prop_map(Step::DeleteUrl),
        1 => (0..HOSTS.len()).prop_map(Step::DeleteHost),
        1 => (0..8_i64).prop_map(Step::DeleteSince),
        1 => Just(Step::Clear),
        2 => Just(Step::Ask),
        2 => history().prop_map(Step::Answer),
        1 => Just(Step::Reopen),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn long_walks_over_more_pages_match_the_same_model(
        steps in prop::collection::vec(step(), 1..24),
    ) {
        let folder = tempfile::tempdir().unwrap();
        let mut world = World::new(folder.path());
        for at in 0..steps.len() {
            world.take(&steps[at]);
            world.check(&steps[..=at]);
        }
        world.reopen();
        world.check(&steps);
    }
}
