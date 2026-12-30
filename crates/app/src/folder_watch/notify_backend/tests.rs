use super::*;
use crate::folder_watch::streams::{self, WatchMode};
use crate::folder_watch::tests::{mkdir, tmp_sub};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static WATCH_REBUILD_STRESS: Mutex<()> = Mutex::new(());

pub(super) struct OpenWatch(Arc<std::sync::atomic::AtomicUsize>);

impl OpenWatch {
    pub(super) fn note(shared: &Shared) -> Arc<Self> {
        shared.open.fetch_add(1, Ordering::AcqRel);
        Arc::new(OpenWatch(Arc::clone(&shared.open)))
    }
}

impl Drop for OpenWatch {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl FolderWatcher {
    #[cfg(not(windows))]
    pub(crate) fn assert_watches_entries(&self, folder: &Path) {
        let writes = (inotify::WatchMask::MODIFY | inotify::WatchMask::CLOSE_WRITE).bits();
        let masks = inotify_masks(folder);
        assert_eq!(masks.len(), 1);
        assert_eq!(masks[0] & writes, writes);
        for entry in fs::read_dir(folder).unwrap() {
            let child = entry.unwrap().path();
            assert!(inotify_masks(&child).is_empty(), "{child:?}");
        }
    }

    pub(crate) fn open_watches(&self) -> Arc<std::sync::atomic::AtomicUsize> {
        Arc::clone(&self.shared.open)
    }
}

fn let_go(watcher: FolderWatcher) {
    let open = watcher.open_watches();
    drop(watcher);
    let until = Instant::now() + Duration::from_secs(60);
    while open.load(Ordering::Acquire) != 0 {
        assert!(Instant::now() < until, "the watch never let go");
        std::thread::yield_now();
    }
}

#[test]
fn a_watch_counts_as_open_until_it_has_let_go_of_its_folder() {
    let (dir, plugins) = tmp_sub("data/plugins");
    let data = dir.path().join("data");
    let watcher = FolderWatcher::new(Box::new(|_| {}));
    let open = watcher.open_watches();
    assert_eq!(open.load(Ordering::Acquire), 0);
    watcher.watch(vec![to_s(&plugins)]);
    assert_eq!(open.load(Ordering::Acquire), 1);
    let_go(watcher);
    fs::rename(&data, dir.path().join("moved")).unwrap();
}

fn to_s(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn reports(watcher: &FolderWatcher) -> impl Fn(notify::Result<notify::Event>) + use<> {
    noticing(&watcher.shared, &watcher.shared.state.lock())
}

thread_local! {
    pub(super) static REFUSES_THREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Refuse,
    Allow,
    TimerFires,
    WatchOne,
    WatchTwo,
    Stop,
    Drop,
}

const STEPS: [Step; 7] = [
    Step::Refuse,
    Step::Allow,
    Step::TimerFires,
    Step::WatchOne,
    Step::WatchTwo,
    Step::Stop,
    Step::Drop,
];

type State = (bool, bool, bool, bool, Vec<String>);

fn state_after(steps: &[Step], folders: &[String; 2]) -> State {
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::not_started(
        false,
        Box::new(move |hits| {
            let _ = tx.send(hits);
        }),
    );
    let weak = Arc::downgrade(&watcher.shared);
    let refuse = |refuses| {
        if let Some(shared) = weak.upgrade() {
            shared.refuses_threads.store(refuses, Ordering::Release);
        }
    };
    let mut refuses = true;
    refuse(true);
    let mut pending = start_delivering(&watcher.shared).is_err();
    let mut watcher = Some(watcher);
    let (mut watched, mut started) = (Vec::new(), false);
    for step in steps {
        match step {
            Step::Refuse | Step::Allow => {
                refuses = *step == Step::Refuse;
                refuse(refuses);
            }
            Step::TimerFires if pending => {
                pending = start_again(&weak) == Start::Refused;
                assert_eq!(pending, watcher.is_some() && refuses, "{steps:?}");
                started = watcher.is_some() && !refuses;
                if started && !watched.is_empty() {
                    let hit = rx.recv_timeout(Duration::from_secs(60));
                    assert_eq!(hit.as_ref(), Ok(&watched), "{steps:?}");
                }
            }
            Step::TimerFires => {}
            Step::WatchOne | Step::WatchTwo => {
                if let Some(watcher) = &watcher {
                    watched = vec![folders[usize::from(*step == Step::WatchTwo)].clone()];
                    watcher.watch(watched.clone());
                }
            }
            Step::Stop => {
                if let Some(watcher) = &watcher {
                    watched.clear();
                    watcher.stop();
                }
            }
            Step::Drop => {
                watched.clear();
                watcher = None;
            }
        }
        if let Some(watcher) = &watcher {
            let live = started && !watched.is_empty();
            assert_eq!(watcher.watching(), live, "{steps:?}");
        }
    }
    let state = (started, pending, refuses, watcher.is_some(), watched);
    drop(watcher);
    let until = Instant::now() + Duration::from_secs(60);
    while weak.strong_count() > 0 {
        assert!(Instant::now() < until, "the watcher never ends: {steps:?}");
        std::thread::yield_now();
    }
    assert_eq!(start_again(&weak), Start::Settled, "{steps:?}");
    state
}

#[test]
fn no_order_of_refusals_watches_and_drops_leaves_a_watcher_silent_or_running() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folders = [to_s(one.path()), to_s(two.path())];
    let mut seen = std::collections::HashSet::from([state_after(&[], &folders)]);
    let mut paths = vec![Vec::new()];
    while let Some(path) = paths.pop() {
        for step in STEPS {
            let next = [path.as_slice(), &[step]].concat();
            if seen.insert(state_after(&next, &folders)) {
                paths.push(next);
            }
        }
    }
    assert!(seen.len() >= 16, "only {} states", seen.len());
}

#[test]
fn a_watcher_without_a_thread_starts_by_itself_and_reports_what_it_missed() {
    let dir = tempfile::tempdir().unwrap();
    REFUSES_THREADS.set(true);
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::new(Box::new(move |hits| {
        let _ = tx.send(hits);
    }));
    REFUSES_THREADS.set(false);
    let roots = vec![to_s(dir.path())];
    watcher.watch(roots.clone());
    assert!(!watcher.watching());
    std::fs::write(dir.path().join("missed"), "1").unwrap();
    assert!(rx.try_recv().is_err());
    let shared = &watcher.shared;
    shared
        .refuses_threads
        .store(false, std::sync::atomic::Ordering::Release);
    let hit = rx.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(hit, roots);
    assert!(watcher.watching());
}

fn watch_channel(paths: &[PathBuf]) -> (FolderWatcher, mpsc::Receiver<Vec<String>>, Vec<String>) {
    let roots: Vec<String> = paths.iter().map(|p| to_s(p)).collect();
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::new(Box::new(move |hits| {
        let _ = tx.send(hits);
    }));
    watcher.watch(roots.clone());
    assert!(watcher.watching());
    (watcher, rx, roots)
}

fn changed_paths_channel(paths: &[PathBuf]) -> (FolderWatcher, mpsc::Receiver<Vec<String>>) {
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::with_changed_paths(
        Duration::ZERO,
        Box::new(move |hits| {
            let _ = tx.send(hits);
        }),
    );
    watcher.watch_paths(paths.to_vec());
    assert!(watcher.watching());
    (watcher, rx)
}

fn held_clock(watcher: &FolderWatcher) -> Arc<Mutex<Duration>> {
    let start = Instant::now();
    let offset = Arc::new(Mutex::new(Duration::ZERO));
    watcher.shared.clock.set({
        let offset = Arc::clone(&offset);
        move || start + *offset.lock()
    });
    offset
}

fn expect_hit(rx: &mpsc::Receiver<Vec<String>>, roots: &[String], what: &str) {
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect(what), roots);
}

