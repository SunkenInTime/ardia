use super::super::FolderWatcher;
use super::*;
use crate::folder_watch::tests::{EVENT_CEILING, mkdir, tmp_sub, watch_single};
use crate::folder_watch::write_until_seen;
use std::collections::BTreeSet;
use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetProcessHandleCount, OpenThread,
    THREAD_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

type Seen = mpsc::Receiver<notify::Result<Event>>;

impl FolderWatcher {
    pub(crate) fn assert_watches_entries(&self, folder: &Path) {
        let folder = fs::canonicalize(folder).unwrap();
        let state = self.shared.state.lock();
        let folders = state.watcher.as_ref().unwrap().port.folders.lock();
        let root = folders.values().find(|watch| watch.at == folder).unwrap();
        assert!(!root.recursive);
    }
}

fn folders() -> (Folders, Seen) {
    let (tx, rx) = mpsc::channel();
    (Folders::new(tx, Config::default()).unwrap(), rx)
}

fn wait_for(seen: &Seen, what: &str, wanted: impl Fn(&Event) -> bool) {
    let until = Instant::now() + EVENT_CEILING;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let event = seen.recv_timeout(left).expect(what);
        if event.is_ok_and(|event| wanted(&event)) {
            return;
        }
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let until = Instant::now() + EVENT_CEILING;
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn end_read(watcher: &Folders) {
    let folders = watcher.port.folders.lock();
    let own = folders.values().find(|watch| watch.recursive).unwrap();
    assert_ne!(unsafe { CancelIoEx(own.raw(), null_mut()) }, 0);
}

fn cycles(thread: &OwnedHandle) -> u64 {
    let mut cycles = 0;
    let read = unsafe { QueryThreadCycleTime(thread.as_raw_handle(), &raw mut cycles) };
    assert_ne!(read, 0, "{}", io::Error::last_os_error());
    cycles
}

#[test]
fn an_idle_watcher_uses_no_processor_time() {
    let (_dir, folder) = tmp_sub("plugins");
    let (tx, rx) = mpsc::channel();
    let on_event = move |_| {
        let access = THREAD_QUERY_LIMITED_INFORMATION;
        let thread = unsafe { OpenThread(access, 0, GetCurrentThreadId()) };
        assert!(!thread.is_null());
        let _ = tx.send(unsafe { OwnedHandle::from_raw_handle(thread) });
    };
    let mut watcher = Folders::new(on_event, Config::default()).unwrap();
    watcher.watch(&folder, RecursiveMode::NonRecursive).unwrap();
    fs::write(folder.join("one"), "1").unwrap();
    let thread = rx.recv_timeout(EVENT_CEILING).unwrap();
    assert!(cycles(&thread) > 0);
    let rested = (0..20).any(|_| {
        let before = cycles(&thread);
        std::thread::sleep(Duration::from_millis(500));
        cycles(&thread) == before
    });
    assert!(rested, "the watcher's thread never rests for half a second");
    assert!(live(&watcher));
}

#[test]
fn more_than_64_folders_report_after_the_thread_that_added_them_ended() {
    let dir = tempfile::tempdir().unwrap();
    let all: Vec<_> = (0..80).map(|n| dir.path().join(n.to_string())).collect();
    all.iter().for_each(mkdir);
    let (mut watcher, seen) = folders();
    let watcher = std::thread::scope(|scope| {
        let adding = scope.spawn(|| {
            for folder in &all {
                watcher.watch(folder, RecursiveMode::NonRecursive).unwrap();
            }
            watcher
        });
        adding.join().unwrap()
    });
    for folder in &all {
        fs::write(folder.join("file"), "1").unwrap();
    }
    for folder in &all {
        fs::write(folder.join("again"), "1").unwrap();
        wait_for(&seen, "a change in every folder", |event| {
            event.paths == [folder.join("again")]
        });
    }
    assert!(live(&watcher));
}

#[test]
fn every_order_of_watching_and_unwatching_reports_changes_and_ends_the_thread() {
    const STEPS: u32 = 4;
    let (dir, one) = tmp_sub("one");
    let two = dir.path().join("two");
    mkdir(&two);
    for order in 0..4_u32.pow(STEPS) {
        let (mut watcher, seen) = folders();
        let mut watched = BTreeSet::new();
        for at in 0..STEPS {
            let step = order / 4_u32.pow(at) % 4;
            let folder = if step % 2 == 0 { &one } else { &two };
            if step < 2 {
                watcher.watch(folder, RecursiveMode::NonRecursive).unwrap();
                watched.insert(folder);
            } else {
                watcher.unwatch(folder).unwrap();
                watched.remove(folder);
            }
            for folder in &watched {
                let file = folder.join(format!("{order} {at}"));
                fs::write(&file, "1").unwrap();
                wait_for(&seen, "a change", |event| event.paths == [&*file]);
            }
        }
        for folder in watched {
            watcher.unwatch(folder).unwrap();
        }
        wait_until("the thread ends", || Arc::strong_count(&watcher.port) == 1);
        assert!(live(&watcher));
    }
}

struct EndsWriting<'a>(&'a AtomicBool);

