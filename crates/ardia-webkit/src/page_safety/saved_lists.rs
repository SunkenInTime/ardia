use std::io::Write as _;
use std::path::Path;
use std::time::SystemTime;

use super::*;

const MOST_KEPT_AFTER_A_FAILURE: usize = 64 * 1024 * 1024;

pub(super) type SavedList = (String, Arc<[u8]>);

pub(super) struct HistorySave {
    pub(super) file: PathBuf,
    pub(super) folder: PathBuf,
    pub(super) body: serde_json::Value,
    pub(super) state: Arc<[u8]>,
    pub(super) ticket: u64,
    pub(super) generation: u64,
    pub(super) epoch: Option<Option<String>>,
    pub(super) saved: SystemTime,
}

struct Kept {
    ticket: u64,
    generation: u64,
    saved: SystemTime,
    failed: bool,
    list: SavedList,
}

#[derive(Default)]
pub(super) struct Unwritten(HashMap<PathBuf, Kept>);

impl Unwritten {
    fn keep(
        &mut self,
        file: &Path,
        (ticket, generation): (u64, u64),
        saved: SystemTime,
        list: SavedList,
    ) {
        if self.0.get(file).is_some_and(|kept| kept.ticket > ticket) {
            return;
        }
        let kept = Kept {
            ticket,
            generation,
            saved,
            failed: false,
            list,
        };
        self.0.insert(file.to_path_buf(), kept);
    }

    fn settle(&mut self, file: &Path, ticket: u64, written: bool) -> bool {
        let Some(kept) = self.0.get_mut(file).filter(|kept| kept.ticket == ticket) else {
            return false;
        };
        if written {
            self.0.remove(file);
            return false;
        }
        kept.failed = true;
        let mut dropped = false;
        while self.failed_bytes() > MOST_KEPT_AFTER_A_FAILURE {
            let failed = self.0.iter().filter(|(_, kept)| kept.failed);
            let Some(oldest) = failed.min_by_key(|(_, kept)| kept.ticket) else {
                break;
            };
            let oldest = oldest.0.clone();
            self.0.remove(&oldest);
            dropped = true;
        }
        dropped
    }

    fn failed_bytes(&self) -> usize {
        let failed = self.0.values().filter(|kept| kept.failed);
        failed.map(|kept| kept.list.1.len()).sum()
    }

    fn again(&self, file: &Path) -> Option<HistorySave> {
        let kept = self.0.get(file).filter(|kept| kept.failed)?;
        Some(HistorySave {
            file: file.to_path_buf(),
            folder: file.parent()?.to_path_buf(),
            body: serde_json::json!({ "version": 1, "url": kept.list.0 }),
            state: kept.list.1.clone(),
            ticket: kept.ticket,
            generation: kept.generation,
            epoch: None,
            saved: kept.saved,
        })
    }

    pub(super) fn clear(&mut self, folder: &Path, since: Option<SystemTime>, generation: u64) {
        self.0.retain(|file, kept| {
            if !file.starts_with(folder) {
                return true;
            }
            kept.generation = generation;
            since.is_some_and(|since| kept.saved < since)
        });
    }

    fn list(&self, file: &Path, generation: u64) -> Option<SavedList> {
        let kept = self.0.get(file)?;
        (kept.generation == generation).then(|| kept.list.clone())
    }
}

pub(super) fn queue_save(save: HistorySave) {
    if let (Some(url), Ok(mut writes)) = (save.body["url"].as_str(), history_writes().lock()) {
        let list = (url.to_owned(), save.state.clone());
        let unwritten = &mut writes.unwritten;
        unwritten.keep(&save.file, (save.ticket, save.generation), save.saved, list);
    }
    queue_history(HistoryJob::Write(save));
}

pub(super) fn again(file: &Path) -> Option<HistorySave> {
    let writes = history_writes().lock().ok()?;
    writes.unwritten.again(file)
}

impl HistoryQueue {
    pub(super) fn next_that_waits(&self) -> Option<HistorySave> {
        loop {
            let file = self.backlog().waiting.pop_front()?;
            if let Some(save) = again(&file) {
                return Some(save);
            }
        }
    }

    pub(super) fn write_all_that_wait(&self) {
        let waiting = self.backlog().waiting.len();
        for _ in 0..waiting {
            let Some(save) = self.next_that_waits() else {
                return;
            };
            self.record(run_history_job(HistoryJob::Write(save)));
        }
    }
}