fn verify_live_write(
    watcher: &FolderWatcher,
    rx: &mpsc::Receiver<Vec<String>>,
    roots: &[String],
    folder: &Path,
    what: &str,
) {
    watcher.flush();
    while rx.try_recv().is_ok() {}
    fs::write(folder.join("plugin.json"), "{}").unwrap();
    expect_hit(rx, roots, what);
}

#[test]
fn a_watcher_whose_delivery_thread_died_is_not_live() {
    let (_dir, root) = tmp_sub("plugins");
    let armed = Arc::new(AtomicBool::new(false));
    let watcher = FolderWatcher::new(Box::new({
        let armed = Arc::clone(&armed);
        move |_| {
            if armed.load(Ordering::Acquire) {
                panic!("a delivery that never returns");
            }
        }
    }));
    watcher.watch(vec![to_s(&root)]);
    assert!(watcher.watching());
    armed.store(true, Ordering::Release);
    reports(&watcher)(Ok(rescan()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while watcher.watching() {
        assert!(Instant::now() < deadline, "dead thread still reported live");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn rescan_and_partial_registration_retry() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, first) = tmp_sub("plugins");
    let second = dir.path().join("themes");
    mkdir(&second);
    let (watcher, rx, roots) = watch_channel(&[first.clone(), second.clone()]);
    reports(&watcher)(Ok(rescan()));
    expect_hit(&rx, &roots, "rescan");
    drop(watcher);

    let roots = [first, second.clone()].map(|p| Root::new(to_s(&p)));
    fs::remove_dir(&second).unwrap();
    let watcher = FolderWatcher::new(Box::new(|_| {}));
    let mut state = watcher.shared.state.lock();
    FolderWatcher::set_roots(&watcher.shared, &mut state, roots.to_vec(), false);
    assert!(state.streams.contains(&roots[0].stream) && !state.streams.contains(&roots[1].stream));

    mkdir(&second);
    FolderWatcher::set_roots(&watcher.shared, &mut state, roots.to_vec(), false);
    assert!(state.streams.contains(&roots[0].stream) && state.streams.contains(&roots[1].stream));
}

#[test]
fn a_folder_created_after_the_watch_plan_waits_for_the_next_refresh() {
    let (_dir, base) = tmp_sub("config");
    let parent = base.join("google-chrome");
    let folder = parent.join("NativeMessagingHosts");
    let initial = Root::new(&folder);
    mkdir(&parent);
    let intermediate = initial.again();
    mkdir(&folder);
    let inside = intermediate.again();
    assert!(!intermediate.appeared_since(&initial));
    assert!(inside.appeared_since(&intermediate));
    assert!(inside.appeared_since(&initial));
    assert!(!inside.appeared_since(&inside));
}

#[test]
fn a_missing_folder_watches_its_parent_alone_until_it_appears() {
    let (dir, sibling) = tmp_sub("config/other-app/Default/Extensions");
    let config = fs::canonicalize(dir.path().join("config")).unwrap();
    let chrome = dir.path().join("config/google-chrome");
    let missing = chrome.join("NativeMessagingHosts");
    let root = Root::new(missing.clone());
    assert_eq!(root.stream, config);
    assert_eq!(
        streams::stream_mode(std::slice::from_ref(&root), &root.stream),
        WatchMode::Names
    );
    let (watcher, rx, roots) = watch_channel(std::slice::from_ref(&missing));
    {
        let state = watcher.shared.state.lock();
        #[cfg(windows)]
        assert!(state.streams.contains(&config));
        #[cfg(not(windows))]
        {
            assert!(state.watcher.is_none());
            assert!(!inotify_masks(&config).is_empty());
        }
        assert!(
            !state
                .streams
                .iter()
                .any(|p| p.starts_with(config.join("other-app")))
        );
    }
    fs::write(sibling.join("noise.json"), "{}").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());

    mkdir(&chrome);
    let chrome_canon = fs::canonicalize(&chrome).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        watcher.flush();
        if watcher.shared.state.lock().roots[0].stream == chrome_canon {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "watcher did not step down to intermediate dir"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(rx.try_recv().is_err());
    {
        let root = watcher.shared.state.lock().roots[0].clone();
        assert_eq!(root.stream, chrome_canon);
        assert_ne!(root.stream, root.real);
        assert_eq!(
            streams::stream_mode(std::slice::from_ref(&root), &root.stream),
            WatchMode::Names
        );
    }

    mkdir(missing.join("demo"));
    expect_hit(&rx, &roots, "the missing folder appeared");
    watcher.flush();
    let root = watcher.shared.state.lock().roots[0].clone();
    assert_eq!(root.stream, root.real);
    assert_eq!(
        streams::stream_mode(std::slice::from_ref(&root), &root.stream),
        WatchMode::Recursive
    );
    verify_live_write(
        &watcher,
        &rx,
        &roots,
        &missing.join("demo"),
        "write below the folder once it appeared",
    );
}

#[test]
fn no_change_reports_a_folder_that_is_not_watched_inside_yet() {
    use notify::event::{CreateKind, MetadataKind, RemoveKind, RenameMode};
    let _guard = WATCH_REBUILD_STRESS.lock();
    let kinds = [
        EventKind::Any,
        EventKind::Access(AccessKind::Close(AccessMode::Write)),
        EventKind::Create(CreateKind::Any),
        EventKind::Modify(ModifyKind::Any),
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
        EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        EventKind::Remove(RemoveKind::Any),
    ];
    for (name_only, by_path) in [(false, false), (false, true), (true, false), (true, true)] {
        for case in 0..kinds.len() * 4 * 3 {
            let (kind, seen_at) = (kinds[case % kinds.len()], case / kinds.len() % 4);
            let missing_levels = case / kinds.len() / 4;
            let dir = tempfile::tempdir().unwrap();
            let base = fs::canonicalize(dir.path()).unwrap();
            let levels = [base.join("a"), base.join("a/b"), base.join("a/b/c")];
            mkdir(&levels[2 - missing_levels]);
            let root = if name_only {
                Root::name_only(levels[2].join("hooks.json"))
            } else {
                Root::new(levels[2].clone())
            };
            mkdir(&levels[2]);
            fs::write(levels[2].join("hooks.json"), "{}").unwrap();
            let expected = root.again();
            let (tx, rx) = mpsc::channel();
            let told_by = Arc::new(std::sync::OnceLock::<Weak<Shared>>::new());
            let teller = Arc::clone(&told_by);
            let watcher = FolderWatcher::not_started(
                by_path,
                Box::new(move |hits| {
                    let Some(shared) = teller.get().and_then(Weak::upgrade) else {
                        return;
                    };
                    let state = shared.state.lock();
                    let Some(root) = state.roots.first().cloned() else {
                        return;
                    };
                    let inside = state.streams.contains(&root.real) && state.covered();
                    let _ = tx.send((hits, root, inside));
                }),
            );
            told_by.set(Arc::downgrade(&watcher.shared)).ok().unwrap();
            *watcher.shared.roots.lock() = vec![root.clone()];
            watcher.shared.state.lock().roots = vec![root.clone()];
            start_delivering(&watcher.shared).unwrap();
            let path = [&base, &levels[0], &levels[1], &levels[2]][seen_at].clone();
            let what = format!("{kind:?} at {path:?} for {root:?}, by path: {by_path}");
            reports(&watcher)(Ok(notify::Event::new(kind).add_path(path)));
            watcher.flush();
            let watched = watcher.shared.state.lock().roots[0].clone();
            assert_eq!(watched, expected, "{what}");
            let appeared = missing_levels > 0;
            let told: Vec<_> = rx.try_iter().collect();
            for (hits, watched, inside) in &told {
                assert_eq!(watched, &expected, "{what}: told {hits:?} too early");
                assert!(!appeared || name_only || *inside, "{what}: {hits:?}");
            }
            let mut hits = told.iter().flat_map(|(hits, ..)| hits);
            assert!(
                !appeared || hits.any(|hit| *hit == to_s(&root.watched)),
                "{what}"
            );
            let_go(watcher);
        }
    }
}

#[test]
fn a_late_rescan_leaves_folders_watched_since_then_alone() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, one) = tmp_sub("one");
    let two = dir.path().join("two");
    mkdir(&two);
    let choices = [vec![one.clone()], vec![two.clone()], vec![one, two]];
    for (before, after) in choices
        .iter()
        .flat_map(|a| choices.iter().map(move |b| (a, b)))
    {
        let kept: Vec<_> = before.iter().filter(|was| after.contains(was)).collect();
        for already_queued in [false, true] {
            let case = format!("{before:?} then {after:?}, queued: {already_queued}");
            let (watcher, rx) = changed_paths_channel(before);
            let late = reports(&watcher);
            let mut state = watcher.shared.state.lock();
            let was = state.roots.clone();
            if already_queued {
                late(Ok(rescan()));
            }
            let next = after
                .iter()
                .map(|folder| Root::new(folder.clone()))
                .collect();
            FolderWatcher::set_roots(&watcher.shared, &mut state, next, false);
            if !already_queued {
                late(Ok(rescan()));
            }
            drop(state);
            watcher.flush();
            let rebuilt = watcher.shared.state.lock().backoff.rebuilt.is_some();
            assert_eq!(rebuilt, !kept.is_empty(), "{case}");
            let look_again = rx.try_iter().filter(Vec::is_empty).count();
            assert_eq!(look_again, usize::from(!kept.is_empty()), "{case}");
            let (told, missed) = FolderWatcher::refresh(&watcher.shared, false, &was);
            assert_eq!(missed, !kept.is_empty(), "{case}");
            assert!(kept.iter().all(|folder| told.contains(folder)), "{case}");
            assert_eq!(told.is_empty(), kept.is_empty(), "{case}");
        }
    }
}

