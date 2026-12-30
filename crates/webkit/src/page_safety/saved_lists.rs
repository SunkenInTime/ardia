use std::io::Write as _;
use std::path::Path;
use std::time::SystemTime;

use super::*;

pub(super) const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
const MOST_KEPT_AFTER_A_FAILURE: usize = 64 * 1024 * 1024;

pub(super) type SavedList = (String, Arc<[u8]>);

#[derive(Clone)]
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

impl HistorySave {
    pub(super) fn fits(&self) -> bool {
        let Some(encoded) = base64::encoded_len(self.state.len(), true) else {
            return false;
        };
        let mut metadata = self.body.clone();
        metadata["state"] = serde_json::Value::String(String::new());
        match &self.epoch {
            Some(None) => {}
            Some(Some(epoch)) => metadata["epoch"] = epoch.clone().into(),
            None => metadata["epoch"] = uuid::Uuid::nil().to_string().into(),
        }
        serde_json::to_vec(&metadata)
            .is_ok_and(|header| encoded <= MAX_FILE_BYTES.saturating_sub(header.len()))
    }
}

struct Kept {
    ticket: u64,
    generation: u64,
    saved: SystemTime,
    failed: bool,
    reserved: bool,
    list: Option<SavedList>,
}

#[derive(Default)]
pub(super) struct Unwritten(HashMap<PathBuf, Kept>);

impl Unwritten {
    fn available(&self, file: &Path) -> usize {
        let used: usize = self
            .0
            .iter()
            .filter(|(path, kept)| *path != file && kept.reserved)
            .filter_map(|(_, kept)| kept.list.as_ref())
            .map(|list| list.1.len())
            .sum();
        MOST_KEPT_AFTER_A_FAILURE - used
    }

    fn reserve(&mut self, file: &Path, bytes: usize) -> bool {
        let Some(mut spare) = self.available(file).checked_sub(bytes) else {
            return false;
        };
        for (path, kept) in &mut self.0 {
            if path != file
                && kept.failed
                && !kept.reserved
                && let Some((_, state)) = &kept.list
            {
                if state.len() > spare {
                    kept.list = None;
                } else {
                    spare -= state.len();
                }
            }
        }
        true
    }

    fn keep(
        &mut self,
        file: &Path,
        (ticket, generation): (u64, u64),
        saved: SystemTime,
        list: SavedList,
    ) -> bool {
        if self.0.get(file).is_some_and(|kept| kept.ticket > ticket) {
            return false;
        }
        let reserved = self.reserve(file, list.1.len());
        let kept = Kept {
            ticket,
            generation,
            saved,
            failed: false,
            reserved,
            list: Some(list),
        };
        self.0.insert(file.to_path_buf(), kept);
        reserved
    }

    fn settle(&mut self, file: &Path, ticket: u64, written: bool, oversized: bool) -> bool {
        let Some(kept) = self.0.get(file).filter(|kept| kept.ticket == ticket) else {
            return false;
        };
        if written {
            self.0.remove(file);
            return false;
        }
        let bytes = kept.list.as_ref().map(|list| list.1.len());
        let room = kept.reserved || bytes.is_some_and(|size| self.reserve(file, size));
        if let Some(kept) = self.0.get_mut(file) {
            kept.failed = true;
            kept.reserved = room && !oversized;
            if !room {
                kept.list = None;
            }
        }
        !room || oversized
    }

