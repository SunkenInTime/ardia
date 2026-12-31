use serde_json::json;
use state::sync_engine::scope::{LogFile, Op, ScopeOptions, ScopeState, log_payload};
use state::sync_engine::{Clock, Transport, format_hlc, pull};

use super::*;
use crate::sync_folder::{FolderPatience, SyncFolder};

const SCOPE: &str = "app";
const NOW: i64 = 1_790_000_000_000;
const PART: u64 = 10 * 1024;

fn now() -> i64 {
    NOW
}

struct Synced {
    dir: tempfile::TempDir,
    keys: Arc<SyncKeys>,
}

impl Synced {
    fn new() -> Synced {
        let synced = Synced {
            dir: tempfile::tempdir().unwrap(),
            keys: Arc::new(SyncKeys::new(&[7u8; 32])),
        };
        synced.vault().create_chain().unwrap();
        synced
    }

    fn vault(&self) -> Vault {
        Vault::new(self.dir.path(), self.keys.clone(), Arc::new(PlainFolders))
    }

    fn add(&self, seq: u64) -> PathBuf {
        let log = LogFile {
            v: 1,
            kind: "log".into(),
            device: "A".into(),
            seq,
            at: NOW,
            ops: vec![Op {
                k: format!("kv:{seq}"),
                h: format_hlc(NOW - 1_000 + seq as i64, 0, "A"),
                v: json!("x".repeat(1_000)),
            }],
        };
        let id = self.vault().write(SCOPE, &log_payload(&log)).unwrap();
        let scope = self.vault().chain_path().join(self.keys.scope_tag(SCOPE));
        scope.join(vault::file_name(&id))
    }
}

fn pulled(vault: Vault) -> (ScopeState, Vec<String>) {
    let folder = SyncFolder::new(vault, &FolderPatience::new(Arc::default()));
    let mut state = ScopeState::default();
    let mut clock = Clock::with_now("ME", None, now);
    let options = ScopeOptions::default();
    let changed = pull(&mut state, &folder, SCOPE, &mut clock, NOW, &options).unwrap();
    (state, changed.into_iter().collect())
}

#[test]
fn a_real_folder_read_in_parts_gives_the_same_state() {
    let synced = Synced::new();
    for seq in 1..=60 {
        synced.add(seq);
    }
    let bad = synced.add(61);
    let mut bytes = std::fs::read(&bad).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&bad, bytes).unwrap();

    let (whole, changed) = pulled(synced.vault());
    let (split, changed_in_parts) = pulled(synced.vault().with_part_bytes(PART));
    assert_eq!(whole.records.len(), 60);
    assert_eq!(whole.damaged.len(), 1);
    assert_eq!(split, whole);
    assert_eq!(split.files, whole.files);
    assert_eq!(split.damaged, whole.damaged);
    assert_eq!((split.pending, changed_in_parts), (0, changed));
}

#[cfg(unix)]
struct TakesTheChainAway {
    chain: PathBuf,
    asked: std::sync::atomic::AtomicUsize,
    at: usize,
}

#[cfg(unix)]
impl Ubiquity for TakesTheChainAway {
    fn downloading(&self, _: &Path) -> bool {
        let nth = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if nth == self.at {
            std::fs::rename(&self.chain, self.chain.with_extension("aside")).unwrap();
        }
        false
    }
    fn start_download(&self, _: &Path) {}
}

#[cfg(unix)]
#[test]
fn nothing_stays_merged_from_a_chain_that_vanishes_during_the_second_read() {
    const FILES: usize = 20;
    let synced = Synced::new();
    for seq in 1..=FILES as u64 {
        synced.add(seq);
    }
    let cloud = Arc::new(TakesTheChainAway {
        chain: synced.vault().chain_path(),
        asked: Default::default(),
        at: 2 * FILES - 1,
    });
    let vault = Vault::new(synced.dir.path(), synced.keys.clone(), cloud.clone());
    let vault = vault.with_part_bytes(1);
    let folder = SyncFolder::new(vault, &FolderPatience::new(Arc::default()));
    let mut state = ScopeState::default();
    let mut clock = Clock::with_now("ME", None, now);
    let options = ScopeOptions::default();
    let pulled = pull(&mut state, &folder, SCOPE, &mut clock, NOW, &options);
    assert_eq!(pulled, Err(TransportError::ChainMissing));
    assert_eq!(
        cloud.asked.load(std::sync::atomic::Ordering::SeqCst),
        2 * FILES
    );
    assert!(state.records.is_empty() && state.files.is_empty() && state.vv.is_empty());
}

