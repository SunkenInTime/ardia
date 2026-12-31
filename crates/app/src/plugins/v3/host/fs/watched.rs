use std::collections::BTreeMap;
use std::fs::DirEntry;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ::fs::file_id::{self, FileId};

const MAX_WATCHED_ENTRIES: usize = if cfg!(test) { 4 } else { 4096 };
const MAX_TRIED_ENTRIES: usize = 4 * MAX_WATCHED_ENTRIES;

type Stamp = (u64, Option<SystemTime>, Option<FileId>);
type Entries = BTreeMap<PathBuf, Stamp>;

pub(super) struct Seen {
    entries: Entries,
    whole: bool,
    capped: bool,
}

impl Seen {
    pub(super) fn at(root: &Path) -> Self {
        Self::of(root, std::fs::read_dir(root))
    }

    fn of<Listing>(root: &Path, listing: io::Result<Listing>) -> Self
    where
        Listing: IntoIterator<Item = io::Result<DirEntry>>,
    {
        let mut seen = Self {
            entries: Entries::new(),
            whole: true,
            capped: false,
        };
        seen.note(root.to_path_buf());
        match listing {
            Ok(entries) => {
                for (tried, entry) in entries.into_iter().enumerate() {
                    if tried == MAX_TRIED_ENTRIES {
                        seen.whole = false;
                        break;
                    }
                    match entry {
                        Ok(_) if seen.entries.len() > MAX_WATCHED_ENTRIES => {
                            seen.capped = true;
                            break;
                        }
                        Ok(entry) => seen.note(entry.path()),
                        Err(problem) => seen.whole &= is_absence(&problem),
                    }
                }
            }
            Err(problem) => seen.whole &= is_absence(&problem),
        }
        seen
    }

    fn note(&mut self, path: PathBuf) {
        match stamp(&path) {
            Ok(stamp) => {
                self.entries.insert(path, stamp);
            }
            Err(problem) => self.whole &= is_absence(&problem),
        }
    }
}

#[derive(Default)]
pub(super) struct Watched {
    entries: Entries,
    whole: bool,
}

impl Watched {
    pub(super) fn starting_at(seen: Seen) -> Self {
        Self {
            entries: seen.entries,
            whole: seen.whole,
        }
    }

    pub(super) fn whole(&self) -> bool {
        self.whole
    }

    pub(super) fn update(
        &mut self,
        mut seen: Seen,
        stamp: impl Fn(&Path) -> io::Result<Stamp>,
    ) -> Vec<(PathBuf, &'static str)> {
        let listed_all = seen.whole && !seen.capped;
        self.whole = seen.whole;
        let mut now = Entries::new();
        for (path, known) in &self.entries {
            let there = match seen.entries.remove(path) {
                None if listed_all => None,
                None => match stamp(path) {
                    Ok(found) => Some(found),
                    Err(problem) if is_absence(&problem) => None,
                    Err(_) => {
                        self.whole = false;
                        Some(*known)
                    }
                },
                listed => listed,
            };
            now.extend(there.map(|stamp| (path.clone(), stamp)));
        }
        let room = (MAX_WATCHED_ENTRIES + 1).saturating_sub(now.len());
        now.extend(seen.entries.into_iter().take(room));
        let changed = changes(&self.entries, &now);
        self.entries = now;
        changed
    }
}

pub(super) fn stamp(path: &Path) -> io::Result<Stamp> {
    let (meta, id) = file_id::entry(path)?;
    Ok((meta.len(), meta.modified().ok(), id))
}

fn is_absence(problem: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};
    matches!(problem.kind(), NotFound | NotADirectory)
}

