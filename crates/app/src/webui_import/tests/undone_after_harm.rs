use super::*;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

type Files = Vec<(String, Option<Vec<u8>>)>;
type Outcome = Option<Result<Imported, Failure>>;

const GONE: &str = "/gone/with/the/earlier/app";
const STAMP: u128 = 31;
const POWER_LOSS: &str = "the machine lost power";

#[derive(Clone, Copy, Debug)]
enum Start {
    Healthy,
    CrashesAt(usize),
    FailsAt(usize),
    FailsFrom(usize),
    FailsThenCrashes(usize, usize),
}

impl Start {
    fn step(self, at: usize) -> std::io::Result<()> {
        let (fails, crashes) = match self {
            Start::Healthy => (false, false),
            Start::CrashesAt(step) => (false, at == step),
            Start::FailsAt(step) => (at == step, false),
            Start::FailsFrom(step) => (at >= step, false),
            Start::FailsThenCrashes(step, crash) => (at == step, at == crash),
        };
        if crashes {
            std::panic::resume_unwind(Box::new(POWER_LOSS));
        }
        match fails {
            true => Err(std::io::Error::other("the disk filled")),
            false => Ok(()),
        }
    }

    fn run(self, earlier: &Earlier, root: &Path, data: &Path) -> Outcome {
        let hook = |at| self.step(at);
        let import = || import_with(earlier, root, data, STAMP, &hook);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(import)) {
            Ok(outcome) => Some(outcome),
            Err(stop) if stop.downcast_ref() == Some(&POWER_LOSS) => None,
            Err(bug) => std::panic::resume_unwind(bug),
        }
    }
}

fn every_start(is_first: bool, mut run: impl FnMut(Start) -> bool) {
    run(Start::Healthy);
    for at in 1.. {
        if !run(Start::CrashesAt(at)) {
            break;
        }
        run(Start::FailsAt(at));
        run(Start::FailsFrom(at));
        if is_first {
            for crash in at + 1.. {
                if !run(Start::FailsThenCrashes(at, crash)) {
                    break;
                }
            }
        }
    }
}

fn laid_out(files: &Files) -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let at = data.path().join(name);
        match bytes {
            Some(bytes) => std::fs::write(at, bytes).unwrap(),
            None => std::fs::create_dir(at).unwrap(),
        }
    }
    data
}

struct Import {
    earlier: &'static Earlier,
    profile: tempfile::TempDir,
    start: Files,
    in_the_way: Vec<&'static str>,
    before: Vec<(String, Vec<u8>)>,
    after: Vec<(String, Vec<u8>)>,
}

