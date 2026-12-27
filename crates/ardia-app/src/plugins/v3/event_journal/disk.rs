use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::Instant;

use parking_lot::Mutex;

use super::{EventJournal, Inner, JournalEvent, prepare_persist_batch, prepare_rewrite_journal};
use crate::folder_watch::start_later::{Start, try_until_settled};
use crate::plugins::v3::host::storage::{set_private_dir, set_private_file, wipe_profile_storage};

#[derive(Default)]
struct DiskWriter {
    path: Option<PathBuf>,
    file: Option<std::fs::File>,
}

impl DiskWriter {
    fn reset(&mut self) {
        self.file = None;
        self.path = None;
    }

    fn append(&mut self, path: &Path, lines: &[String]) {
        if self.path.as_deref() != Some(path) || self.file.is_none() {
            self.reset();
            if let Some(parent) = path.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    return;
                }
                set_private_dir(parent);
            }
            let Ok(file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            else {
                return;
            };
            set_private_file(path);
            self.path = Some(path.to_path_buf());
            self.file = Some(file);
        }
        let Some(file) = self.file.as_mut() else {
            return;
        };
        for line in lines {
            if writeln!(file, "{line}").is_err() {
                self.reset();
                return;
            }
        }
    }
}

pub(super) enum DiskOp {
    Append {
        path: PathBuf,
        lines: Vec<String>,
    },
    Rewrite {
        path: PathBuf,
        lines: std::vec::IntoIter<String>,
        for_purge: bool,
    },
    WipeProfile {
        data_dir: PathBuf,
        profile: String,
    },
    RetryWipes,
    Flush(mpsc::Sender<()>),
}

#[derive(Clone, Default)]
pub(super) struct Disk {
    rewrite_owed: Arc<AtomicBool>,
    pub(super) purge_owed: Arc<AtomicBool>,
    pending_wipes: Arc<Mutex<Vec<(PathBuf, String)>>>,
    #[cfg(test)]
    pub(super) refuses_threads: Arc<AtomicBool>,
    #[cfg(test)]
    pub(super) timer_by_hand: Arc<AtomicBool>,
    #[cfg(test)]
    pub(super) ran_on: Arc<Mutex<Vec<std::thread::ThreadId>>>,
}

impl Disk {
    fn start(&self, inner: &mut Inner) -> bool {
        if inner.disk_tx.is_some() {
            return true;
        }
        #[cfg(test)]
        if self.refuses_threads.load(Ordering::Acquire) {
            return false;
        }
        let (tx, rx) = mpsc::channel::<DiskOp>();
        let disk = self.clone();
        let started = crate::counted::thread_under(
            "ardia-plugin-journal",
            crate::counted::token(),
            move || {
                let mut writer = DiskWriter::default();
                while let Ok(op) = rx.recv() {
                    run_disk_op(op, &disk, &mut writer);
                }
            },
        )
        .is_ok();
        inner.disk_tx = started.then_some(tx);
        started
    }

    pub(super) fn owes(&self) -> bool {
        self.rewrite_owed.load(Ordering::Acquire) || !self.pending_wipes.lock().is_empty()
    }

    fn rewrite(&self, inner: &mut Inner, purge: bool) -> Option<DiskOp> {
        prepare_rewrite_journal(inner, purge || self.purge_owed.load(Ordering::Acquire))
    }

    fn save_whole(&self, path: &Path, lines: impl Iterator<Item = String>, for_purge: bool) {
        let mut succeeded = false;
        if let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_ok()
        {
            set_private_dir(parent);
            let mut text = String::new();
            for line in lines {
                text.push_str(&line);
                text.push('\n');
            }
            succeeded = ardia_fs::durable::replace(
                path,
                text.as_bytes(),
                ardia_fs::durable::Options::PLAIN.private(),
            )
            .is_ok();
        }
        let purge = for_purge || self.purge_owed.load(Ordering::Acquire);
        let kept = !succeeded && purge && !removed(path);
        self.rewrite_owed.store(!succeeded, Ordering::Release);
        self.purge_owed.store(kept, Ordering::Release);
    }

    fn save_owed_here(&self, op: DiskOp) {
        #[cfg(test)]
        self.ran_on.lock().push(std::thread::current().id());
        retry_pending_wipes(&self.pending_wipes);
        if let DiskOp::Rewrite {
            path,
            lines,
            for_purge,
        } = op
        {
            self.save_whole(&path, lines, for_purge);
        }
    }

    fn owed(&self, inner: &mut Inner) -> DiskOp {
        let rewrite = self.rewrite_owed.load(Ordering::Acquire);
        rewrite
            .then(|| self.rewrite(inner, false))
            .flatten()
            .unwrap_or(DiskOp::RetryWipes)
    }

    #[cfg(test)]
    pub(super) fn wipes_owed(&self) -> Vec<(PathBuf, String)> {
        self.pending_wipes.lock().clone()
    }
}

