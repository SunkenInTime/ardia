use super::worker::{Job, Worker};
use super::{HEADER_LEN, PageTrust, SnapshotDisk, SnapshotFolder, SnapshotPage, may_snapshot};
use crate::omnibox::suggest::document_key;
use crate::tabs::Tab;
use crate::{BrowserState, DataDir, PersistError, ProfileId, TabId};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct SnapshotLimits {
    pub each: usize,
    pub total: usize,
    pub count: usize,
}

impl SnapshotLimits {
    pub const DESKTOP: SnapshotLimits = SnapshotLimits {
        each: 2 << 20,
        total: 24 << 20,
        count: 32,
    };
}

enum Held {
    Reading,
    Ready(Arc<[u8]>),
    Writing(Arc<[u8]>),
    Stored,
}

struct Entry {
    page: SnapshotPage,
    name: String,
    size: usize,
    ticket: u64,
    held: Held,
}

pub(super) struct Index {
    oldest_first: Vec<Entry>,
    pub(super) limits: SnapshotLimits,
    tickets: u64,
}

impl Index {
    fn add(&mut self, page: SnapshotPage, size: usize, held: Held) -> (String, u64) {
        self.tickets += 1;
        let (name, ticket) = (page.file_name(), self.tickets);
        self.oldest_first.push(Entry {
            page,
            name: name.clone(),
            size,
            ticket,
            held,
        });
        (name, ticket)
    }

    fn take(&mut self, gone: impl Fn(&Entry) -> bool) -> Vec<String> {
        let taken = self.oldest_first.extract_if(.., |e| gone(e));
        taken.map(|e| e.name).collect()
    }

    fn trim(&mut self) -> Vec<String> {
        let (mut count, mut total) = (0, 0);
        let kept = self.oldest_first.iter().rev().take_while(|e| {
            count += 1;
            total += e.size;
            count <= self.limits.count && total <= self.limits.total
        });
        let over = self.oldest_first.len() - kept.count();
        self.oldest_first.drain(..over).map(|e| e.name).collect()
    }

    fn ticketed(&mut self, ticket: u64) -> Option<&mut Entry> {
        self.oldest_first.iter_mut().find(|e| e.ticket == ticket)
    }

    pub(super) fn loaded(
        &mut self,
        name: String,
        ticket: u64,
        picture: Option<Arc<[u8]>>,
    ) -> Vec<String> {
        let Some(picture) = picture else {
            return self.written(name, ticket, false);
        };
        if let Some(entry) = self.ticketed(ticket) {
            entry.size = HEADER_LEN + picture.len();
            if matches!(entry.held, Held::Reading) {
                entry.held = Held::Ready(picture);
            }
        }
        self.trim()
    }

    pub(super) fn unwritten(&mut self, ticket: u64) -> Option<Arc<[u8]>> {
        match &self.ticketed(ticket)?.held {
            Held::Writing(picture) => Some(Arc::clone(picture)),
            Held::Reading | Held::Ready(_) | Held::Stored => None,
        }
    }

    pub(super) fn written(&mut self, name: String, ticket: u64, whole: bool) -> Vec<String> {
        if !whole {
            self.oldest_first.retain(|e| e.ticket != ticket);
            return vec![name];
        }
        if let Some(entry) = self.ticketed(ticket) {
            entry.held = Held::Stored;
        }
        Vec::new()
    }
}

pub struct TabSnapshots {
    index: Arc<Mutex<Index>>,
    jobs: Sender<Job>,
}

impl TabSnapshots {
    pub fn open(
        data: &DataDir,
        state: &BrowserState,
        visible: &[TabId],
        limits: SnapshotLimits,
    ) -> Result<Self, PersistError> {
        let (snapshots, worker) = Self::on(SnapshotFolder::of(data)?, state, visible, limits);
        std::thread::Builder::new()
            .name("ardia-tab-snapshots".into())
            .spawn(move || worker.run())?;
        Ok(snapshots)
    }

