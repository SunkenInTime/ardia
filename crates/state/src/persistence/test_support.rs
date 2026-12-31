use ::fs::durable::NameFlush;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) type Folder = BTreeMap<String, Vec<u8>>;
pub(crate) type Trace = Vec<(Step, Folder)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Reached,
    FileOrdered(String),
    FileSynced(String),
    Published(String, String),
    FolderSynced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Refused {
    Nothing,
    Links,
    LinksAndNewNames,
    KeepingAside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PowerCut {
    LosesAnyUnsyncedChange,
    LosesTheLatestChangesWithoutFolderSyncs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flush {
    Folder,
    OrderThenFolder,
    OrderThenRefused,
    File,
}

impl Flush {
    pub(super) const ALL: [Flush; 4] = [
        Flush::Folder,
        Flush::OrderThenFolder,
        Flush::OrderThenRefused,
        Flush::File,
    ];

    pub(super) fn orders(self) -> bool {
        matches!(self, Flush::OrderThenFolder | Flush::OrderThenRefused)
    }

    pub(super) fn of_names(self) -> NameFlush {
        match self {
            Flush::File => NameFlush::File,
            _ => NameFlush::Folder,
        }
    }
}

struct Recording {
    root: PathBuf,
    refused: Refused,
    flush: Flush,
    trace: Trace,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
    static NEVER_SETTLES: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub(crate) fn refusing_to_settle<T>(name: &'static str, run: impl FnOnce() -> T) -> T {
    NEVER_SETTLES.set(Some(name));
    let ran = run();
    NEVER_SETTLES.set(None);
    ran
}

pub(super) fn refuse_to_settle(path: &Path) -> io::Result<()> {
    if NEVER_SETTLES.get() == Some(name(path).as_str()) {
        return Err(io::ErrorKind::StorageFull.into());
    }
    Ok(())
}

fn name(path: &Path) -> String {
    path.file_name().unwrap().to_str().unwrap().to_owned()
}

pub(crate) fn read_folder(root: &Path) -> Folder {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| (name(&path), std::fs::read(&path).unwrap()))
        .collect()
}

fn at(step: Step) -> bool {
    RECORDING.with_borrow_mut(|recording| {
        if let Some(recording) = recording {
            let seen = read_folder(&recording.root);
            recording.trace.push((step, seen));
        }
        recording.is_some()
    })
}

pub(super) fn reached() {
    at(Step::Reached);
}

pub(super) fn staged(path: &Path) -> bool {
    if flush().is_some_and(Flush::orders) {
        return at(Step::FileOrdered(name(path)));
    }
    file_synced(path)
}

pub(super) fn file_synced(path: &Path) -> bool {
    at(Step::FileSynced(name(path)))
}

pub(super) fn published(from: &Path, to: &Path) {
    at(Step::Published(name(from), name(to)));
}

pub(super) fn folder_flushed() -> Option<bool> {
    let flushed = flush()? != Flush::OrderThenRefused;
    Some(flushed && at(Step::FolderSynced))
}

pub(super) fn flush() -> Option<Flush> {
    RECORDING.with_borrow(|recording| recording.as_ref().map(|recording| recording.flush))
}

pub(super) fn refuse_from(level: Refused) -> io::Result<()> {
    RECORDING.with_borrow(|recording| match recording {
        Some(recording) if recording.refused >= level => {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        _ => Ok(()),
    })
}

pub(crate) fn record<T>(
    root: &Path,
    refused: Refused,
    flush: Flush,
    save: impl FnOnce() -> T,
) -> (T, Trace) {
    RECORDING.set(Some(Recording {
        root: root.to_path_buf(),
        refused,
        flush,
        trace: Vec::new(),
    }));
    let saved = save();
    reached();
    (saved, RECORDING.take().unwrap().trace)
}

struct File {
    synced: Option<Vec<u8>>,
    ordered_before: Option<usize>,
    now: Vec<u8>,
}

impl File {
    fn after_a_cut(&self, a_later_name_landed: bool) -> Vec<Vec<u8>> {
        if a_later_name_landed || self.synced.as_ref() == Some(&self.now) {
            return vec![self.now.clone()];
        }
        let half = self.now[..self.now.len() / 2].to_vec();
        [Vec::new(), half, self.now.clone()]
            .into_iter()
            .chain(self.synced.clone())
            .collect()
    }
}

type Names = BTreeMap<String, usize>;
type Renaming = Vec<(String, Option<usize>)>;

struct Disk {
    files: Vec<File>,
    shown: Names,
    landed: Names,
    pending: Vec<Renaming>,
}

fn renamed(names: &mut Names, change: &Renaming) {
    for (name, file) in change {
        match file {
            Some(file) => names.insert(name.clone(), *file),
            None => names.remove(name),
        };
    }
}

impl Disk {
    fn change(&mut self, change: Renaming) {
        renamed(&mut self.shown, &change);
        self.pending.push(change);
    }

    fn land_names_of(&mut self, file: usize) {
        let (landing, pending) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|change| change.iter().any(|(_, named)| *named == Some(file)));
        self.pending = pending;
        for change in &landing {
            renamed(&mut self.landed, change);
        }
    }

    fn notice(&mut self, seen: &Folder) {
        let gone: Vec<String> = self
            .shown
            .keys()
            .filter(|name| !seen.contains_key(*name))
            .cloned()
            .collect();
        for name in gone {
            self.change(vec![(name, None)]);
        }
        for (name, bytes) in seen {
            if let Some(file) = self.shown.get(name) {
                let file = &mut self.files[*file];
                if file.now != *bytes {
                    file.ordered_before = None;
                    file.now.clone_from(bytes);
                }
            } else {
                self.files.push(File {
                    synced: None,
                    ordered_before: None,
                    now: bytes.clone(),
                });
                self.change(vec![(name.clone(), Some(self.files.len() - 1))]);
            }
        }
    }

    fn landings(&self, cut: PowerCut) -> Vec<(Names, HashSet<usize>)> {
        let count = self.pending.len();
        let kept: Vec<Vec<bool>> = match cut {
            PowerCut::LosesAnyUnsyncedChange => {
                assert!(count < 12, "too many changes without a folder sync");
                (0..1usize << count)
                    .map(|mask| (0..count).map(|bit| mask >> bit & 1 == 1).collect())
                    .collect()
            }
            PowerCut::LosesTheLatestChangesWithoutFolderSyncs => (0..=count)
                .map(|end| (0..count).map(|at| at < end).collect())
                .collect(),
        };
        kept.into_iter()
            .map(|kept| {
                let mut names = self.landed.clone();
                let mut whole = HashSet::new();
                let changes = self.pending.iter().enumerate().zip(kept);
                for ((at, change), _) in changes.filter(|(_, kept)| *kept) {
                    renamed(&mut names, change);
                    whole.extend(change.iter().filter_map(|(_, file)| *file).filter(|file| {
                        self.files[*file]
                            .ordered_before
                            .is_some_and(|before| before <= at)
                    }));
                }
                (names, whole)
            })
            .collect()
    }

    fn folders(&self, cut: PowerCut) -> Vec<Folder> {
        let mut found = Vec::new();
        for (names, whole) in self.landings(cut) {
            let mut folders = vec![(Folder::new(), BTreeMap::new())];
            for (name, file) in &names {
                folders = folders
                    .into_iter()
                    .flat_map(|(folder, chosen): (Folder, BTreeMap<usize, Vec<u8>>)| {
                        let contents = match chosen.get(file) {
                            Some(bytes) => vec![bytes.clone()],
                            None => self.files[*file].after_a_cut(whole.contains(file)),
                        };
                        contents.into_iter().map(move |bytes| {
                            let (mut folder, mut chosen) = (folder.clone(), chosen.clone());
                            chosen.insert(*file, bytes.clone());
                            folder.insert(name.clone(), bytes);
                            (folder, chosen)
                        })
                    })
                    .collect();
            }
            found.extend(folders.into_iter().map(|(folder, _)| folder));
        }
        found
    }
}

fn walk(
    start: &Folder,
    trace: &[(Step, Folder)],
    cut: PowerCut,
    flush: Flush,
    mut look: impl FnMut(&Disk, String),
) -> Disk {
    let names: Names = start.keys().cloned().zip(0..).collect();
    let mut disk = Disk {
        files: start
            .values()
            .map(|bytes| File {
                synced: Some(bytes.clone()),
                ordered_before: None,
                now: bytes.clone(),
            })
            .collect(),
        shown: names.clone(),
        landed: names,
        pending: Vec::new(),
    };
    for (index, (step, seen)) in trace.iter().enumerate() {
        if let Step::Published(from, to) = step {
            let mut change = vec![(to.clone(), Some(disk.shown[from]))];
            if !seen.contains_key(from) {
                change.push((from.clone(), None));
            }
            disk.change(change);
        }
        disk.notice(seen);
        look(&disk, format!("at step {index} {step:?}"));
        match step {
            Step::FileOrdered(name) => {
                let before = disk.pending.len();
                disk.files[disk.shown[name]].ordered_before = Some(before);
            }
            Step::FileSynced(name) => {
                let file = &mut disk.files[disk.shown[name]];
                file.synced = Some(file.now.clone());
                if flush == Flush::File && cut == PowerCut::LosesAnyUnsyncedChange {
                    disk.land_names_of(disk.shown[name]);
                }
            }
            Step::FolderSynced if cut == PowerCut::LosesAnyUnsyncedChange => {
                disk.landed = disk.shown.clone();
                disk.pending.clear();
                for file in &mut disk.files {
                    if file.ordered_before.take().is_some() {
                        file.synced = Some(file.now.clone());
                    }
                }
            }
            Step::FolderSynced | Step::Published(..) | Step::Reached => {}
        }
        look(&disk, format!("after step {index} {step:?}"));
    }
    disk
}

pub(crate) fn crash_folders(
    start: &Folder,
    trace: &[(Step, Folder)],
    cut: PowerCut,
    flush: Flush,
) -> Vec<(String, Folder)> {
    let mut known = HashSet::new();
    let mut found = Vec::new();
    walk(start, trace, cut, flush, |disk, when| {
        for folder in disk.folders(cut) {
            if known.insert(folder.clone()) {
                found.push((when.clone(), folder));
            }
        }
    });
    found
}

pub(crate) fn folders_once_saved(
    start: &Folder,
    trace: &[(Step, Folder)],
    flush: Flush,
) -> Vec<Folder> {
    let cut = PowerCut::LosesAnyUnsyncedChange;
    walk(start, trace, cut, flush, |_, _| {}).folders(cut)
}

pub(crate) fn show(root: &Path, shown: &mut Folder, next: &Folder) {
    let names: BTreeSet<&String> = shown.keys().chain(next.keys()).collect();
    for name in names {
        match next.get(name) {
            Some(bytes) if shown.get(name) == Some(bytes) => {}
            Some(bytes) => std::fs::write(root.join(name), bytes).unwrap(),
            None => std::fs::remove_file(root.join(name)).unwrap(),
        }
    }
    shown.clone_from(next);
}