fn changes(before: &Entries, after: &Entries) -> Vec<(PathBuf, &'static str)> {
    let mut out = Vec::new();
    for (path, stamp) in after {
        match before.get(path) {
            None => out.push((path.clone(), "created")),
            Some(old) if old != stamp => out.push((path.clone(), "modified")),
            Some(_) => {}
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            out.push((path.clone(), "removed"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn whole(root: &Path) -> Seen {
        let seen = Seen::at(root);
        assert!(seen.whole);
        seen
    }

    fn broken<T>() -> io::Result<T> {
        Err(io::Error::other("read failed"))
    }

    fn gone<T>() -> io::Result<T> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn unreadable(root: &Path) -> Seen {
        Seen::of(root, broken::<std::fs::ReadDir>())
    }

    fn named(changed: Vec<(PathBuf, &'static str)>, root: &Path) -> Vec<(String, &'static str)> {
        changed
            .into_iter()
            .filter(|(path, _)| path != root)
            .map(|(path, kind)| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, kind)
            })
            .collect()
    }

    #[test]
    fn created_modified_and_removed_entries_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (root, file) = (dir.path(), dir.path().join("x"));
        let mut watched = Watched::starting_at(whole(root));
        let mut next = || named(watched.update(whole(root), stamp), root);
        std::fs::write(&file, "1").unwrap();
        assert_eq!(next(), [("x".to_owned(), "created")]);
        std::fs::write(&file, "longer").unwrap();
        assert_eq!(next(), [("x".to_owned(), "modified")]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(next(), [("x".to_owned(), "removed")]);
    }

    #[test]
    fn a_replaced_entry_is_modified_at_the_same_length_and_times() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir_in(dir.path().parent().unwrap()).unwrap();
        let [file, other] = [&dir, &outside].map(|at| at.path().join("x"));
        std::fs::write(&file, "three").unwrap();
        std::fs::write(&other, "seven").unwrap();
        file_id::give_the_same_times([&file, &other]);
        let roots = [dir.path(), file.as_path()];
        let mut watched = roots.map(|root| Watched::starting_at(whole(root)));
        for (watched, root) in watched.iter_mut().zip(roots) {
            assert_eq!(watched.update(whole(root), stamp), []);
        }
        std::fs::rename(&other, &file).unwrap();
        for (watched, root) in watched.iter_mut().zip(roots) {
            let changed = watched.update(whole(root), stamp);
            assert!(changed.contains(&(file.clone(), "modified")));
        }
    }

    #[test]
    fn a_write_can_be_two_changes_but_a_replacement_is_always_one() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir_in(dir.path().parent().unwrap()).unwrap();
        let [file, other] = [&dir, &outside].map(|at| at.path().join("x"));
        std::fs::write(&file, "first").unwrap();
        std::fs::write(&other, "second").unwrap();
        let mut watched = Watched::starting_at(whole(dir.path()));
        let mut next = || named(watched.update(whole(dir.path()), stamp), dir.path());
        let modified = [("x".to_owned(), "modified")];
        std::fs::rename(&other, &file).unwrap();
        assert_eq!(next(), modified);
        assert_eq!(next(), []);
        let mut writing = std::fs::File::create(&file).unwrap();
        assert_eq!(next(), modified, "emptied");
        writing.write_all(b"longer").unwrap();
        drop(writing);
        assert_eq!(next(), modified, "written");
        assert_eq!(next(), []);
    }

    #[test]
    fn a_folder_that_cant_be_read_for_a_moment_keeps_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["kept", "removed"] {
            std::fs::write(root.join(name), name).unwrap();
        }
        let list = || std::fs::read_dir(root).unwrap();
        let halfway = || Seen::of(root, Ok(list().take(0).chain([broken()])));
        let after_the_error = || Seen::of(root, Ok([broken()].into_iter().chain(list())));
        let mut watched = Watched::starting_at(whole(root));
        for short in [unreadable(root), halfway(), after_the_error()] {
            assert!(!short.whole);
            assert_eq!(named(watched.update(short, stamp), root), []);
        }
        std::fs::remove_file(root.join("removed")).unwrap();
        std::fs::write(root.join("new"), "new").unwrap();
        let removed = [("removed".to_owned(), "removed")];
        assert_eq!(
            named(watched.update(unreadable(root), stamp), root),
            removed
        );
        let created = [("new".to_owned(), "created")];
        assert_eq!(named(watched.update(whole(root), stamp), root), created);
    }

    #[test]
    fn an_entry_that_can_never_be_read_doesnt_hide_the_others() {
        let path = |name: &str| PathBuf::from(name);
        let seen = |names: &[&str]| Seen {
            entries: names
                .iter()
                .map(|name| (path(name), (0, None, None)))
                .collect(),
            whole: false,
            capped: false,
        };
        let mut watched = Watched::starting_at(seen(&["a"]));
        let created = watched.update(seen(&["a", "b"]), |_| broken());
        assert_eq!(created, [(path("b"), "created")]);
        let removed = watched.update(seen(&["b"]), |_| gone());
        assert_eq!(removed, [(path("a"), "removed")]);
    }

    #[test]
    fn a_folder_over_the_limit_never_loses_a_file_and_stays_within_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let names: Vec<String> = (0..3 * MAX_WATCHED_ENTRIES)
            .map(|n| format!("f{n:02}"))
            .collect();
        for name in &names {
            std::fs::write(root.join(name), name).unwrap();
        }
        let listed = |turned: usize, fails: bool| {
            let mut entries: Vec<_> = std::fs::read_dir(root)
                .unwrap()
                .map(Result::unwrap)
                .collect();
            entries.sort_by_key(DirEntry::file_name);
            let turned = turned % entries.len();
            entries.rotate_left(turned);
            let entries = entries
                .into_iter()
                .map(Ok)
                .take(MAX_WATCHED_ENTRIES + 1 - usize::from(fails));
            Seen::of(
                root,
                Ok(entries.chain(fails.then(broken)).collect::<Vec<_>>()),
            )
        };
        let first = listed(0, false);
        assert!(
            first.whole && first.capped,
            "a long folder isn't read again and again"
        );
        let mut watched = Watched::starting_at(first);
        for turned in 0..2 * names.len() {
            for fails in [false, true] {
                let changed = named(watched.update(listed(turned, fails), stamp), root);
                assert_eq!(changed, [], "turned by {turned}, fails: {fails}");
                assert_eq!(watched.entries.len(), MAX_WATCHED_ENTRIES + 1);
            }
        }
        std::fs::write(root.join(&names[0]), "longer").unwrap();
        let changed = named(watched.update(listed(6, false), stamp), root);
        assert_eq!(changed, [(names[0].clone(), "modified")]);
        std::fs::remove_file(root.join(&names[0])).unwrap();
        let changed = named(watched.update(listed(6, false), stamp), root);
        assert!(changed.contains(&(names[0].clone(), "removed")));
        assert!(
            changed
                .iter()
                .all(|(name, kind)| *kind == "created" || *name == names[0])
        );
        assert_eq!(watched.entries.len(), MAX_WATCHED_ENTRIES + 1);
    }

    #[test]
    fn a_known_file_over_the_limit_that_cant_be_looked_at_asks_for_another_scan() {
        let path = |n: usize| PathBuf::from(format!("f{n}"));
        let full = |first: usize| Seen {
            entries: (first..=first + MAX_WATCHED_ENTRIES)
                .map(|n| (path(n), (0, None, None)))
                .collect(),
            whole: true,
            capped: true,
        };
        let mut watched = Watched::starting_at(full(0));
        assert!(watched.whole());
        assert_eq!(watched.update(full(1), |_| broken()), []);
        assert!(!watched.whole(), "its state is only a guess");
        let modified = [(path(0), "modified")];
        assert_eq!(watched.update(full(1), |_| Ok((1, None, None))), modified);
        assert!(watched.whole());
        assert_eq!(
            watched.update(full(0), |_| broken()),
            [(path(0), "modified")]
        );
        assert!(watched.whole(), "every known file was listed");
        let changed = watched.update(full(1), |_| gone());
        assert!(changed.contains(&(path(0), "removed")));
        assert!(watched.whole(), "a removed file isn't a failure");
    }

    #[test]
    fn a_scan_stops_after_a_limited_number_of_entries_it_cant_read() {
        for unread in [broken, gone] {
            let mut tried = 0;
            let entries = (0..10 * MAX_TRIED_ENTRIES).map(|_| {
                tried += 1;
                unread()
            });
            let seen = Seen::of(Path::new("missing"), Ok(entries));
            assert!(!seen.whole, "the rest is still to be read");
            assert_eq!(tried, MAX_TRIED_ENTRIES + 1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_can_be_listed_but_not_searched_is_read_only_so_far_and_keeps_its_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("known"), "known").unwrap();
        let mut watched = Watched::starting_at(whole(&root));
        for n in 0..2 * MAX_TRIED_ENTRIES {
            std::fs::write(root.join(format!("f{n}")), "new").unwrap();
        }
        let mode = |mode| {
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o400);
        if stamp(&root.join("known")).is_ok() {
            mode(0o700);
            return;
        }
        let mut tried = 0;
        let listing = std::fs::read_dir(&root).unwrap().inspect(|_| tried += 1);
        let seen = Seen::of(&root, Ok(listing));
        let changed = named(watched.update(seen, stamp), &root);
        mode(0o700);
        assert_eq!(tried, MAX_TRIED_ENTRIES + 1);
        assert_eq!(changed, []);
        assert!(!watched.whole(), "it's tried again later");
        assert!(watched.entries.contains_key(&root.join("known")));
    }

    #[test]
    fn short_reads_that_each_see_other_files_stay_within_the_limit() {
        let path = |n: usize| PathBuf::from(format!("f{n}"));
        let mut watched = Watched::default();
        for n in 0..5 * MAX_WATCHED_ENTRIES {
            let seen = Seen {
                entries: [(path(n), (0, None, None))].into(),
                whole: false,
                capped: false,
            };
            let changed = watched.update(seen, |_| broken());
            assert!(changed.iter().all(|(_, kind)| *kind == "created"));
            assert_eq!(watched.entries.len(), (n + 1).min(MAX_WATCHED_ENTRIES + 1));
        }
    }

    #[test]
    fn an_entry_that_vanishes_while_listing_takes_no_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("x"), "1").unwrap();
        let mut watched = Watched::starting_at(whole(root));
        let vanished = (0..2 * MAX_WATCHED_ENTRIES).map(|_| gone());
        let seen = Seen::of(root, Ok(vanished.chain(std::fs::read_dir(root).unwrap())));
        assert!(seen.whole && !seen.capped);
        assert_eq!(seen.entries.len(), 2);
        assert_eq!(watched.update(seen, stamp), []);
    }

    #[test]
    fn a_removed_root_is_a_whole_read_and_takes_its_files_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("x"), "1").unwrap();
        let mut watched = Watched::starting_at(whole(&root));
        std::fs::remove_dir_all(&root).unwrap();
        let removed = watched.update(whole(&root), stamp);
        assert_eq!(
            removed,
            [(root.clone(), "removed"), (root.join("x"), "removed")]
        );
    }

    #[test]
    fn a_plugin_that_follows_the_events_never_loses_a_file_in_any_order_of_changes_and_short_reads()
    {
        const STEPS: [&str; 7] = [
            "add a",
            "add b",
            "drop a",
            "drop b",
            "read whole",
            "read none",
            "read half",
        ];
        const LENGTH: u32 = 5;
        let path = |name: &str| PathBuf::from(name);
        let seen = |disk: &BTreeSet<&str>, step: &str| {
            let shown = disk.iter().filter(|name| match step {
                "read whole" => true,
                "read half" => **name == "a",
                _ => false,
            });
            Seen {
                entries: shown.map(|name| (path(name), (0, None, None))).collect(),
                whole: step == "read whole",
                capped: false,
            }
        };
        for start in ["read whole", "read none", "read half"] {
            for order in 0..STEPS.len().pow(LENGTH) {
                let mut disk = BTreeSet::from(["a"]);
                let mut watched = Watched::starting_at(seen(&disk, start));
                let mut plugin: BTreeSet<PathBuf> = watched.entries.keys().cloned().collect();
                let mut left = order;
                for _ in 0..LENGTH {
                    let step = STEPS[left % STEPS.len()];
                    left /= STEPS.len();
                    match step {
                        "add a" | "add b" => {
                            disk.insert(&step[4..]);
                        }
                        "drop a" | "drop b" => {
                            disk.remove(&step[5..]);
                        }
                        _ => {
                            let on_disk = |path: &Path| disk.contains(path.to_str().unwrap());
                            let mut kept = plugin.clone();
                            kept.retain(|path| on_disk(path));
                            for (path, kind) in watched.update(seen(&disk, step), |path| {
                                if on_disk(path) {
                                    Ok((0, None, None))
                                } else {
                                    gone()
                                }
                            }) {
                                let news = match kind {
                                    "created" => plugin.insert(path),
                                    _ => plugin.remove(&path),
                                };
                                assert!(news, "{start}, {order}: told twice");
                            }
                            assert!(plugin.is_superset(&kept), "{start}, {order}: lost a file");
                            let on_disk = plugin.iter().filter(|path| on_disk(path)).count();
                            assert_eq!(
                                on_disk,
                                plugin.len(),
                                "{start}, {order}: kept a removed file"
                            );
                            let all = step != "read whole" || on_disk == disk.len();
                            assert!(all, "{start}, {order}: missed a file");
                        }
                    }
                }
            }
        }
    }
}