#[test]
fn repeated_rescans_rebuild_the_watch_at_a_growing_gap() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (_dir, folder) = tmp_sub("plugins");
    let (watcher, rx, roots) = watch_channel(std::slice::from_ref(&folder));
    let offset = held_clock(&watcher);
    let rebuilt = || watcher.shared.state.lock().backoff.rebuilt;
    let mut rebuilds = Vec::new();
    for second in (0..1200u64).chain(1499..1503) {
        let before = rebuilt();
        *offset.lock() = Duration::from_secs(second);
        for _ in 0..3 {
            reports(&watcher)(Ok(rescan()));
        }
        watcher.flush();
        if rebuilt() != before {
            rebuilds.push(second);
        }
        assert!(rx.try_iter().filter(|hit| *hit == roots).count() >= 3);
    }
    assert_eq!(
        rebuilds,
        [
            0, 1, 3, 7, 15, 31, 63, 127, 255, 511, 811, 1111, 1499, 1500, 1502
        ]
    );
    verify_live_write(&watcher, &rx, &roots, &folder, "write after the storm");
}

#[cfg(not(windows))]
#[test]
fn a_held_back_rescan_repairs_the_watch_at_its_deadline() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (_dir, nested) = tmp_sub("plugins/nested");
    let nested = fs::canonicalize(nested).unwrap();
    let (watcher, rx) = changed_paths_channel(&[nested.parent().unwrap().to_path_buf()]);
    let offset = held_clock(&watcher);
    reports(&watcher)(Ok(rescan()));
    watcher.flush();
    let mut state = watcher.shared.state.lock();
    state.watcher.as_mut().unwrap().unwatch(&nested).unwrap();
    drop(state);
    reports(&watcher)(Ok(rescan()));
    watcher.flush();
    *offset.lock() = Duration::from_secs(2);
    let file = nested.join("plugin.json");
    crate::folder_watch::write_until_seen(
        |touch| fs::write(&file, touch.to_string()).unwrap(),
        || rx.try_iter().flatten().any(|hit| hit == to_s(&file)),
        "nested write once the held back rescan is due",
    );
}