impl Import {
    fn new(earlier: &'static Earlier, originals: &[(&'static str, &str)]) -> Import {
        let profile = match earlier.sealed {
            [] => three_documents().0,
            _ => windows_profile().0,
        };
        let data = tempfile::tempdir().unwrap();
        for (name, body) in originals {
            let at = data.path().join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, body).unwrap();
        }
        let (start, before) = (snapshot(data.path()), documents(data.path()));
        Start::Healthy
            .run(earlier, profile.path(), data.path())
            .unwrap()
            .unwrap();
        Import {
            earlier,
            start,
            in_the_way: originals.iter().map(|(name, _)| *name).collect(),
            before,
            after: documents(data.path()),
            profile,
        }
    }

    fn aside(&self, data: &Path) -> PathBuf {
        let name = format!("{}{STAMP}", self.earlier.kept_aside);
        data.join(crate::adopt::BACKUPS_DIR).join(name)
    }

    fn is_half_done(&self, data: &Path) -> bool {
        data.join(self.earlier.moving).is_file() && !self.earlier.has_valid_marker(data)
    }

    fn opens_with_all_or_none(&self, outcome: &Outcome, data: &Path, case: &str) {
        assert!(!data.join(self.earlier.moving).exists(), "{case}");
        let now = documents(data);
        match outcome {
            Some(Ok(Imported::Done { .. })) => assert_eq!(now, self.after, "{case}"),
            Some(Ok(Imported::NothingToImport) | Err(Failure::Untouched(_))) => {
                assert_eq!(now, self.before, "{case}");
            }
            other => panic!("{case}: {other:?}"),
        }
    }

    fn next_start(&self, data: &Path, case: &str) {
        let outcome = Start::Healthy.run(self.earlier, Path::new(GONE), data);
        self.opens_with_all_or_none(&outcome, data, case);
    }

    fn refuses_until_repaired(&self, data: &Path, repair: impl FnOnce(), case: &str) {
        let harmed = snapshot(data);
        for start in [
            Start::Healthy,
            Start::CrashesAt(1),
            Start::FailsAt(1),
            Start::Healthy,
        ] {
            let refused = start.run(self.earlier, Path::new(GONE), data);
            let is_refused = matches!(refused, Some(Err(Failure::Unfinished(_))));
            assert!(is_refused, "{case}: {refused:?}");
            assert_eq!(snapshot(data), harmed, "{case}");
        }
        repair();
        self.next_start(data, &format!("{case}, repaired"));
    }

    fn loses_an_original(&self, files: &Files, case: &str) -> usize {
        let mut harmed = 0;
        for name in &self.in_the_way {
            let data = laid_out(files);
            let original = self.aside(data.path()).join(name);
            let Ok(bytes) = std::fs::read(&original) else {
                continue;
            };
            std::fs::remove_file(&original).unwrap();
            harmed += 1;
            let repair = || std::fs::write(&original, bytes).unwrap();
            let case = format!("{case}, {name} deleted from Backups");
            self.refuses_until_repaired(data.path(), repair, &case);
        }
        harmed
    }

    fn loses_the_backups_folder(&self, files: &Files, leaves_a_file: bool, case: &str) -> usize {
        let (data, elsewhere) = (laid_out(files), tempfile::tempdir().unwrap());
        let backups = data.path().join(crate::adopt::BACKUPS_DIR);
        let moved = elsewhere.path().join("moved away");
        let aside = self.aside(data.path());
        let holds_originals = self.in_the_way.iter().any(|name| aside.join(name).exists());
        if std::fs::rename(&backups, &moved).is_err() {
            return 0;
        }
        if leaves_a_file {
            std::fs::write(&backups, "not a folder").unwrap();
        }
        let case = format!("{case}, Backups moved away, a file there {leaves_a_file}");
        if !holds_originals {
            self.next_start(data.path(), &case);
            return 0;
        }
        let repair = || {
            if leaves_a_file {
                std::fs::remove_file(&backups).unwrap();
            }
            std::fs::rename(&moved, &backups).unwrap();
        };
        self.refuses_until_repaired(data.path(), repair, &case);
        1
    }

    fn without_a_copy(&self, files: &Files) -> Vec<Files> {
        let staging = Path::new(self.earlier.staging);
        let is_copy = |(name, bytes): &(String, Option<Vec<u8>>)| {
            bytes.is_some() && Path::new(name).starts_with(staging)
        };
        let copies = files.iter().filter(|entry| is_copy(entry));
        copies
            .map(|copy| {
                let kept = files.iter().filter(|entry| *entry != copy);
                kept.cloned().collect()
            })
            .collect()
    }

    fn visit(&self, files: &Files, lost_a_copy: bool) -> (Vec<(Files, bool)>, [usize; 3]) {
        let (mut left, mut undone) = (Vec::new(), 0);
        let case = format!(
            "{}, {:?}, lost a copy {lost_a_copy}",
            self.earlier.app,
            files.iter().map(|(name, _)| name).collect::<Vec<_>>()
        );
        every_start(false, |start| {
            let data = laid_out(files);
            let outcome = start.run(self.earlier, Path::new(GONE), data.path());
            let case = format!("{case}, {start:?}");
            let crashed = outcome.is_none();
            if crashed || matches!(outcome, Some(Err(Failure::Unfinished(_)))) {
                assert!(
                    crashed || !matches!(start, Start::Healthy),
                    "{case}: {outcome:?}"
                );
                if self.is_half_done(data.path()) {
                    left.push((snapshot(data.path()), lost_a_copy));
                }
            } else {
                undone += usize::from(documents(data.path()) == self.before);
                self.opens_with_all_or_none(&outcome, data.path(), &case);
            }
            crashed
        });
        let mut refused = self.loses_an_original(files, &case);
        for leaves_a_file in [true, false] {
            refused += self.loses_the_backups_folder(files, leaves_a_file, &case);
        }
        if !lost_a_copy {
            let copies = self.without_a_copy(files);
            left.extend(copies.into_iter().map(|files| (files, true)));
        }
        (left, [1, refused, undone])
    }

    fn walk(&self) -> [usize; 3] {
        let mut seen = HashSet::new();
        let mut left = Vec::new();
        every_start(true, |start| {
            let data = laid_out(&self.start);
            let outcome = start.run(self.earlier, self.profile.path(), data.path());
            left.push((snapshot(data.path()), false));
            outcome.is_none()
        });
        let mut counts = [0; 3];
        while !left.is_empty() {
            left.retain(|state| {
                self.is_half_done(laid_out(&state.0).path()) && seen.insert(state.clone())
            });
            let (next, visited) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
            let work = || {
                while let Some((files, lost)) = left.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let visit = self.visit(files, *lost);
                    visited.lock().unwrap().push(visit);
                }
            };
            std::thread::scope(|scope| {
                for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
                    scope.spawn(work);
                }
            });
            let visited = visited.into_inner().unwrap();
            left.clear();
            for (more, visit) in visited {
                left.extend(more);
                counts = std::array::from_fn(|at| counts[at] + visit[at]);
            }
        }
        counts
    }
}

