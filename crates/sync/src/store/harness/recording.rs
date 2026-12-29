use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use super::super::durable::Durable;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Read(PathBuf),
    List(PathBuf),
    CreateDir(PathBuf),
    WriteTmp(PathBuf),
    Fsync(PathBuf),
    Rename(PathBuf, PathBuf),
    FsyncDir(PathBuf),
    Remove(PathBuf),
    RemoveDirAll(PathBuf),
    Outside(String),
}

impl Op {
    pub fn boundary(&self) -> bool {
        !matches!(self, Op::Read(_) | Op::List(_))
    }
}

#[derive(Default)]
struct Steps {
    log: Vec<Op>,
    boundaries: usize,
    crash_at: Option<usize>,
    fail_at: BTreeSet<usize>,
    dir_sync_unsupported: bool,
    unsupported_at: BTreeSet<usize>,
    lookups_fail_from: Option<usize>,
    flush_attempts: usize,
    failed: Option<Op>,
    failing_read: Option<PathBuf>,
    dead: bool,
}

#[derive(Clone, Default)]
pub struct Recorder {
    steps: Arc<Mutex<Steps>>,
}

pub fn dead() -> io::Error {
    io::Error::other("the process crashed here")
}

impl Recorder {
    pub fn crash_at(&self, boundary: usize) {
        self.steps.lock().crash_at = Some(boundary);
    }

    pub fn fail_reads_of(&self, path: &Path) {
        self.steps.lock().failing_read = Some(path.to_path_buf());
    }

    pub fn unsupported_at(&self, boundary: usize) {
        self.steps.lock().unsupported_at.insert(boundary);
    }

    pub fn lookups_fail_from(&self, boundary: usize) {
        self.steps.lock().lookups_fail_from = Some(boundary);
    }

    pub fn lookups_fail(&self) -> bool {
        let steps = self.steps.lock();
        steps
            .lookups_fail_from
            .is_some_and(|from| steps.boundaries >= from)
    }

    pub fn flush_attempts(&self) -> usize {
        self.steps.lock().flush_attempts
    }

    fn note_flush_attempt(&self) {
        self.steps.lock().flush_attempts += 1;
    }

    pub fn dir_sync_unsupported(&self) {
        self.steps.lock().dir_sync_unsupported = true;
    }

    pub fn dir_sync_is_unsupported(&self) -> bool {
        self.steps.lock().dir_sync_unsupported
    }

    pub fn fail_at(&self, boundary: usize) {
        self.steps.lock().fail_at.insert(boundary);
    }

    pub fn boundaries(&self) -> usize {
        self.steps.lock().boundaries
    }

    pub fn failed(&self) -> Option<Op> {
        self.steps.lock().failed.clone()
    }

    pub fn is_dead(&self) -> bool {
        self.steps.lock().dead
    }

    pub fn log(&self) -> Vec<Op> {
        self.steps.lock().log.clone()
    }

    pub fn step(&self, op: Op) -> io::Result<()> {
        let mut steps = self.steps.lock();
        if steps.dead {
            return Err(dead());
        }
        if !op.boundary() {
            if let Op::Read(path) = &op
                && steps.failing_read.as_ref() == Some(path)
            {
                steps.failing_read = None;
                return Err(io::Error::other("injected read failure"));
            }
            steps.log.push(op);
            return Ok(());
        }
        let at = steps.boundaries;
        if steps.crash_at == Some(at) {
            steps.dead = true;
            return Err(dead());
        }
        steps.boundaries += 1;
        if matches!(op, Op::FsyncDir(_)) && steps.unsupported_at.remove(&at) {
            steps.failed = Some(op);
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "injected unsupported directory flush",
            ));
        }
        if steps.fail_at.remove(&at) {
            steps.failed = Some(op);
            return Err(io::Error::other("injected I/O failure"));
        }
        steps.log.push(op);
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Inode {
    live: Vec<u8>,
    synced: Option<Vec<u8>>,
}

#[derive(Clone, Default)]
struct Disk {
    live: BTreeMap<PathBuf, u64>,
    durable: BTreeMap<PathBuf, u64>,
    live_dirs: BTreeSet<PathBuf>,
    durable_dirs: BTreeSet<PathBuf>,
    inodes: BTreeMap<u64, Inode>,
    next: u64,
    last_renamed: Option<PathBuf>,
}

pub struct RecordingFs {
    disk: Mutex<Disk>,
    pub recorder: Recorder,
    root: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Durable,
    Flushed,
    Dir(usize),
    TornLast,
}

pub struct Image {
    pub files: BTreeMap<PathBuf, Vec<u8>>,
    pub dirs: BTreeSet<PathBuf>,
}