#[test]
fn missed_changes_are_reported_every_time_even_when_the_folder_looks_the_same() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (_dir, folder) = tmp_sub("vault");
    let (watcher, rx) = changed_paths_channel(&[folder]);
    let offset = held_clock(&watcher);
    let look_again = || {
        watcher.flush();
        rx.try_iter().filter(Vec::is_empty).count()
    };
    for round in 1..=3 {
        reports(&watcher)(Ok(rescan()));
        assert_eq!(look_again(), 1, "rescan {round}");
    }
    *offset.lock() = Duration::from_secs(2);
    watcher.flush();
    assert_eq!(look_again(), 1, "the repair after a rescan came too soon");
    assert_eq!(look_again(), 0, "nothing was missed since the repair");
}

#[test]
fn a_late_rescan_leaves_the_repair_of_the_next_folder_scheduled() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, one) = tmp_sub("one");
    let two = dir.path().join("two");
    mkdir(&two);
    let (watcher, rx) = changed_paths_channel(&[one]);
    let offset = held_clock(&watcher);
    let late = reports(&watcher);
    watcher.watch_paths(vec![two]);
    let hour = Duration::from_secs(3600);
    let repair = Some(watcher.shared.clock.now() + hour);
    let mut state = watcher.shared.state.lock();
    state.gaps = 1;
    state.backoff.repair = repair;
    drop(state);
    late(Ok(rescan()));
    watcher.flush();
    let state = watcher.shared.state.lock();
    assert_eq!((state.gaps, state.backoff.repair), (1, repair));
    drop(state);
    assert!(rx.try_iter().all(|hits| !hits.is_empty()));
    *offset.lock() = hour;
    watcher.flush();
    watcher.flush();
    assert!(watcher.shared.state.lock().covered());
    assert_eq!(rx.try_iter().filter(Vec::is_empty).count(), 1);
}