fn send(inner: &Inner, op: DiskOp) {
    if let Some(tx) = &inner.disk_tx {
        let _ = tx.send(op);
    }
}

pub(super) fn try_again(inner: &Weak<Mutex<Inner>>, disk: &Disk) -> Start {
    let Some(inner) = inner.upgrade() else {
        return Start::Settled;
    };
    let mut inner = inner.lock();
    if !disk.start(&mut inner) {
        return Start::Refused;
    }
    inner.trying_again = false;
    if disk.owes() {
        let op = disk.owed(&mut inner);
        send(&inner, op);
    }
    Start::Settled
}

impl EventJournal {
    pub(super) fn persist(&self, inner: &mut Inner, batch: &[JournalEvent], purge: bool) {
        if inner.path.is_none() {
            return;
        }
        if !self.disk.start(inner) {
            self.disk.rewrite_owed.store(true, Ordering::Release);
            if purge {
                self.disk.purge_owed.store(true, Ordering::Release);
            }
            return self.write_later(inner);
        }
        let op = if purge || self.disk.rewrite_owed.load(Ordering::Acquire) {
            self.disk.rewrite(inner, purge)
        } else {
            prepare_persist_batch(inner, batch)
        };
        if let Some(op) = op {
            send(inner, op);
        }
    }

    pub(super) fn wipe(&self, inner: &mut Inner, data_dir: PathBuf, profile: String) {
        if self.disk.start(inner) {
            send(inner, DiskOp::WipeProfile { data_dir, profile });
        } else {
            owe_wipe(&self.disk.pending_wipes, (data_dir, profile));
            self.write_later(inner);
        }
    }

    fn write_later(&self, inner: &mut Inner) {
        if inner.trying_again {
            return;
        }
        log::warn!(target: "ardia_app::plugins::v3", "the plugin journal is saved once a thread can start");
        #[cfg(test)]
        if self.disk.timer_by_hand.load(Ordering::Acquire) {
            inner.trying_again = true;
            return;
        }
        let (journal, disk) = (Arc::downgrade(&self.inner), self.disk.clone());
        inner.trying_again =
            try_until_settled("plugin journal", move || try_again(&journal, &disk));
    }

    pub fn finish_by(&self, deadline: Instant) -> bool {
        let written = self.flush_until(deadline);
        if !self.disk.owes() {
            return written;
        }
        let mut inner = self.inner.lock();
        let started = self.disk.start(&mut inner);
        let op = self.disk.owed(&mut inner);
        if started {
            send(&inner, op);
            drop(inner);
            self.flush_until(deadline) && !self.disk.owes()
        } else {
            drop(inner);
            self.disk.save_owed_here(op);
            written && !self.disk.owes()
        }
    }
}

fn removed(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(problem) => problem.kind() == std::io::ErrorKind::NotFound,
    }
}

fn owe_wipe(pending_wipes: &Mutex<Vec<(PathBuf, String)>>, item: (PathBuf, String)) {
    let mut pending = pending_wipes.lock();
    if !pending.contains(&item) {
        pending.push(item);
    }
}

fn retry_pending_wipes(pending_wipes: &Mutex<Vec<(PathBuf, String)>>) {
    let queued = {
        let mut guard = pending_wipes.lock();
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    let mut remaining = Vec::new();
    for (data_dir, profile) in queued {
        let (_, complete) = wipe_profile_storage(&data_dir, &profile);
        if !complete {
            remaining.push((data_dir, profile));
        }
    }
    for item in remaining {
        owe_wipe(pending_wipes, item);
    }
}

fn run_disk_op(op: DiskOp, disk: &Disk, writer: &mut DiskWriter) {
    #[cfg(test)]
    disk.ran_on.lock().push(std::thread::current().id());
    retry_pending_wipes(&disk.pending_wipes);
    match op {
        DiskOp::Append { path, lines } => {
            writer.append(&path, &lines);
        }
        DiskOp::Rewrite {
            path,
            lines,
            for_purge,
        } => {
            writer.reset();
            disk.save_whole(&path, lines, for_purge);
        }
        DiskOp::WipeProfile { data_dir, profile } => {
            let (_, complete) = wipe_profile_storage(&data_dir, &profile);
            if !complete {
                owe_wipe(&disk.pending_wipes, (data_dir, profile));
            }
        }
        DiskOp::RetryWipes => {}
        DiskOp::Flush(done) => {
            writer.reset();
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flushed_journal_is_closed_and_written_to_again_later() {
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("journal.jsonl");
        let (disk, mut writer) = (Disk::default(), DiskWriter::default());
        for line in ["first", "second"] {
            let (path, lines) = (path.clone(), vec![line.to_owned()]);
            run_disk_op(DiskOp::Append { path, lines }, &disk, &mut writer);
            assert!(writer.file.is_some());
            let (done, flushed) = mpsc::channel();
            run_disk_op(DiskOp::Flush(done), &disk, &mut writer);
            flushed.try_recv().unwrap();
            assert!(writer.file.is_none(), "the journal stays open after a quit");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");
    }
}