impl Drop for EndsWriting<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[test]
fn starting_and_stopping_during_writes_ends_and_gives_every_handle_back() {
    const ROUNDS: usize = 300;
    let handles = || {
        let mut count = 0;
        assert_ne!(
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) },
            0
        );
        count as usize
    };
    let (dir, one) = tmp_sub("one");
    let two = dir.path().join("two");
    mkdir(&two);
    let writing = AtomicBool::new(true);
    let before = handles();
    std::thread::scope(|scope| {
        let ending = EndsWriting(&writing);
        scope.spawn(|| {
            for n in 0.. {
                if !writing.load(Ordering::Acquire) {
                    return;
                }
                fs::write(one.join((n % 50).to_string()), "1").unwrap();
                fs::write(two.join((n % 50).to_string()), "1").unwrap();
            }
        });
        let mut ends = Vec::new();
        for round in 0..ROUNDS {
            let (mut watcher, seen) = folders();
            for folder in [dir.path(), &one, &two] {
                watcher.watch(folder, RecursiveMode::Recursive).unwrap();
            }
            if round % 3 == 0 {
                watcher.unwatch(&one).unwrap();
            }
            if round % 10 == 0 {
                wait_for(&seen, "a write", |_| true);
            }
            drop(watcher);
            ends.push(seen);
        }
        drop(ending);
        for seen in ends {
            while let Ok(event) = seen.recv_timeout(EVENT_CEILING) {
                drop(event);
            }
            assert_eq!(
                seen.try_recv().map(drop),
                Err(mpsc::TryRecvError::Disconnected)
            );
        }
    });
    wait_until("the handles come back", || handles() < before + ROUNDS);
}

#[test]
fn the_parent_of_a_watched_folder_can_be_renamed_as_soon_as_the_watch_stops() {
    let (dir, folder) = tmp_sub("plugins");
    let [here, aside] = ["data", "aside"].map(|name| dir.path().join(name));
    mkdir(&here);
    fs::rename(&folder, here.join("plugins")).unwrap();
    let folder = here.join("plugins");
    for round in 0..400 {
        let (mut watcher, _seen) = folders();
        watcher.watch(&folder, RecursiveMode::Recursive).unwrap();
        assert!(fs::rename(&here, &aside).is_err(), "round {round}");
        if round % 4 < 2 {
            end_read(&watcher);
        }
        if round % 2 == 0 {
            watcher.unwatch(&folder).unwrap();
        } else {
            drop(watcher);
        }
        fs::rename(&here, &aside).unwrap_or_else(|problem| panic!("round {round}: {problem}"));
        fs::rename(&aside, &here).unwrap();
    }
}

#[test]
fn a_watcher_can_be_dropped_by_its_own_event() {
    let (_dir, folder) = tmp_sub("plugins");
    let slot: Arc<Mutex<Option<Folders>>> = Arc::default();
    let (tx, rx) = mpsc::channel();
    let mine = Arc::clone(&slot);
    let on_event = move |_| {
        let watcher = mine.lock().take();
        let _ = tx.send(watcher.is_some());
    };
    let mut watcher = Folders::new(on_event, Config::default()).unwrap();
    watcher.watch(&folder, RecursiveMode::Recursive).unwrap();
    let port = Arc::downgrade(&watcher.port);
    *slot.lock() = Some(watcher);
    fs::write(folder.join("one"), "1").unwrap();
    assert_eq!(rx.recv_timeout(EVENT_CEILING), Ok(true));
    wait_until("the watcher ends", || port.strong_count() == 0);
}

#[test]
fn too_many_changes_at_once_ask_for_a_rescan_and_later_ones_are_still_seen() {
    let (_dir, folder) = tmp_sub("plugins");
    let (tx, seen) = mpsc::channel();
    let crowded = folder.clone();
    let mut first = true;
    let on_event = move |event| {
        if std::mem::take(&mut first) {
            for n in 0..500 {
                fs::write(crowded.join(format!("{n:0>100}")), "1").unwrap();
            }
        }
        let _ = tx.send(event);
    };
    let mut watcher = Folders::new(on_event, Config::default()).unwrap();
    watcher.watch(&folder, RecursiveMode::Recursive).unwrap();
    fs::write(folder.join("first"), "1").unwrap();
    wait_for(&seen, "a rescan", Event::need_rescan);
    let later = folder.join("later");
    fs::write(&later, "1").unwrap();
    wait_for(&seen, "a later change", |event| event.paths == [&*later]);
    assert!(live(&watcher));
}