fn parent(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

impl RecordingFs {
    pub fn new(root: &Path, recorder: Recorder) -> RecordingFs {
        let mut disk = Disk::default();
        for dir in root.ancestors() {
            disk.live_dirs.insert(dir.to_path_buf());
            disk.durable_dirs.insert(dir.to_path_buf());
        }
        RecordingFs {
            disk: Mutex::new(disk),
            recorder,
            root: root.to_path_buf(),
        }
    }

    pub fn from_image(root: &Path, image: &Image, recorder: Recorder) -> RecordingFs {
        RecordingFs::from_images(root, image, &BTreeSet::new(), image, recorder)
    }

    pub fn from_images(
        root: &Path,
        live: &Image,
        synced: &BTreeSet<PathBuf>,
        durable: &Image,
        recorder: Recorder,
    ) -> RecordingFs {
        let fs = RecordingFs::new(root, recorder);
        {
            let mut disk = fs.disk.lock();
            for dir in &live.dirs {
                disk.live_dirs.insert(dir.clone());
            }
            for dir in &durable.dirs {
                disk.durable_dirs.insert(dir.clone());
            }
            for (path, bytes) in &live.files {
                let same = durable.files.get(path) == Some(bytes);
                let ino = disk.next;
                disk.next += 1;
                disk.inodes.insert(
                    ino,
                    Inode {
                        live: bytes.clone(),
                        synced: (same || synced.contains(path)).then(|| bytes.clone()),
                    },
                );
                disk.live.insert(path.clone(), ino);
                if same {
                    disk.durable.insert(path.clone(), ino);
                }
            }
            for (path, bytes) in &durable.files {
                if disk.durable.contains_key(path) {
                    continue;
                }
                let ino = disk.next;
                disk.next += 1;
                disk.inodes.insert(
                    ino,
                    Inode {
                        live: bytes.clone(),
                        synced: Some(bytes.clone()),
                    },
                );
                disk.durable.insert(path.clone(), ino);
            }
        }
        fs
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn pending_dirs(&self) -> Vec<PathBuf> {
        let disk = self.disk.lock();
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        for (path, ino) in &disk.live {
            if disk.durable.get(path) != Some(ino) {
                dirs.insert(parent(path));
            }
        }
        for path in disk.durable.keys() {
            if !disk.live.contains_key(path) {
                dirs.insert(parent(path));
            }
        }
        for dir in disk.live_dirs.symmetric_difference(&disk.durable_dirs) {
            dirs.insert(parent(dir));
        }
        dirs.into_iter().collect()
    }

    pub fn variants(&self) -> Vec<Variant> {
        let mut out = vec![Variant::Durable, Variant::Flushed];
        let pending = self.pending_dirs();
        if pending.len() > 1 {
            out.extend((0..pending.len().min(3)).map(Variant::Dir));
        }
        let disk = self.disk.lock();
        let unsynced_rename = disk
            .last_renamed
            .as_ref()
            .and_then(|path| disk.live.get(path))
            .is_some_and(|ino| disk.inodes[ino].synced.is_none());
        if unsynced_rename {
            out.push(Variant::TornLast);
        }
        out
    }

    pub fn image(&self, variant: Variant) -> Image {
        self.image_with_data(variant).0
    }

    pub fn image_with_data(&self, variant: Variant) -> (Image, BTreeSet<PathBuf>) {
        let pending = self.pending_dirs();
        let disk = self.disk.lock();
        let flushed_dir = |dir: &Path| match variant {
            Variant::Durable => false,
            Variant::Flushed | Variant::TornLast => true,
            Variant::Dir(i) => pending.get(i).is_some_and(|d| d == dir),
        };
        let mut dirs: BTreeSet<PathBuf> = disk
            .durable_dirs
            .iter()
            .filter(|d| !flushed_dir(&parent(d)) || disk.live_dirs.contains(*d))
            .cloned()
            .collect();
        for dir in &disk.live_dirs {
            if flushed_dir(&parent(dir)) {
                dirs.insert(dir.clone());
            }
        }
        let mut names: BTreeMap<PathBuf, u64> = BTreeMap::new();
        for (path, ino) in &disk.durable {
            if !flushed_dir(&parent(path)) {
                names.insert(path.clone(), *ino);
            }
        }
        for (path, ino) in &disk.live {
            if flushed_dir(&parent(path)) {
                names.insert(path.clone(), *ino);
            }
        }
        let reachable = |path: &Path| path.ancestors().skip(1).all(|a| dirs.contains(a));
        let mut files = BTreeMap::new();
        let mut synced = BTreeSet::new();
        for (path, ino) in names {
            if !reachable(&path) {
                continue;
            }
            let inode = &disk.inodes[&ino];
            let bytes = match variant {
                Variant::Flushed | Variant::TornLast => inode.live.clone(),
                _ => inode.synced.clone().unwrap_or_default(),
            };
            let durable_data = match variant {
                Variant::Flushed | Variant::TornLast => inode.synced.as_ref() == Some(&inode.live),
                _ => true,
            };
            if durable_data {
                synced.insert(path.clone());
            }
            files.insert(path, bytes);
        }
        if variant == Variant::TornLast
            && let Some(last) = &disk.last_renamed
            && let Some(bytes) = files.get_mut(last)
        {
            bytes.truncate(bytes.len() / 2);
            synced.insert(last.clone());
        }
        let kept = dirs.iter().filter(|d| reachable(d)).cloned().collect();
        (Image { files, dirs: kept }, synced)
    }

    pub fn live_file(&self, path: &Path) -> Option<Vec<u8>> {
        let disk = self.disk.lock();
        disk.live.get(path).map(|ino| disk.inodes[ino].live.clone())
    }
}

fn missing(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, path.display().to_string())
}

impl Durable for RecordingFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.recorder.step(Op::Read(path.to_path_buf()))?;
        Ok(self.live_file(path))
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<String>> {
        self.recorder.step(Op::List(dir.to_path_buf()))?;
        let disk = self.disk.lock();
        let mut names: BTreeSet<String> = BTreeSet::new();
        for path in disk.live.keys().chain(disk.live_dirs.iter()) {
            if parent(path) == dir
                && let Some(name) = path.file_name()
            {
                names.insert(name.to_string_lossy().into_owned());
            }
        }
        Ok(names.into_iter().collect())
    }

    fn exists(&self, path: &Path) -> bool {
        if self.recorder.lookups_fail() {
            return false;
        }
        let disk = self.disk.lock();
        disk.live.contains_key(path) || disk.live_dirs.contains(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        if path
            .ancestors()
            .all(|a| self.disk.lock().live_dirs.contains(a))
        {
            return Ok(());
        }
        self.recorder.step(Op::CreateDir(path.to_path_buf()))?;
        let mut disk = self.disk.lock();
        for dir in path.ancestors() {
            disk.live_dirs.insert(dir.to_path_buf());
        }
        Ok(())
    }

    fn write_tmp(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if !self.disk.lock().live_dirs.contains(&parent(path)) {
            return Err(missing(path));
        }
        self.recorder.step(Op::WriteTmp(path.to_path_buf()))?;
        let mut disk = self.disk.lock();
        let ino = disk.next;
        disk.next += 1;
        disk.inodes.insert(
            ino,
            Inode {
                live: bytes.to_vec(),
                synced: None,
            },
        );
        disk.live.insert(path.to_path_buf(), ino);
        Ok(())
    }

    fn fsync(&self, path: &Path) -> io::Result<()> {
        let Some(ino) = self.disk.lock().live.get(path).copied() else {
            return Err(missing(path));
        };
        self.recorder.step(Op::Fsync(path.to_path_buf()))?;
        let mut disk = self.disk.lock();
        let inode = disk.inodes.get_mut(&ino).ok_or_else(|| missing(path))?;
        inode.synced = Some(inode.live.clone());
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if !self.disk.lock().live.contains_key(from) {
            return Err(missing(from));
        }
        self.recorder
            .step(Op::Rename(from.to_path_buf(), to.to_path_buf()))?;
        let mut disk = self.disk.lock();
        let ino = disk.live.remove(from).ok_or_else(|| missing(from))?;
        disk.live.insert(to.to_path_buf(), ino);
        disk.last_renamed = Some(to.to_path_buf());
        Ok(())
    }

    fn fsync_dir(&self, dir: &Path) -> io::Result<()> {
        self.recorder.note_flush_attempt();
        if self.recorder.dir_sync_is_unsupported() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this filesystem can't flush a directory",
            ));
        }
        self.recorder.step(Op::FsyncDir(dir.to_path_buf()))?;
        let mut disk = self.disk.lock();
        let Disk {
            live,
            durable,
            live_dirs,
            durable_dirs,
            last_renamed,
            ..
        } = &mut *disk;
        durable.retain(|path, _| parent(path) != dir);
        for (path, ino) in live.iter() {
            if parent(path) == dir {
                durable.insert(path.clone(), *ino);
            }
        }
        durable_dirs.retain(|d| parent(d) != dir || live_dirs.contains(d));
        for d in live_dirs.iter() {
            if parent(d) == dir {
                durable_dirs.insert(d.clone());
            }
        }
        if last_renamed.as_deref().is_some_and(|p| parent(p) == dir) {
            *last_renamed = None;
        }
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        if !self.disk.lock().live.contains_key(path) {
            return Ok(());
        }
        self.recorder.step(Op::Remove(path.to_path_buf()))?;
        self.disk.lock().live.remove(path);
        Ok(())
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        if !self.disk.lock().live_dirs.contains(path) {
            return Ok(());
        }
        self.recorder.step(Op::RemoveDirAll(path.to_path_buf()))?;
        let mut disk = self.disk.lock();
        disk.live.retain(|p, _| !p.starts_with(path));
        disk.live_dirs.retain(|d| !d.starts_with(path));
        Ok(())
    }

    fn lock(&self, _path: &Path) -> io::Result<Box<dyn Send + Sync>> {
        Ok(Box::new(()))
    }

    fn ubiquitous(&self, _dir: &Path) -> bool {
        false
    }
}