pub(super) fn write_and_settle(save: HistorySave) -> HistoryOutcome {
    let (file, ticket, generation) = (save.file.clone(), save.ticket, save.generation);
    let result = write_history(save);
    if let Err(problem) = &result {
        log::warn!("[webkit] a tab history snapshot couldn't be written: {problem}");
    }
    let written = matches!(result, Ok(true));
    let (mut waits, mut lost) = (false, result.is_err());
    if let Ok(mut writes) = history_writes().lock() {
        let dropped = writes.unwritten.settle(&file, ticket, written);
        let kept = writes.unwritten.0.get(&file);
        lost = dropped || (result.is_err() && kept.is_none());
        waits = kept.is_some_and(|kept| {
            kept.ticket == ticket && (result.is_err() || kept.generation != generation)
        });
    }
    HistoryOutcome::Snapshot {
        file,
        written,
        waits,
        lost,
    }
}

pub(super) fn write_dated(path: &Path, data: &[u8], saved: SystemTime) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    if let Err(problem) = file.write_all(data) {
        let _ = std::fs::remove_file(path);
        return Err(problem);
    }
    if let Err(problem) = file.set_modified(saved) {
        log::warn!("[webkit] a tab history file has the time it was written: {problem}");
    }
    Ok(())
}

pub(super) fn history_marker(folder: &Path, kind: &str) -> PathBuf {
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    folder.with_file_name(format!("{name}.{kind}"))
}

pub(super) fn history_generation(folder: &Path) -> u64 {
    history_writes()
        .lock()
        .map(|w| w.generations.get(folder).copied().unwrap_or(0))
        .unwrap_or(0)
}

pub(super) fn restorable_snapshot(folder: &Path, saved: &serde_json::Value) -> bool {
    let epoch = std::fs::read_to_string(history_marker(folder, "cleared")).ok();
    saved.get("version").and_then(serde_json::Value::as_i64) == Some(1)
        && epoch.is_none_or(|e| {
            saved.get("epoch").and_then(serde_json::Value::as_str) == Some(e.as_str())
        })
}

fn saved_in_a_cleared_range(folder: &Path, saved: std::time::SystemTime) -> bool {
    history_writes().lock().map_or(true, |writes| {
        writes.cleared_ranges.get(folder).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|(from, cleared_at)| saved >= *from && saved < *cleared_at)
        })
    })
}