#[test]
fn only_more_than_one_part_is_looked_through_first() {
    let synced = Synced::new();
    let bytes: u64 = (1..=20)
        .map(|seq| std::fs::metadata(synced.add(seq)).unwrap().len())
        .sum();
    for (most, outlined) in [(bytes, 0), (bytes - 1, 20)] {
        let vault = synced.vault().with_part_bytes(most);
        let overview = vault.overview(SCOPE, &[]).unwrap();
        assert_eq!(overview.too_much_at_once.len(), outlined);
        assert_eq!(overview.listing.files.len(), 20 - outlined);
        assert_eq!(overview.listing.present.len(), 20);
    }
    let whole = synced.vault().with_part_bytes(1).read(SCOPE, &[]).unwrap();
    assert_eq!(whole.files.len(), 20, "recovery still sees every file");
}

struct TakesFilesBack(std::sync::atomic::AtomicUsize);

impl Ubiquity for TakesFilesBack {
    fn downloading(&self, _: &Path) -> bool {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 20
    }
    fn start_download(&self, _: &Path) {}
}

#[test]
fn no_profile_is_paired_while_files_the_cloud_took_back_are_missing() {
    let synced = Synced::new();
    for seq in 1..=20 {
        synced.add(seq);
    }
    let cloud = Arc::new(TakesFilesBack(Default::default()));
    let vault = Vault::new(synced.dir.path(), synced.keys.clone(), cloud);
    let folder = SyncFolder::new(
        vault.with_part_bytes(PART),
        &FolderPatience::new(Arc::default()),
    );
    let mut state = ScopeState::default();
    let mut clock = Clock::with_now("ME", None, now);
    let options = ScopeOptions::default();
    let doc = state::sync::SyncDoc::default();
    let clocks = state::sync_engine::clocks::Clocks {
        wall: NOW,
        passed: 0,
    };
    let ready = |state: &ScopeState| crate::links::ready_to_pair(&doc, state, clocks);
    assert!(ready(&state));
    let mut pulls = |state: &mut ScopeState| pull(state, &folder, SCOPE, &mut clock, NOW, &options);
    assert_eq!(pulls(&mut state), Err(TransportError::Cancelled));
    assert!(!ready(&state) && state.records.is_empty());
    assert!(pulls(&mut state).unwrap().is_empty());
    assert!(!ready(&state) && state.pending == 20);
}

struct TimesOut {
    asked: std::sync::atomic::AtomicUsize,
    from: usize,
    times: usize,
    id: parking_lot::Mutex<Option<String>>,
}

impl TimesOut {
    fn stop(&self) {
        if let Some(id) = self.id.lock().take() {
            TIMED_OUT_READS.lock().remove(&id);
        }
    }
}

impl Ubiquity for TimesOut {
    fn downloading(&self, path: &Path) -> bool {
        let nth = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.stop();
        if (self.from..self.from + self.times).contains(&nth) {
            let id = path.file_stem().unwrap().to_string_lossy().into_owned();
            TIMED_OUT_READS.lock().insert(id.clone());
            *self.id.lock() = Some(id);
        }
        false
    }
    fn start_download(&self, _: &Path) {}
}

#[test]
fn one_read_that_times_out_does_not_start_a_large_backlog_over() {
    const FILES: usize = 12;
    let synced = Synced::new();
    for seq in 1..=FILES as u64 {
        synced.add(seq);
    }
    let whole = pulled(synced.vault()).0;
    for from in FILES..2 * FILES {
        for times in 1..=2 {
            let cloud = Arc::new(TimesOut {
                asked: Default::default(),
                from,
                times,
                id: Default::default(),
            });
            let vault = Vault::new(synced.dir.path(), synced.keys.clone(), cloud.clone());
            let folder = SyncFolder::new(
                vault.with_part_bytes(3 * 1024),
                &FolderPatience::new(Arc::default()),
            );
            let mut state = ScopeState::default();
            let mut clock = Clock::with_now("ME", None, now);
            let options = ScopeOptions::default();
            let pulled = pull(&mut state, &folder, SCOPE, &mut clock, NOW, &options);
            cloud.stop();
            let case = format!("{times} from read {from}");
            if times == 1 {
                assert!(pulled.is_ok(), "{case}: {pulled:?}");
                assert_eq!(state, whole, "{case}");
            } else {
                assert_eq!(pulled, Err(TransportError::Cancelled), "{case}");
                assert!(state.records.is_empty(), "{case}");
            }
        }
    }
}