#[test]
fn a_watched_file_reports_only_its_own_changes() {
    let (_dir, folder) = tmp_sub("theme");
    let file = folder.join("theme.json");
    fs::write(&file, "1").unwrap();
    let (mut watcher, seen) = folders();
    watcher.watch(&file, RecursiveMode::Recursive).unwrap();
    fs::write(folder.join("other.json"), "1").unwrap();
    fs::write(&file, "2").unwrap();
    let event = seen.recv_timeout(EVENT_CEILING).unwrap().unwrap();
    assert_eq!(event.paths, [file]);
}

#[test]
fn a_deleted_folder_is_reported_and_seen_again_once_it_is_back() {
    let (_dir, folder) = tmp_sub("plugins");
    let (mut watcher, seen) = folders();
    watcher.watch(&folder, RecursiveMode::Recursive).unwrap();
    fs::remove_dir(&folder).unwrap();
    wait_for(&seen, "the removal", |event| {
        event.kind == EventKind::Remove(RemoveKind::Any) && event.paths == [&*folder]
    });
    assert!(!live(&watcher));

    let (_dir, folder) = tmp_sub("plugins");
    let (watcher, rx, _) = watch_single(&folder);
    for _ in 0..3 {
        fs::remove_dir_all(&folder).unwrap();
        mkdir(&folder);
        expect_writes(&watcher, &rx, &folder);
        wait_until("a live watch", || watcher.watching());
    }
}

fn expect_writes(watcher: &FolderWatcher, rx: &mpsc::Receiver<Vec<String>>, folder: &Path) {
    watcher.flush();
    while rx.try_recv().is_ok() {}
    write_until_seen(
        |touch| fs::write(folder.join("plugin.json"), touch.to_string()).unwrap(),
        || rx.try_recv().is_ok(),
        "a write in the watched folder",
    );
}

#[test]
fn a_read_that_ends_by_itself_leaves_the_folder_uncovered_until_it_is_repaired() {
    let (_dir, folder) = tmp_sub("plugins");
    let (mut watcher, seen) = folders();
    watcher.watch(&folder, RecursiveMode::Recursive).unwrap();
    end_read(&watcher);
    wait_for(&seen, "a rescan", Event::need_rescan);
    assert!(!live(&watcher));
    assert!(watcher.watch(&folder, RecursiveMode::Recursive).is_err());

    let (watcher, rx, watched) = watch_single(&folder);
    end_read(watcher.shared.state.lock().watcher.as_ref().unwrap());
    assert_eq!(rx.recv_timeout(EVENT_CEILING), Ok(vec![watched]));
    wait_until("the watch is repaired", || watcher.watching());
    expect_writes(&watcher, &rx, &folder);
}

fn put(bytes: &mut [u8], at: usize, value: usize) {
    if let Some(field) = bytes.get_mut(at..at + 4) {
        field.copy_from_slice(&(value as u32).to_le_bytes());
    }
}

#[test]
fn records_are_read_in_order_and_never_past_what_windows_returned() {
    let mut bytes = Vec::new();
    for (next, action, name) in [(16, 1, "a"), (0, 3, "b\\c")] {
        for field in [next, action, name.len() as u32 * 2] {
            bytes.extend(field.to_le_bytes());
        }
        bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    assert_eq!(
        records(&bytes),
        (vec![(1, "a".into()), (3, "b\\c".into())], true)
    );

    for length in 0..=44 {
        for next in (0..=48).chain([u32::MAX as usize]) {
            for name in (0..=48).chain([u32::MAX as usize]) {
                let mut bytes = vec![0; length];
                put(&mut bytes, 0, next);
                put(&mut bytes, 8, name);
                let first = name % 2 == 0 && NAME_AT + name <= length;
                let second = first && next >= NAME_AT + name && next + NAME_AT <= length;
                let (found, whole) = records(&bytes);
                let read = usize::from(first) + usize::from(second);
                assert_eq!(found.len(), read, "{length} {next} {name}");
                assert_eq!(
                    whole,
                    first && (next == 0 || second),
                    "{length} {next} {name}"
                );
            }
        }
    }
}