#[cfg(test)]
thread_local! {
    pub(super) static SAVED_HISTORY_LOOKUPS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn saved_history(folder: &Path, tab: &TabId) -> Option<SavedList> {
    #[cfg(test)]
    SAVED_HISTORY_LOOKUPS.set(SAVED_HISTORY_LOOKUPS.get() + 1);
    if history_marker(folder, "forgotten").exists() {
        return None;
    }
    let file = folder.join(text::hex_upper(tab.as_str()));
    let generation = history_generation(folder);
    let unwritten = history_writes()
        .lock()
        .ok()
        .and_then(|writes| writes.unwritten.list(&file, generation));
    if unwritten.is_some() {
        return unwritten;
    }
    let opened_file::Opened::File(handle, info) =
        opened_file::open(&file, opened_file::Links::Follow)
    else {
        return None;
    };
    if !info.is_file()
        || info
            .modified()
            .is_ok_and(|saved| saved_in_a_cleared_range(folder, saved))
    {
        return None;
    }
    let data = opened_file::read_limited(handle, 32 * 1024 * 1024)?;
    let saved = serde_json::from_slice::<serde_json::Value>(&data).ok()?;
    if !restorable_snapshot(folder, &saved) {
        return None;
    }
    let url = saved.get("url").and_then(serde_json::Value::as_str)?;
    let state = saved.get("state").and_then(serde_json::Value::as_str)?;
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(state)
        .ok()?;
    Some((url.to_owned(), bytes.into()))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;

    fn list(name: u64) -> SavedList {
        (format!("https://{name}.example/"), [name as u8; 3].into())
    }

    fn at(moment: u32) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(moment.into())
    }

    #[test]
    fn a_waking_tab_gets_its_newest_list_in_every_order_of_saves_writes_failures_and_clears() {
        const STEPS: [&str; 6] = [
            "save",
            "write",
            "write fails",
            "retry",
            "clear",
            "clear recent",
        ];
        const LENGTH: u32 = 8;
        let file = Path::new("/tabs/p1/TAB");
        for order in 0..STEPS.len().pow(LENGTH) {
            let mut unwritten = Unwritten::default();
            let mut queued: VecDeque<((u64, u32), u64)> = VecDeque::new();
            let mut memory: Option<(u64, u32)> = None;
            let (mut disk, mut newest) = (memory, memory);
            let (mut ticket, mut generation) = (0, 0);
            let mut left = order;
            for now in 0..LENGTH {
                let step = STEPS[left % STEPS.len()];
                left /= STEPS.len();
                match step {
                    "save" => {
                        ticket += 1;
                        unwritten.keep(file, (ticket, generation), at(now), list(ticket));
                        queued.push_back(((ticket, now), generation));
                        memory = Some((ticket, now));
                        newest = memory;
                    }
                    "clear" | "clear recent" => {
                        generation += 1;
                        let since = if step == "clear" {
                            0
                        } else {
                            now.saturating_sub(2)
                        };
                        let cutoff = (step == "clear recent").then(|| at(since));
                        unwritten.clear(Path::new("/tabs/p1"), cutoff, generation);
                        for kept in [&mut memory, &mut disk, &mut newest] {
                            *kept = kept.filter(|(_, saved)| *saved < since);
                        }
                    }
                    "retry" => {
                        let Some(retried) = unwritten.again(file) else {
                            continue;
                        };
                        assert_eq!(retried.generation, generation, "order {order}");
                        assert_eq!(
                            Some((retried.ticket, retried.saved)),
                            memory.map(|(newest, saved)| (newest, at(saved))),
                            "order {order}"
                        );
                        (disk, memory) = (memory, None);
                        unwritten.settle(file, retried.ticket, true);
                    }
                    _ => {
                        let Some(((saved, at_save), from)) = queued.pop_front() else {
                            continue;
                        };
                        let written = step == "write" && from == generation;
                        if written {
                            disk = Some((saved, at_save));
                            memory = memory.filter(|(newest, _)| *newest != saved);
                        }
                        unwritten.settle(file, saved, written);
                    }
                }
                let woken = unwritten.list(file, generation);
                let wanted = memory.map(|(newest, _)| list(newest));
                assert_eq!(woken, wanted, "order {order}, after {step}");
                let restored = woken.or_else(|| disk.map(|(on_disk, _)| list(on_disk)));
                if let Some((newest, _)) = newest {
                    assert_eq!(restored, Some(list(newest)), "order {order}, after {step}");
                }
            }
        }
    }

    #[test]
    fn a_written_list_leaves_memory_and_failed_ones_are_bounded() {
        let mut unwritten = Unwritten::default();
        let file = |name: u64| PathBuf::from(format!("/tabs/p1/{name}"));
        unwritten.keep(&file(0), (1, 0), at(0), list(1));
        unwritten.settle(&file(0), 1, true);
        assert!(unwritten.0.is_empty());
        let big = MOST_KEPT_AFTER_A_FAILURE / 2;
        let dropped = [1, 2, 3].map(|name| {
            let state = (String::new(), vec![0; big].into());
            unwritten.keep(&file(name), (name, 0), at(0), state);
            unwritten.settle(&file(name), name, false)
        });
        assert_eq!(dropped, [false, false, true], "a lost list is reported");
        let kept = |name| unwritten.list(&file(name), 0).is_some();
        assert_eq!([kept(1), kept(2), kept(3)], [false, true, true]);
    }

    #[test]
    fn a_list_dropped_from_memory_leaves_the_tab_its_older_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pDROPPED");
        std::fs::create_dir(&folder).unwrap();
        let tab = TabId::new("dropped");
        let file = folder.join(text::hex_upper(tab.as_str()));
        let older = br#"{"version":1,"url":"https://1.example/","state":"AQEB"}"#;
        write_dated(&file, older, at(1)).unwrap();
        let unwritten = |change: &dyn Fn(&mut Unwritten)| {
            change(&mut history_writes().lock().unwrap().unwritten);
        };
        unwritten(&|lists| lists.keep(&file, (2, 0), at(2), list(2)));
        assert_eq!(saved_history(&folder, &tab), Some(list(2)));
        unwritten(&|lists| drop(lists.0.remove(&file)));
        let left = saved_history(&folder, &tab);
        assert_eq!(left, Some(list(1)), "an older list is better than none");
    }
}
