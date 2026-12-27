use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ardia_state::{BrowserState, ProfileId};
use serde_json::json;

use super::disk::try_again;
use super::{EventJournal, JOURNAL_FILE, JournalEvent};
use crate::folder_watch::start_later::Start;
use crate::plugins::v3::grants::GRANTS_FOLDER;
use crate::plugins::v3::host::storage::{PROFILES_FOLDER, STORAGE_FOLDER};
use crate::plugins::v3::test_support::profile_store;

const PROFILE: &str = "p1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Refuse,
    Allow,
    TimerFires,
    Record,
    ClearHistory,
    DeleteProfile,
    Quit,
}

const STEPS: [Step; 7] = [
    Step::Refuse,
    Step::Allow,
    Step::TimerFires,
    Step::Record,
    Step::ClearHistory,
    Step::DeleteProfile,
    Step::Quit,
];

struct World {
    folder: tempfile::TempDir,
    journal: EventJournal,
    state: Arc<BrowserState>,
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let journal = EventJournal::open(folder.path(), true);
        let state = profile_store("no-thread", &ProfileId::new(PROFILE)).snapshot();
        journal.prime(&state);
        Self {
            folder,
            journal,
            state,
        }
    }

    fn refuse(&self, refuses: bool) {
        let disk = &self.journal.disk;
        disk.refuses_threads.store(refuses, Ordering::Release);
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join(GRANTS_FOLDER).join(JOURNAL_FILE)
    }

    fn profile_storage(&self) -> PathBuf {
        let storage = self.folder.path().join(STORAGE_FOLDER);
        storage.join("alpha").join(PROFILES_FOLDER).join(PROFILE)
    }

    fn on_disk(&self) -> Vec<JournalEvent> {
        let text = std::fs::read_to_string(self.file()).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn in_memory(&self) -> Vec<JournalEvent> {
        self.journal.inner.lock().events.iter().cloned().collect()
    }

    fn visit(&self) {
        let visited = json!({ "profileId": PROFILE, "url": "https://secret.example" });
        self.journal.record("navigation", visited);
    }

    fn clear_history(&self) {
        self.journal
            .observe_update(&self.state, &[ProfileId::new(PROFILE)]);
    }

    fn delete_profile(&self) {
        std::fs::create_dir_all(self.profile_storage()).unwrap();
        std::fs::write(self.profile_storage().join("kv.json"), "{}").unwrap();
        self.journal
            .enqueue_wipe_profile(self.folder.path().to_path_buf(), PROFILE.into());
    }

    fn quit(&self) -> bool {
        self.journal
            .finish_by(Instant::now() + Duration::from_secs(60))
    }

    fn all_saved(&self) -> bool {
        !self.journal.disk.owes()
            && self.on_disk() == self.in_memory()
            && !self.profile_storage().exists()
    }
}

type State = (bool, bool, bool, bool, bool, bool, bool);

fn state_after(steps: &[Step]) -> State {
    let world = World::new();
    let journal = &world.journal;
    let disk = &journal.disk;
    disk.timer_by_hand.store(true, Ordering::Release);
    let mut refuses = false;
    for step in steps {
        let file_before = world.on_disk();
        match step {
            Step::Refuse | Step::Allow => {
                refuses = *step == Step::Refuse;
                world.refuse(refuses);
            }
            Step::TimerFires => {
                if journal.inner.lock().trying_again {
                    let start = try_again(&Arc::downgrade(&journal.inner), disk);
                    let has_writer = journal.inner.lock().disk_tx.is_some();
                    assert_eq!(start == Start::Settled, has_writer, "{steps:?}");
                }
            }
            Step::Record => world.visit(),
            Step::ClearHistory => world.clear_history(),
            Step::DeleteProfile => world.delete_profile(),
            Step::Quit => assert_eq!(world.quit(), !disk.owes(), "{steps:?}"),
        }
        journal.flush();
        let here = std::thread::current().id();
        let has_writer = journal.inner.lock().disk_tx.is_some();
        if *step == Step::Quit {
            assert!(world.all_saved(), "{steps:?}: the quit left work undone");
        } else {
            let worked_here = disk.ran_on.lock().contains(&here);
            assert!(!worked_here, "{steps:?}: file work on the caller's thread");
        }
        if !has_writer && *step != Step::Quit {
            assert_eq!(world.on_disk(), file_before, "{steps:?}");
            let tries = journal.inner.lock().trying_again;
            assert!(tries || world.all_saved(), "{steps:?}: nothing tries again");
            if *step == Step::ClearHistory {
                let purge_owed = disk.purge_owed.load(Ordering::Acquire);
                assert!(purge_owed, "{steps:?}: the purge is forgotten");
            }
        }
        if has_writer && !journal.inner.lock().trying_again {
            assert!(world.all_saved(), "{steps:?}: work is still owed");
        }
    }
    let inner = journal.inner.lock();
    let state = (
        refuses,
        inner.disk_tx.is_some(),
        inner.trying_again,
        inner.events.iter().any(|event| event.kind == "navigation"),
        inner.events.is_empty(),
        world.profile_storage().exists(),
        steps.last() == Some(&Step::Quit),
    );
    drop(inner);
    state
}

#[test]
fn without_a_thread_the_journal_never_works_on_the_caller_and_loses_nothing() {
    let mut seen = HashSet::from([state_after(&[])]);
    let mut open = VecDeque::from([Vec::new()]);
    let mut walked = 0;
    while let Some(steps) = open.pop_front() {
        for step in STEPS {
            let mut next: Vec<Step> = steps.clone();
            next.push(step);
            walked += 1;
            if seen.insert(state_after(&next)) && step != Step::Quit {
                open.push_back(next);
            }
        }
    }
    assert!(seen.len() > 20, "{} states in {walked} walks", seen.len());
}

#[test]
fn a_quiet_journal_is_saved_by_its_timer_once_a_thread_can_start() {
    let world = World::new();
    world.refuse(true);
    world.visit();
    world.delete_profile();
    assert!(world.on_disk().is_empty());
    assert!(world.profile_storage().exists());
    world.refuse(false);
    let until = Instant::now() + Duration::from_secs(60);
    while !world.all_saved() {
        assert!(Instant::now() < until, "the journal was never saved");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_purge_the_disk_refused_is_done_at_quit() {
    let world = World::new();
    world.visit();
    world.journal.flush();
    let addresses = std::fs::read(world.file()).unwrap();
    std::fs::remove_file(world.file()).unwrap();
    std::fs::create_dir_all(world.file().join("in-the-way")).unwrap();
    world.clear_history();
    world.journal.flush();
    assert!(world.journal.disk.owes());
    std::fs::remove_dir_all(world.file()).unwrap();
    std::fs::write(world.file(), addresses).unwrap();
    assert!(world.quit());
    assert!(world.all_saved());
    assert!(
        world
            .on_disk()
            .iter()
            .all(|event| event.kind != "navigation")
    );
}

#[test]
fn a_quit_says_so_when_the_journal_could_not_be_saved() {
    for a_thread_starts in [false, true] {
        let world = World::new();
        world
            .journal
            .disk
            .timer_by_hand
            .store(true, Ordering::Release);
        world.refuse(true);
        world.visit();
        let in_the_way = world.file();
        std::fs::create_dir_all(in_the_way.join("kept")).unwrap();
        world.refuse(!a_thread_starts);
        assert!(!world.quit(), "a thread starts: {a_thread_starts}");
        std::fs::remove_dir_all(&in_the_way).unwrap();
        assert!(world.quit(), "a thread starts: {a_thread_starts}");
        assert!(world.all_saved());
    }
}