    fn again(&self, file: &Path) -> Option<HistorySave> {
        let kept = self
            .0
            .get(file)
            .filter(|kept| kept.failed && kept.reserved)?;
        let list = kept.list.as_ref()?;
        Some(HistorySave {
            file: file.to_path_buf(),
            folder: file.parent()?.to_path_buf(),
            body: serde_json::json!({ "version": 1, "url": list.0 }),
            state: list.1.clone(),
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
        (kept.generation == generation)
            .then(|| kept.list.clone())
            .flatten()
    }
}

pub(super) fn refresh(save: HistorySave, list: SavedList) -> Option<SavedHistory> {
    let save = refreshed(save, list, &mut *history_writes().lock().ok()?)?;
    let history = SavedHistory {
        state: save.state.clone(),
        generation: save.generation,
    };
    queue_save(save);
    Some(history)
}

fn refreshed(
    mut save: HistorySave,
    (url, state): SavedList,
    writes: &mut HistoryWrites,
) -> Option<HistorySave> {
    if save.body["url"].as_str() != Some(url.as_str()) || state == save.state {
        return None;
    }
    save.state = state;
    if !save.fits() {
        return None;
    }
    if writes
        .generations
        .get(&save.folder)
        .copied()
        .unwrap_or_default()
        != save.generation
        || writes
            .written
            .get(&save.file)
            .is_some_and(|&last| last > save.ticket)
        || writes
            .unwritten
            .0
            .get(&save.file)
            .is_some_and(|last| last.ticket > save.ticket)
    {
        return None;
    }
    writes.next_ticket += 1;
    save.ticket = writes.next_ticket;
    Some(save)
}

pub(super) fn queue_save(save: HistorySave) -> bool {
    let reserved = {
        let (Some(url), Ok(mut writes)) = (save.body["url"].as_str(), history_writes().lock())
        else {
            return false;
        };
        let list = (url.to_owned(), save.state.clone());
        let unwritten = &mut writes.unwritten;
        unwritten.keep(&save.file, (save.ticket, save.generation), save.saved, list)
    };
    queue_history(HistoryJob::Write(save));
    reserved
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
    let fits = save.fits();
    let result = write_history(save);
    if let Err(problem) = &result {
        log::warn!("[webkit] a tab history snapshot couldn't be written: {problem}");
    }
    let written = matches!(result, Ok(true));
    let (mut waits, mut lost) = (false, result.is_err());
    if let Ok(mut writes) = history_writes().lock() {
        let oversized = !fits
            && result
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::FileTooLarge);
        let dropped = writes.unwritten.settle(&file, ticket, written, oversized);
        let kept = writes.unwritten.0.get(&file);
        lost = dropped || (result.is_err() && kept.is_none());
        waits = !lost
            && kept.is_some_and(|kept| {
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
    {
        let writes = history_writes().lock().ok()?;
        if writes.unwritten.0.contains_key(&file) {
            return writes.unwritten.list(&file, generation);
        }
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
    let data = opened_file::read_limited(handle, MAX_FILE_BYTES as u64)?;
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
    fn a_hidden_form_only_replaces_its_own_snapshot_in_every_save_and_clear_state() {
        let folder = PathBuf::from("tabs");
        let file = folder.join("form");
        let save = HistorySave {
            file: file.clone(),
            folder: folder.clone(),
            body: serde_json::json!({ "version": 1, "url": "https://form.example/" }),
            state: Arc::from(&b"before"[..]),
            ticket: 2,
            generation: 0,
            epoch: None,
            saved: at(10),
        };
        for written in 0..=3 {
            for queued in 0..=3 {
                for flags in 0..8 {
                    let cleared = flags & 1 != 0;
                    let moved = flags & 2 != 0;
                    let changed = flags & 4 != 0;
                    let mut writes = HistoryWrites {
                        next_ticket: 3,
                        ..Default::default()
                    };
                    if written > 0 {
                        writes.written.insert(file.clone(), written);
                    }
                    if queued > 0 {
                        writes
                            .unwritten
                            .keep(&file, (queued, 0), at(10), list(queued));
                    }
                    if cleared {
                        writes.generations.insert(folder.clone(), 1);
                    }
                    let url = if moved {
                        "https://other.example/"
                    } else {
                        "https://form.example/"
                    };
                    let bytes = if changed {
                        Arc::from(&b"Hello more"[..])
                    } else {
                        save.state.clone()
                    };
                    let next = refreshed(save.clone(), (url.into(), bytes.clone()), &mut writes);
                    let allowed = written <= 2 && queued <= 2 && !cleared && !moved && changed;
                    assert_eq!(next.is_some(), allowed, "{written} {queued} {flags}");
                    if let Some(next) = next {
                        assert_eq!(next.ticket, 4);
                        assert_eq!(next.state, bytes);
                        assert_eq!(next.saved, save.saved);
                        assert_eq!(next.file, file);
                    }
                }
            }
        }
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
                        unwritten.settle(file, retried.ticket, true, false);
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
                        unwritten.settle(file, saved, written, false);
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
    fn an_oversized_capture_releases_its_reservation_but_shadows_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pHUGE");
        std::fs::create_dir(&folder).unwrap();
        let tab = TabId::new("huge");
        let file = folder.join(text::hex_upper(tab.as_str()));
        let older = br#"{"version":1,"url":"https://1.example/","state":"AQEB"}"#;
        write_dated(&file, older, at(1)).unwrap();
        let mut local = Unwritten::default();
        let newest = (list(1).0, [2; 3].into());
        local.keep(&file, (2, 0), at(2), newest.clone());
        assert!(local.settle(&file, 2, false, true));
        assert!(!local.0[&file].reserved);
        assert_eq!(local.list(&file, 0), Some(newest));
        assert!(local.again(&file).is_none());
        assert!(local.reserve(Path::new("/other/profile/tab"), MOST_KEPT_AFTER_A_FAILURE));
        let kept = local.0.remove(&file).unwrap();
        assert!(kept.list.is_none());
        history_writes()
            .lock()
            .unwrap()
            .unwritten
            .0
            .insert(file.clone(), kept);
        assert_eq!(saved_history(&folder, &tab), None);
        history_writes().lock().unwrap().unwritten.0.remove(&file);
    }

    #[test]
    fn a_written_list_leaves_memory_and_failed_ones_are_bounded() {
        let mut unwritten = Unwritten::default();
        let file = |name: u64| PathBuf::from(format!("/tabs/p1/{name}"));
        unwritten.keep(&file(0), (1, 0), at(0), list(1));
        unwritten.settle(&file(0), 1, true, false);
        assert!(unwritten.0.is_empty());
        let big = MOST_KEPT_AFTER_A_FAILURE / 2;
        let bytes: Arc<[u8]> = vec![0; big].into();
        let reserved = [1, 2, 3].map(|name| {
            let state = (String::new(), bytes.clone());
            unwritten.keep(&file(name), (name, 0), at(0), state)
        });
        assert_eq!(reserved, [true, true, false]);
        let dropped = [3, 1, 2].map(|name| unwritten.settle(&file(name), name, false, false));
        assert_eq!(dropped, [true, false, false]);
        let kept = |name| unwritten.list(&file(name), 0).is_some();
        assert_eq!([kept(1), kept(2), kept(3)], [true, true, false]);
    }

    #[test]
    fn an_unretained_write_never_uncovers_an_older_stack_at_the_same_url() {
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
        let latest = (list(1).0, [2; 3].into());
        unwritten(&|lists| {
            lists.keep(&file, (2, 0), at(2), latest.clone());
            lists.settle(&file, 2, false, false);
        });
        assert_eq!(saved_history(&folder, &tab), Some(latest));
        unwritten(&|lists| {
            assert!(!lists.keep(
                &file,
                (3, 0),
                at(3),
                (list(1).0, vec![0; MOST_KEPT_AFTER_A_FAILURE + 1].into())
            ));
            assert!(lists.settle(&file, 3, false, false));
        });
        assert_eq!(saved_history(&folder, &tab), None);
        unwritten(&|lists| drop(lists.0.remove(&file)));
    }
}