    pub(super) fn on<D: SnapshotDisk>(
        disk: D,
        state: &BrowserState,
        visible: &[TabId],
        limits: SnapshotLimits,
    ) -> (Self, Worker<D>) {
        let (sender, jobs) = channel();
        let mut index = Index {
            oldest_first: Vec::new(),
            limits,
            tickets: 0,
        };
        let shown = visible.iter().filter_map(|id| state.tab(id.as_str()));
        for tab in shown
            .filter(|tab| may_snapshot(state, tab, PageTrust::Ordinary))
            .take(limits.count)
        {
            let (name, ticket) = index.add(SnapshotPage::of(tab), 0, Held::Reading);
            let _ = sender.send(Job::Load(name, ticket));
        }
        let names = index.oldest_first.iter().map(|e| e.name.clone());
        let _ = sender.send(Job::Sweep(names.collect()));
        let index = Arc::new(Mutex::new(index));
        let worker = Worker {
            disk,
            index: Arc::clone(&index),
            jobs,
            stuck: Vec::new(),
        };
        let jobs = sender;
        (TabSnapshots { index, jobs }, worker)
    }

    pub fn cached(&self, tab: &Tab) -> Option<Arc<[u8]>> {
        let mut index = self.index.lock();
        let mut entries = index.oldest_first.iter();
        let at = entries.position(|e| e.page.is_shown_by(tab))?;
        let Held::Ready(picture) = &index.oldest_first[at].held else {
            return None;
        };
        let picture = Arc::clone(picture);
        index.oldest_first[at..].rotate_left(1);
        Some(picture)
    }

    pub fn live(&self, tab: &TabId) {
        let mut index = self.index.lock();
        index.oldest_first.sort_by_key(|e| e.page.tab == *tab);
        for entry in &mut index.oldest_first {
            if entry.page.tab == *tab && matches!(entry.held, Held::Reading | Held::Ready(_)) {
                entry.held = Held::Stored;
            }
        }
    }

    pub fn store(
        &self,
        state: &BrowserState,
        page: SnapshotPage,
        trust: PageTrust,
        picture: Arc<[u8]>,
    ) -> bool {
        let mut index = self.index.lock();
        let size = HEADER_LEN + picture.len();
        let allowed = page.may_be_kept(state, trust)
            && !picture.is_empty()
            && size <= index.limits.each.min(index.limits.total);
        let mut gone = index.take(|e| e.page == page || (allowed && e.page.tab == page.tab));
        let write = allowed.then(|| index.add(page, size, Held::Writing(picture)));
        gone.extend(index.trim());
        self.remove(gone);
        if let Some((name, ticket)) = write {
            let _ = self.jobs.send(Job::Write(name, ticket));
        }
        allowed
    }

    pub fn retain_open(&self, state: &BrowserState) {
        self.purge(|page| !page.may_be_kept(state, PageTrust::Ordinary));
    }

    pub fn forget_pages(&self, profile: &ProfileId, urls: &[String]) {
        self.purge(|page| {
            let same = |url: &String| document_key(url) == document_key(&page.url);
            page.profile == *profile && urls.iter().any(same)
        });
    }

    pub fn forget_profile(&self, profile: &ProfileId) {
        self.purge(|page| page.profile == *profile);
    }

    pub fn flush(&self, wait: Duration) -> bool {
        let (done, settled) = channel();
        self.jobs.send(Job::Settle(done)).is_ok() && settled.recv_timeout(wait).is_ok()
    }

    fn purge(&self, gone: impl Fn(&SnapshotPage) -> bool) {
        let mut index = self.index.lock();
        self.remove(index.take(|e| gone(&e.page)));
    }

    fn remove(&self, names: Vec<String>) {
        for name in names {
            let _ = self.jobs.send(Job::Remove(name));
        }
    }
}
