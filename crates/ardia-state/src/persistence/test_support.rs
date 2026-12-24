use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) type Folder = BTreeMap<String, Vec<u8>>;
pub(crate) type Trace = Vec<(Step, Folder)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Reached,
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

struct Recording {
    root: PathBuf,
    refused: Refused,
    trace: Trace,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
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

pub(super) fn file_synced(path: &Path) -> bool {
    at(Step::FileSynced(name(path)))
}

pub(super) fn published(from: &Path, to: &Path) {
    at(Step::Published(name(from), name(to)));
}

pub(super) fn folder_synced() -> bool {
    at(Step::FolderSynced)
}

pub(super) fn refuse_from(level: Refused) -> io::Result<()> {
    RECORDING.with_borrow(|recording| match recording {
        Some(recording) if recording.refused >= level => {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        _ => Ok(()),
    })
}

pub(crate) fn record<T>(root: &Path, refused: Refused, save: impl FnOnce() -> T) -> (T, Trace) {
    RECORDING.set(Some(Recording {
        root: root.to_path_buf(),
        refused,
        trace: Vec::new(),
    }));
    let saved = save();
    reached();
    (saved, RECORDING.take().unwrap().trace)
}

struct File {
    synced: Option<Vec<u8>>,
    now: Vec<u8>,
}

impl File {
    fn after_a_cut(&self) -> Vec<Vec<u8>> {
        if self.synced.as_ref() == Some(&self.now) {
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
                self.files[*file].now.clone_from(bytes);
            } else {
                self.files.push(File {
                    synced: None,
                    now: bytes.clone(),
                });
                self.change(vec![(name.clone(), Some(self.files.len() - 1))]);
            }
        }
    }

    fn landings(&self, cut: PowerCut) -> Vec<Names> {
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
                for (change, _) in self.pending.iter().zip(kept).filter(|(_, kept)| *kept) {
                    renamed(&mut names, change);
                }
                names
            })
            .collect()
    }

    fn folders(&self, cut: PowerCut) -> Vec<Folder> {
        let mut found = Vec::new();
        for names in self.landings(cut) {
            let mut folders = vec![(Folder::new(), BTreeMap::new())];
            for (name, file) in &names {
                folders = folders
                    .into_iter()
                    .flat_map(|(folder, chosen): (Folder, BTreeMap<usize, Vec<u8>>)| {
                        let contents = match chosen.get(file) {
                            Some(bytes) => vec![bytes.clone()],
                            None => self.files[*file].after_a_cut(),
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

pub(crate) fn crash_folders(
    start: &Folder,
    trace: &[(Step, Folder)],
    cut: PowerCut,
) -> Vec<(String, Folder)> {
    let names: Names = start.keys().cloned().zip(0..).collect();
    let mut disk = Disk {
        files: start
            .values()
            .map(|bytes| File {
                synced: Some(bytes.clone()),
                now: bytes.clone(),
            })
            .collect(),
        shown: names.clone(),
        landed: names,
        pending: Vec::new(),
    };
    let mut known = HashSet::new();
    let mut found = Vec::new();
    for (index, (step, seen)) in trace.iter().enumerate() {
        if let Step::Published(from, to) = step {
            let mut change = vec![(to.clone(), Some(disk.shown[from]))];
            if !seen.contains_key(from) {
                change.push((from.clone(), None));
            }
            disk.change(change);
        }
        disk.notice(seen);
        let mut add = |disk: &Disk, when: &str| {
            for folder in disk.folders(cut) {
                if known.insert(folder.clone()) {
                    found.push((format!("{when} step {index} {step:?}"), folder));
                }
            }
        };
        add(&disk, "at");
        match step {
            Step::FileSynced(name) => {
                let file = &mut disk.files[disk.shown[name]];
                file.synced = Some(file.now.clone());
            }
            Step::FolderSynced if cut == PowerCut::LosesAnyUnsyncedChange => {
                disk.landed = disk.shown.clone();
                disk.pending.clear();
            }
            Step::FolderSynced | Step::Published(..) | Step::Reached => {}
        }
        add(&disk, "after");
    }
    found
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