fn imports() -> [Import; 2] {
    [
        Import::new(
            &LINUX,
            &[
                (SESSION, "fresh session"),
                ("onboarding.json", "fresh onboarding"),
            ],
        ),
        Import::new(
            &WINDOWS,
            &[
                (SESSION, "older session"),
                ("Sync/sync-key-x64.dpapi", "older key"),
            ],
        ),
    ]
}

#[test]
fn no_stop_and_no_missing_original_ever_opens_a_mix_and_every_other_stop_still_opens() {
    std::thread::scope(|scope| {
        for import in imports() {
            scope.spawn(move || {
                let counts @ [states, refused, undone] = import.walk();
                println!(
                    "{}: {counts:?} states, refusals, undone",
                    import.earlier.app
                );
                assert!(states > 20 && refused > 20 && undone > 20, "{counts:?}");
            });
        }
    });
}

#[test]
fn an_undo_that_cant_record_its_progress_still_puts_everything_back() {
    for import in imports() {
        let moves_in = import.after.len();
        let marker = import.in_the_way.len() + 2 + moves_in + 1;
        for cleared in [marker + moves_in + 1, marker + moves_in + 2] {
            let data = laid_out(&import.start);
            let hook = |at| match at == marker || at == cleared {
                true => Err(std::io::Error::other("the disk is full")),
                false => Ok(()),
            };
            let (root, data) = (import.profile.path(), data.path());
            let outcome = import_with(import.earlier, root, data, STAMP, &hook);
            assert!(matches!(outcome, Err(Failure::Untouched(_))), "{outcome:?}");
            import.opens_with_all_or_none(&Some(outcome), data, import.earlier.app);
        }
    }
}

#[test]
fn a_backups_folder_made_for_the_copies_reaches_the_disk_before_they_move_into_it() {
    for earlier in [&LINUX, &WINDOWS] {
        let import = Import::new(earlier, &[]);
        let data = laid_out(&import.start);
        let crash = Start::CrashesAt(1);
        assert!(
            crash
                .run(earlier, import.profile.path(), data.path())
                .is_none()
        );
        std::fs::remove_file(data.path().join(earlier.staging).join(SESSION)).unwrap();
        super::super::moves::STEPS.take();
        import.next_start(data.path(), earlier.app);
        let steps = super::super::moves::STEPS.take();
        let backups = data.path().join(crate::adopt::BACKUPS_DIR);
        assert!(steps.contains(&("made", backups.clone())), "{steps:?}");
        let moved = steps.iter().any(|(step, at)| {
            let is_copies = at.parent() == Some(&backups) && at.is_dir();
            *step == "moved to" && is_copies
        });
        assert!(moved, "{steps:?}");
        super::super::moves::STEPS.set(steps);
        assert_a_power_loss_never_loses_a_moved_file(earlier.app);
    }
}
