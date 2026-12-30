use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use parking_lot::{Mutex, MutexGuard};
use state::air_traffic::LinkSource;

use super::AppCoordinator;
use crate::links::Batch;

pub(super) struct PendingUrl {
    pub url: String,
    pub batch: Batch,
    pub source: Arc<LinkSource>,
}

impl AppCoordinator {
    pub fn queue_urls(&self, urls: impl IntoIterator<Item = String>) {
        self.queue_urls_from(urls.into_iter().collect(), LinkSource::default());
    }

    pub(crate) fn queue_urls_from(&self, urls: Vec<String>, source: LinkSource) {
        self.queue_batch(self.new_link_batch(), urls, source);
    }

    pub(crate) fn queue_record(&self, record: crate::instance::QueuedRecord) {
        let id = self.new_link_batch();
        self.queued_records.add(id, record.file, record.urls.len());
        self.queue_batch(id, record.urls, LinkSource::default());
    }

    fn queue_batch(&self, id: u64, urls: Vec<String>, source: LinkSource) {
        let source = Arc::new(source);
        let len = urls.len();
        self.pending_urls
            .lock()
            .extend(urls.into_iter().enumerate().map(|(index, url)| {
                crate::counted::Counted::new(PendingUrl {
                    url,
                    batch: Batch { index, len, id },
                    source: source.clone(),
                })
            }));
        self.wake();
    }

    pub(crate) fn new_link_batch(&self) -> u64 {
        self.next_link_batch.fetch_add(1, Ordering::Relaxed)
    }
}

struct Opening {
    file: PathBuf,
    links: usize,
    holds: usize,
}

#[derive(Default)]
pub(crate) struct QueuedRecords {
    delivery: Mutex<()>,
    opening: Mutex<HashMap<u64, Opening>>,
}

impl QueuedRecords {
    pub(crate) fn one_delivery(&self) -> MutexGuard<'_, ()> {
        self.delivery.lock()
    }

    pub(crate) fn is_opening(&self, file: &Path) -> bool {
        self.opening
            .lock()
            .values()
            .any(|record| record.file == file)
    }

    pub(super) fn add(&self, batch: u64, file: PathBuf, links: usize) {
        let holds = 0;
        self.opening
            .lock()
            .insert(batch, Opening { file, links, holds });
    }

    pub(super) fn link_settled(&self, batch: u64) {
        self.update(batch, |record| {
            record.links = record.links.saturating_sub(1)
        });
    }

    pub(super) fn hold(&self, batch: u64) {
        self.update(batch, |record| record.holds += 1);
    }

    pub(super) fn release(&self, batch: u64) {
        self.update(batch, |record| {
            record.holds = record.holds.saturating_sub(1)
        });
    }

    fn update(&self, batch: u64, change: impl FnOnce(&mut Opening)) {
        let mut opening = self.opening.lock();
        let Some(record) = opening.get_mut(&batch) else {
            return;
        };
        change(record);
        if record.links > 0 || record.holds > 0 {
            return;
        }
        if crate::instance::finish_queued(&record.file) {
            opening.remove(&batch);
        } else {
            log::warn!("a launch queue record whose links are open couldn't be removed");
        }
    }
}

#[cfg(test)]
mod tests;