#[cfg(not(windows))]
#[test]
fn an_overdue_repair_runs_even_while_ordinary_writes_are_queued() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (_dir, nested) = tmp_sub("plugins/nested");
    let nested = fs::canonicalize(nested).unwrap();
    let root = nested.parent().unwrap().to_path_buf();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let (hits_tx, hits_rx) = mpsc::channel();
    let blocked = std::sync::atomic::AtomicBool::new(false);
    let watcher = FolderWatcher::with_changed_paths(
        Duration::ZERO,
        Box::new(move |hits| {
            if hits.iter().any(|h| h.ends_with("gate.txt"))
                && !blocked.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().recv();
            }
            let _ = hits_tx.send(hits);
        }),
    );
    watcher.watch_paths(vec![root.clone()]);
    let offset = held_clock(&watcher);
    reports(&watcher)(Ok(rescan()));
    watcher.flush();
    let mut state = watcher.shared.state.lock();
    state.watcher.as_mut().unwrap().unwatch(&nested).unwrap();
    drop(state);
    reports(&watcher)(Ok(rescan()));
    watcher.flush();
    while hits_rx.try_recv().is_ok() {}
    let gate = root.join("gate.txt");
    deliver(
        &watcher.shared,
        crate::counted::Counted::new(Delivery::Changes {
            hits: vec![gate],
            refresh: false,
            reopen: false,
            rescan: Vec::new(),
        }),
    );
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("callback entered");
    let noise = root.join("noise.txt");
    for _ in 0..3 {
        deliver(
            &watcher.shared,
            crate::counted::Counted::new(Delivery::Changes {
                hits: vec![noise.clone()],
                refresh: false,
                reopen: false,
                rescan: Vec::new(),
            }),
        );
    }
    *offset.lock() = Duration::from_secs(2);
    let _ = release_tx.send(());
    watcher.flush();
    let seen: Vec<_> = hits_rx.try_iter().collect();
    let repair_pos = seen
        .iter()
        .position(Vec::is_empty)
        .expect("root repair reported");
    let noise_pos = seen
        .iter()
        .position(|batch| batch.contains(&to_s(&noise)))
        .expect("queued noise reported");
    assert!(
        repair_pos < noise_pos,
        "overdue repair must run before queued ordinary writes: {seen:?}"
    );
    let file = nested.join("after_repair.json");
    crate::folder_watch::write_until_seen(
        |touch| fs::write(&file, touch.to_string()).unwrap(),
        || hits_rx.try_iter().flatten().any(|hit| hit == to_s(&file)),
        "nested write delivered after overdue repair",
    );
}

#[cfg(not(windows))]
fn inotify_masks(folder: &Path) -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let inode = format!(" ino:{:x} ", fs::metadata(folder).unwrap().ino());
    fs::read_dir("/proc/self/fdinfo")
        .unwrap()
        .flatten()
        .filter_map(|fd| fs::read_to_string(fd.path()).ok())
        .flat_map(|info| {
            info.lines()
                .filter(|line| line.starts_with("inotify ") && line.contains(&inode))
                .filter_map(|line| {
                    line.split_once(" mask:")?
                        .1
                        .split(' ')
                        .next()
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>()
        })
        .map(|mask| u32::from_str_radix(&mask, 16).unwrap())
        .collect()
}

#[cfg(not(windows))]
#[test]
fn a_shallow_watch_keeps_the_ancestors_of_a_deeper_root() {
    let (dir, _) = tmp_sub("a/b/c/d");
    let top = fs::canonicalize(dir.path()).unwrap().join("a");
    let leaf = top.join("b/c/d");
    let (_watcher, rx) = changed_paths_channel(&[top.join("missing"), leaf.clone()]);
    let traffic =
        (inotify::WatchMask::OPEN | inotify::WatchMask::MODIFY | inotify::WatchMask::CLOSE_WRITE)
            .bits();
    for ancestor in [top.clone(), top.join("b"), top.join("b/c")] {
        let masks = inotify_masks(&ancestor);
        assert!(
            !masks.is_empty() && masks.iter().all(|mask| mask & traffic == 0),
            "{} should ignore opens and writes: {masks:x?}",
            ancestor.display()
        );
    }
    assert!(
        inotify_masks(&leaf)
            .iter()
            .any(|mask| mask & traffic == traffic)
    );
    fs::write(top.join("sibling.json"), "{}").unwrap();
    fs::write(top.join("b/sibling.json"), "{}").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(250)).is_err());
    fs::rename(top.join("b/c"), top.join("b/c-old")).unwrap();
    mkdir(&leaf);
    let file = leaf.join("plugin.json");
    crate::folder_watch::write_until_seen(
        |touch| fs::write(&file, touch.to_string()).unwrap(),
        || rx.try_iter().flatten().any(|hit| hit == to_s(&file)),
        "write in the replaced leaf",
    );
}

#[cfg(not(windows))]
#[test]
fn an_ancestor_relay_stops_at_startup_and_while_events_keep_coming() {
    use super::platform::Ancestors;
    let _guard = WATCH_REBUILD_STRESS.lock();
    let wait = Duration::from_secs(10);
    let ended = Err(mpsc::RecvTimeoutError::Disconnected);
    let (dir, _) = tmp_sub("plugins");
    let top = dir.path().to_path_buf();
    let quiet = |path: PathBuf| streams::StreamWatch {
        path,
        mode: WatchMode::Names,
        is_root: false,
    };
    let missing = quiet(top.join("missing"));
    for _ in 0..64 {
        let (running, end) = mpsc::channel::<()>();
        let (relay, unwatched) =
            Ancestors::watch(vec![missing.clone(), quiet(top.clone())], move |_| {
                let _ = &running;
            });
        assert_eq!(unwatched, std::slice::from_ref(&missing));
        drop(relay.unwrap());
        assert_eq!(end.recv_timeout(wait), ended);
    }

    let (seen, events) = mpsc::channel();
    let churn = top.join("churn");
    let made = AtomicBool::new(false);
    let (relay, _) = Ancestors::watch(vec![quiet(top.clone())], move |_| {
        let _ = if made.fetch_xor(true, Ordering::Relaxed) {
            fs::remove_dir(&churn)
        } else {
            fs::create_dir(&churn)
        };
        let _ = seen.send(());
    });
    let relay = relay.unwrap();
    mkdir(top.join("first"));
    for _ in 0..8 {
        events.recv_timeout(wait).unwrap();
    }
    assert!(relay.live());
    drop(relay);
    let deadline = Instant::now() + wait;
    while events.recv_timeout(wait) != ended {
        assert!(Instant::now() < deadline, "the relay kept draining events");
    }
}

