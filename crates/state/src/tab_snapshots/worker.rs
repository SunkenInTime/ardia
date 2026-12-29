use super::SnapshotDisk;
use super::cache::Index;
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

pub(super) enum Job {
    Load(String, u64),
    Write(String, u64),
    Remove(String),
    Sweep(Vec<String>),
    Settle(Sender<()>),
}

pub(super) struct Worker<D> {
    pub(super) disk: D,
    pub(super) index: Arc<Mutex<Index>>,
    pub(super) jobs: Receiver<Job>,
    pub(super) stuck: Vec<Job>,
}

impl<D: SnapshotDisk> Worker<D> {
    pub(super) fn run(mut self) {
        while let Ok(job) = self.jobs.recv() {
            self.perform(job);
        }
    }

    pub(super) fn perform(&mut self, job: Job) {
        for refused in std::mem::take(&mut self.stuck) {
            self.work(refused);
        }
        self.work(job);
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Load(name, ticket) => {
                let most = self.index.lock().limits.each;
                let picture = self.disk.read(&name, most);
                let gone = self.index.lock().loaded(name, ticket, picture);
                self.remove(gone);
            }
            Job::Write(name, ticket) => {
                let unwritten = self.index.lock().unwritten(ticket);
                let Some(picture) = unwritten else { return };
                let written = self.stuck.is_empty() && self.disk.write(&name, &picture);
                let gone = self.index.lock().written(name, ticket, written);
                self.remove(gone);
            }
            Job::Remove(name) => self.remove(vec![name]),
            Job::Sweep(keep) if self.disk.sweep(&keep) => {}
            Job::Sweep(keep) => self.stuck.push(Job::Sweep(keep)),
            Job::Settle(done) => done.send(()).unwrap_or_default(),
        }
    }

    fn remove(&mut self, names: Vec<String>) {
        for name in names.into_iter().filter(|name| !self.disk.remove(name)) {
            self.stuck
                .retain(|job| !matches!(job, Job::Remove(same) if *same == name));
            self.stuck.push(Job::Remove(name));
        }
    }
}
