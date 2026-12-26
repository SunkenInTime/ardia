use super::{Download, DownloadList, download_profile_folder, is_engine_download_id};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClearedRange {
    folder: String,
    since: f64,
    until: f64,
    taken: Vec<(String, String)>,
}

impl ClearedRange {
    fn open(&self) -> bool {
        self.until == f64::INFINITY
    }

    fn covers(&self, download: &Download) -> bool {
        let everything = self.since == f64::NEG_INFINITY && self.until == f64::INFINITY;
        !download.is_private()
            && download_profile_folder(download) == self.folder
            && super::finite_start(download).map_or(everything, |start| {
                (self.since..=self.until).contains(&start)
            })
    }
}

impl Download {
    pub fn address_cleared(&self) -> bool {
        self.url.is_empty()
    }

    pub fn keep_address_cleared(&mut self, shown: Option<&Download>) {
        if shown.is_some_and(Download::address_cleared) {
            self.url.clear();
        }
    }
}

impl DownloadList {
    pub fn begin_clearing_addresses(&mut self, folder: String, since: Option<f64>) -> usize {
        let mut range = ClearedRange {
            folder,
            since: since.unwrap_or(f64::NEG_INFINITY),
            until: f64::INFINITY,
            taken: Vec::new(),
        };
        let mut count = 0;
        for row in &mut self.items {
            if row.address_cleared() || !range.covers(row) {
                continue;
            }
            let url = std::mem::take(&mut Arc::make_mut(row).url);
            range.taken.push((row.id.to_string(), url));
            count += 1;
            if is_engine_download_id(row.id.as_str()) {
                self.engine_removals
                    .insert(row.id.to_string(), row.profile.clone().unwrap_or_default());
            }
        }
        self.cleared_ranges.push(range);
        count
    }

    pub fn end_clearing_addresses(&mut self, folder: &str, since: Option<f64>, until: f64) {
        let Some(mut ended) = self.take_open_range(folder, since) else {
            return;
        };
        let since = ended.since;
        ended.until = until;
        ended.taken.clear();
        self.cleared_ranges
            .retain(|r| r.folder != folder || r.since < since || r.until > until);
        self.cleared_ranges.push(ended);
    }

    fn take_open_range(&mut self, folder: &str, since: Option<f64>) -> Option<ClearedRange> {
        let since = since.unwrap_or(f64::NEG_INFINITY);
        let asked = |r: &ClearedRange| r.open() && r.folder == folder && r.since == since;
        let at = self.cleared_ranges.iter().position(asked)?;
        Some(self.cleared_ranges.remove(at))
    }

    pub fn give_addresses_back(&mut self, folder: &str, since: Option<f64>) -> usize {
        let Some(failed) = self.take_open_range(folder, since) else {
            return 0;
        };
        let mut count = 0;
        for (id, url) in failed.taken {
            let engine_forgot =
                is_engine_download_id(&id) && !self.engine_removals.contains_key(&id);
            let Some(row) = self.items.iter_mut().find(|row| row.id.as_str() == id) else {
                continue;
            };
            if engine_forgot || !row.address_cleared() {
                continue;
            }
            let mut covering = self.cleared_ranges.iter_mut().filter(|r| r.covers(row));
            if let Some(first) = covering.next() {
                if let Some(open) = std::iter::once(first).chain(covering).find(|r| r.open()) {
                    open.taken.push((id, url));
                }
                continue;
            }
            Arc::make_mut(row).url = url;
            self.engine_removals.remove(&id);
            count += 1;
        }
        count
    }

    pub(crate) fn holds_addresses_of(&self, ids: &[String]) -> bool {
        let mut taken = self.cleared_ranges.iter().flat_map(|range| &range.taken);
        taken.any(|(id, _)| ids.contains(id))
    }

    pub(crate) fn settle_addresses(&mut self, ids: &[String]) {
        for range in &mut self.cleared_ranges {
            range.taken.retain(|(id, _)| !ids.contains(id));
        }
    }

    pub(crate) fn clear_late_address(&mut self, download: &mut Download) {
        if download.address_cleared() {
            return;
        }
        let covers = |range: &&mut ClearedRange| range.covers(download);
        let mut covering = self.cleared_ranges.iter_mut().filter(covers).peekable();
        if covering.peek().is_none() {
            return;
        }
        let open = covering.find(|range| range.open());
        let url = std::mem::take(&mut download.url);
        if let Some(open) = open {
            open.taken.push((download.id.to_string(), url));
        }
        if is_engine_download_id(download.id.as_str()) {
            self.engine_removals.insert(
                download.id.to_string(),
                download.profile.clone().unwrap_or_default(),
            );
        }
    }
}