#[cfg(not(windows))]
#[test]
fn an_unwatched_ancestor_is_not_live_and_the_same_roots_repair_it() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, folder) = tmp_sub("config/plugins");
    let config = dir.path().join("config");
    let moved = dir.path().join("moved");
    let other = dir.path().join("themes");
    mkdir(&other);
    let roots = vec![Root::new(&folder), Root::new(&other)];
    fs::rename(&config, &moved).unwrap();
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::new(Box::new(move |hits| {
        let _ = tx.send(hits);
    }));
    held_clock(&watcher);
    let register = || {
        FolderWatcher::set_roots(
            &watcher.shared,
            &mut watcher.shared.state.lock(),
            roots.clone(),
            false,
        );
    };
    register();
    {
        let state = watcher.shared.state.lock();
        assert_eq!(state.streams, std::slice::from_ref(&roots[1].stream));
        assert_eq!(state.gaps, 2, "both the ancestor and the root went away");
    }
    assert!(!watcher.watching());
    register();
    let marker = PathBuf::from("restart-marker");
    watcher.shared.state.lock().streams.push(marker.clone());
    register();
    assert!(watcher.shared.state.lock().streams.contains(&marker));
    fs::rename(&moved, &config).unwrap();
    let affected = [to_s(&folder)];
    expect_hit(&rx, &affected, "return of the missing ancestor");
    assert!(watcher.watching());
    assert!(!watcher.shared.state.lock().streams.contains(&marker));
    fs::rename(&config, &moved).unwrap();
    expect_hit(&rx, &affected, "rename of the repaired ancestor");
    drop(watcher);

    let (_dir, folder) = tmp_sub("plugins");
    let (watcher, _rx, roots) = watch_channel(&[folder]);
    watcher
        .shared
        .state
        .lock()
        .ancestors
        .as_ref()
        .unwrap()
        .fail();
    assert!(!watcher.watching());
    watcher.watch(roots);
    assert!(watcher.watching());
}

#[cfg(not(windows))]
#[test]
fn a_partial_watch_retries_no_sooner_than_the_rescan_gap() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, first) = tmp_sub("plugins");
    let broken = dir.path().join("themes");
    std::os::unix::fs::symlink(dir.path().join("nowhere"), &broken).unwrap();
    let watcher = FolderWatcher::new(Box::new(|_| {}));
    let offset = held_clock(&watcher);
    let paths = vec![first, broken];
    let start = watcher.shared.clock.now();
    let repair = || watcher.shared.state.lock().backoff.repair;
    watcher.watch_paths(paths.clone());
    assert!(!watcher.watching());
    assert_eq!(repair(), Some(start + Duration::from_secs(1)));
    let marker = PathBuf::from("restart-marker");
    let restarted = || {
        let mut state = watcher.shared.state.lock();
        let restarted = !state.streams.contains(&marker);
        state.streams.push(marker.clone());
        restarted
    };
    let overflow = || {
        reports(&watcher)(Ok(rescan()));
        watcher.flush();
        restarted()
    };
    let ordinary_retry = || {
        watcher.watch_paths(paths.clone());
        watcher.flush();
        restarted()
    };
    restarted();
    assert!(overflow());
    assert!(!overflow());
    watcher.rearm();
    assert!(restarted());
    assert!(!overflow());
    *offset.lock() = Duration::from_secs(1);
    assert!(overflow());
    *offset.lock() = Duration::from_secs(3);
    assert!(ordinary_retry());
    assert_eq!(repair(), Some(start + Duration::from_secs(7)));
    *offset.lock() = Duration::from_millis(3001);
    assert!(!ordinary_retry());
    *offset.lock() = Duration::from_secs(7);
    watcher.flush();
    watcher.flush();
    assert!(restarted());
    assert_eq!(repair(), Some(start + Duration::from_secs(15)));
    watcher.stop();
    assert_eq!(repair(), None);
}

#[cfg(not(windows))]
#[test]
fn an_overlapping_missing_root_keeps_recursive_coverage_under_its_parent() {
    let (dir, _) = tmp_sub("a/b");
    let parent = fs::canonicalize(dir.path()).unwrap().join("a");
    let nested_dir = parent.join("b");
    let missing = nested_dir.join("missing");
    let (_watcher, rx) = changed_paths_channel(&[parent, missing]);
    let created_dir = nested_dir.join("new");
    mkdir(&created_dir);
    let created_s = to_s(&created_dir);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(!left.is_zero(), "timed out waiting for created directory");
        if rx
            .recv_timeout(left)
            .expect("channel closed")
            .iter()
            .any(|hit| hit == &created_s)
        {
            break;
        }
    }
    let deep_dir = created_dir.join("deep");
    mkdir(&deep_dir);
    let file = deep_dir.join("plugin.json");
    crate::folder_watch::write_until_seen(
        |touch| fs::write(&file, touch.to_string()).unwrap(),
        || rx.try_iter().flatten().any(|hit| hit == to_s(&file)),
        "write in new nested folder under overlapping root",
    );
}

#[test]
fn a_watcher_callback_flushes_other_watchers_after_their_delivery() {
    let wait = Duration::from_secs(5);
    let deliver = |w: &FolderWatcher| {
        let change = Delivery::Changes {
            hits: vec!["changed".into()],
            refresh: false,
            reopen: false,
            rescan: Vec::new(),
        };
        w.shared
            .deliveries
            .lock()
            .as_ref()
            .unwrap()
            .send(crate::counted::Counted::new(change))
            .unwrap();
    };
    let (in_second, second_started) = mpsc::channel();
    let (resume_second, resume) = mpsc::channel();
    let resume = Mutex::new(resume);
    let second = Arc::new(FolderWatcher::new(Box::new(move |_| {
        in_second.send(()).unwrap();
        resume.lock().recv_timeout(wait).unwrap();
    })));
    deliver(&second);
    second_started.recv_timeout(wait).unwrap();

    let (in_first, first_started) = mpsc::channel();
    let (flushed, finished) = mpsc::channel();
    let first = FolderWatcher::new(Box::new(move |_| {
        in_first.send(()).unwrap();
        second.flush();
        flushed.send(()).unwrap();
    }));
    deliver(&first);
    first_started.recv_timeout(wait).unwrap();
    let early = finished.recv_timeout(Duration::from_millis(250));
    resume_second.send(()).unwrap();
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    finished.recv_timeout(wait).unwrap();
}

#[cfg(windows)]
#[test]
fn windows_missing_casing_and_directory_replacement_keep_watch_live() {
    let dir = tempfile::tempdir().unwrap();
    let requested = dir.path().join("configuration").join("plugins");
    let ancestor = dir.path().join("Configuration");
    let actual = ancestor.join("Plugins");
    let (watcher, rx, roots) = watch_channel(&[requested]);
    let created = |path: &Path| {
        notify::Event::new(EventKind::Create(notify::event::CreateKind::Folder))
            .add_path(fs::canonicalize(path).unwrap())
    };
    let unrelated = dir.path().join("Configuration-Old");
    mkdir(&unrelated);
    assert!(
        !watcher.shared.state.lock().roots[0].needs_refresh(&fs::canonicalize(&unrelated).unwrap())
    );
    noticed(&watcher.shared, Ok(created(&unrelated)));
    watcher.flush();
    assert!(rx.try_recv().is_err());

    mkdir(&actual);
    assert!(
        watcher.shared.state.lock().roots[0].needs_refresh(&fs::canonicalize(&ancestor).unwrap())
    );
    noticed(&watcher.shared, Ok(created(&ancestor)));
    expect_hit(&rx, &roots, "the missing folder appeared");
    verify_live_write(&watcher, &rx, &roots, &actual, "reanchored folder write");

    let (dir, folder) = tmp_sub("plugins");
    let (watcher, rx, roots) = watch_channel(std::slice::from_ref(&folder));
    fs::rename(&folder, dir.path().join("plugins-old")).unwrap();
    mkdir(&folder);
    expect_hit(&rx, &roots, "replacement event");
    verify_live_write(&watcher, &rx, &roots, &folder, "replacement folder write");
}

#[cfg(not(windows))]
#[test]
fn linux_non_utf8_rescan_failed_root_and_reanchoring() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let _guard = WATCH_REBUILD_STRESS.lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir
        .path()
        .join(OsStr::from_bytes(b"config-\xff"))
        .join("chromium/NativeMessagingHosts");
    mkdir(&folder);
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::new(Box::new(move |_| {
        let _ = tx.send(());
    }));
    watcher.watch_paths(vec![folder.clone()]);
    assert!(watcher.watching());
    crate::folder_watch::write_until_seen(
        |touch| fs::write(folder.join("host.json"), touch.to_string()).unwrap(),
        || rx.try_recv().is_ok(),
        "manifest change under non-UTF-8 folder",
    );
    drop(watcher);

    let (dir, child) = tmp_sub("plugins/nested");
    let (watcher, rx, roots) = watch_channel(&[dir.path().join("plugins")]);
    {
        let mut state = watcher.shared.state.lock();
        let stream = state.roots[0].stream.clone();
        state.watcher.as_mut().unwrap().unwatch(&stream).unwrap();
    }
    reports(&watcher)(Ok(rescan()));
    expect_hit(&rx, &roots, "rescan");
    fs::write(child.join("plugin.json"), "{}").unwrap();
    expect_hit(&rx, &roots, "write under rearmed root");
    drop(watcher);

    let (_dir, folder) = tmp_sub("plugins");
    let watched = to_s(&folder);
    let root = Root::new(watched.clone());
    fs::remove_dir(&folder).unwrap();
    let (tx, rx) = mpsc::channel();
    let watcher = FolderWatcher::new(Box::new(move |hits| {
        let _ = tx.send(hits);
    }));
    held_clock(&watcher);
    FolderWatcher::set_roots(
        &watcher.shared,
        &mut watcher.shared.state.lock(),
        vec![root.clone()],
        false,
    );
    assert!(watcher.shared.state.lock().ancestors.is_some());
    assert!(!inotify_masks(root.stream.parent().unwrap()).is_empty());
    assert!(!watcher.watching());
    mkdir(&folder);
    expect_hit(
        &rx,
        std::slice::from_ref(&watched),
        "the folder reappeared under its watched ancestor",
    );
    assert!(watcher.watching());
    watcher.watch(vec![watched]);
    assert!(watcher.watching());
    drop(watcher);

    let (dir, folder) = tmp_sub("config/addons/plugins");
    let (watcher, rx, roots) = watch_channel(std::slice::from_ref(&folder));
    fs::write(dir.path().join("unrelated.json"), "{}").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(250)).is_err());
    fs::rename(dir.path().join("config"), dir.path().join("config-old")).unwrap();
    expect_hit(&rx, &roots, "ancestor removal");
    mkdir(&folder);
    expect_hit(&rx, &roots, "leaf replacement");
    verify_live_write(&watcher, &rx, &roots, &folder, "replacement leaf write");
    drop(watcher);

    let (_dir, folder) = tmp_sub("plugins");
    let roots = vec![to_s(&folder)];
    let (changes, rx) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    let paused = Mutex::new(paused);
    let first = AtomicBool::new(true);
    let watcher = FolderWatcher::new(Box::new(move |paths| {
        let _ = changes.send(paths);
        if first.swap(false, Ordering::Relaxed) {
            let _ = paused.lock().recv_timeout(Duration::from_secs(10));
        }
    }));
    watcher.watch(roots.clone());
    assert!(watcher.watching());
    reports(&watcher)(Ok(rescan()));
    expect_hit(&rx, &roots, "rescan");
    fs::remove_dir(&folder).unwrap();
    mkdir(&folder);
    resume.send(()).unwrap();
    expect_hit(&rx, &roots, "folder removal");
    verify_live_write(&watcher, &rx, &roots, &folder, "replacement folder write");
}

#[test]
fn metadata_only_changes_never_wake_a_changed_paths_watcher() {
    let (_dir, folder) = tmp_sub("Ardia Sync");
    let folder = fs::canonicalize(folder).unwrap();
    let (watcher, rx) = changed_paths_channel(std::slice::from_ref(&folder));
    let file = folder.join("one.nns");
    for metadata in [
        notify::event::MetadataKind::Extended,
        notify::event::MetadataKind::WriteTime,
        notify::event::MetadataKind::Permissions,
        notify::event::MetadataKind::Any,
    ] {
        noticed(
            &watcher.shared,
            Ok(
                notify::Event::new(EventKind::Modify(ModifyKind::Metadata(metadata)))
                    .add_path(file.clone()),
            ),
        );
    }
    watcher.flush();
    let woke: Vec<String> = rx
        .try_iter()
        .flatten()
        .filter(|hit| *hit == to_s(&file))
        .collect();
    assert!(woke.is_empty(), "metadata-only changes woke sync: {woke:?}");
    noticed(
        &watcher.shared,
        Ok(notify::Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(file.clone())),
    );
    watcher.flush();
    assert!(rx.try_iter().flatten().any(|hit| hit == to_s(&file)));
}

fn modified_without_detail(watcher: &FolderWatcher, path: &Path) {
    noticed(
        &watcher.shared,
        Ok(notify::Event::new(EventKind::Modify(ModifyKind::Any)).add_path(path.to_path_buf())),
    );
    watcher.flush();
}

fn woke_for(rx: &mpsc::Receiver<Vec<String>>, path: &Path) -> bool {
    rx.try_iter().flatten().any(|hit| hit == to_s(path))
}

#[test]
fn attribute_only_modifications_never_wake_a_changed_paths_watcher() {
    let (_dir, folder) = tmp_sub("Ardia Sync");
    let folder = fs::canonicalize(folder).unwrap();
    let file = folder.join("one.nns");
    fs::write(&file, b"first").unwrap();
    let (watcher, rx) = changed_paths_channel(std::slice::from_ref(&folder));
    modified_without_detail(&watcher, &file);
    assert!(woke_for(&rx, &file), "an unseen path must wake sync");
    let writable = fs::metadata(&file).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&file, read_only).unwrap();
    for _ in 0..3 {
        modified_without_detail(&watcher, &file);
        modified_without_detail(&watcher, &folder);
    }
    assert!(!woke_for(&rx, &file), "an attribute-only change woke sync");
    fs::set_permissions(&file, writable).unwrap();
    fs::write(&file, b"second, longer write").unwrap();
    modified_without_detail(&watcher, &file);
    let deadline = Instant::now() + Duration::from_secs(5);
    let woke = std::iter::from_fn(|| {
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
    })
    .flatten()
    .any(|hit| hit == to_s(&file));
    assert!(woke, "a content write must wake sync");
}

#[test]
fn seen_content_reports_unchanged_only_for_a_repeated_identity() {
    let (_dir, folder) = tmp_sub("seen");
    let file = folder.join("one.nns");
    fs::write(&file, b"one").unwrap();
    let mut seen = super::content::SeenContent::default();
    let identity = || super::content::ContentIdentity::of(&file);
    assert!(!seen.unchanged(&file, identity()));
    assert!(seen.unchanged(&file, identity()));
    fs::write(&file, b"one two").unwrap();
    assert!(!seen.unchanged(&file, identity()));
    assert!(seen.unchanged(&file, identity()));
    let other = folder.join("two.nns");
    fs::write(&other, b"two one").unwrap();
    ::fs::file_id::give_the_same_times([&file, &other]);
    assert!(!seen.unchanged(&file, identity()));
    assert!(seen.unchanged(&file, identity()));
    fs::rename(&other, &file).unwrap();
    assert!(!seen.unchanged(&file, identity()), "a replaced file");
    seen.forget(&folder);
    assert!(!seen.unchanged(&file, identity()));
    fs::remove_file(&file).unwrap();
    assert!(!seen.unchanged(&file, identity()));
    assert!(!seen.unchanged(&file, identity()));
}

#[cfg(not(windows))]
#[test]
fn the_config_watch_and_missing_folders_add_no_watch_inside_a_browser_profile() {
    let _guard = WATCH_REBUILD_STRESS.lock();
    let (dir, storage) = tmp_sub("home/.config/ardia/Default/WebStorage/1");
    let apps = fs::canonicalize(dir.path()).unwrap().join("home/.config");
    let config = apps.join("ardia");
    let other = apps.join("other-app/Cache");
    mkdir(&other);
    fs::write(config.join("Local State"), "{}").unwrap();
    fs::write(config.join("config.json"), "{}").unwrap();
    let theme = Arc::new(crate::config_theme::ConfigTheme::new(config.clone(), || {}));
    theme.watch();
    theme.reconcile();
    let missing = [
        apps.join("chromium/NativeMessagingHosts"),
        config.join("plugins"),
    ];
    let (_watcher, _rx, _) = watch_channel(&missing);
    assert!(!inotify_masks(&config).is_empty());
    assert!(!inotify_masks(&apps).is_empty());
    let profile = config.join("Default");
    for inside in [&storage, &profile, &apps.join("other-app"), &other] {
        assert_eq!(inotify_masks(inside), Vec::<u32>::new(), "{inside:?}");
    }
    theme.stop();
}
