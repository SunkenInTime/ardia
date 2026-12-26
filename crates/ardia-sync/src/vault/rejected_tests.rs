use std::collections::BTreeSet;
use std::sync::Arc;

use ardia_state::sync_engine::sync_core::{SyncKeys, vault as core_vault};
use ardia_state::sync_engine::{Listing, Transport};

use super::*;
use crate::sync_folder::{FolderPatience, SyncFolder};
use crate::vault::{PlainFolders, TIMED_OUT_READS, Ubiquity, Vault};

const SCOPE: &str = "app";

struct Synced {
    dir: tempfile::TempDir,
    keys: Arc<SyncKeys>,
    patience: Arc<FolderPatience>,
}

impl Synced {
    fn new() -> Synced {
        let synced = Synced {
            dir: tempfile::tempdir().unwrap(),
            keys: Arc::new(SyncKeys::new(&[7u8; 32])),
            patience: FolderPatience::new(Arc::default()),
        };
        synced.vault().create_chain().unwrap();
        synced
    }

    fn vault(&self) -> Vault {
        Vault::new(self.dir.path(), self.keys.clone(), Arc::new(PlainFolders))
    }

    fn round_with(&self, vault: Vault) -> Listing {
        let folder = SyncFolder::new(vault, &self.patience);
        folder.read(SCOPE, &[]).unwrap()
    }

    fn round(&self) -> Listing {
        self.round_with(self.vault())
    }

    fn round_without_reading(&self, id: &str) -> bool {
        TIMED_OUT_READS.lock().insert(id.to_owned());
        let listing = self.round();
        TIMED_OUT_READS.lock().remove(id);
        assert_eq!(listing.present, [id]);
        assert_eq!(listing.damaged.len() + listing.pending.len(), 1);
        listing.pending.is_empty()
    }

    fn path(&self, id: &str) -> PathBuf {
        let scope = self.vault().chain_path().join(self.keys.scope_tag(SCOPE));
        scope.join(core_vault::file_name(id))
    }

    fn bad_file(&self) -> (String, Vec<u8>) {
        let id = self.vault().write(SCOPE, "hello").unwrap();
        let good = std::fs::read(self.path(&id)).unwrap();
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        std::fs::write(self.path(&id), bad).unwrap();
        (id, good)
    }
}

fn opened(listing: &Listing) -> BTreeSet<&str> {
    listing
        .files
        .iter()
        .map(|(_, text)| text.as_str())
        .collect()
}

#[test]
fn a_file_that_does_not_open_is_read_again_only_after_a_while() {
    let synced = Synced::new();
    let (id, _) = synced.bad_file();
    assert!(!synced.round_without_reading(&id), "never read before");
    assert_eq!(synced.round().damaged.len(), 1);
    for _ in 0..3 {
        assert!(synced.round_without_reading(&id));
    }
    let almost = READ_AGAIN_AFTER - Duration::from_secs(60);
    synced.patience.rejected().pass(almost);
    assert!(synced.round_without_reading(&id));
    synced.patience.rejected().pass(Duration::from_secs(60));
    assert!(!synced.round_without_reading(&id));
}

#[test]
fn a_bad_file_that_changes_is_read_in_the_next_round() {
    let synced = Synced::new();
    let (id, good) = synced.bad_file();
    assert_eq!(synced.round().damaged.len(), 1);
    assert!(synced.round_without_reading(&id));
    let repaired = synced.dir.path().join("repaired");
    std::fs::write(&repaired, good).unwrap();
    let later = SystemTime::now() + Duration::from_secs(5);
    let file = std::fs::File::options()
        .write(true)
        .open(&repaired)
        .unwrap();
    file.set_modified(later).unwrap();
    drop(file);
    std::fs::rename(repaired, synced.path(&id)).unwrap();
    let listing = synced.round();
    assert_eq!(opened(&listing), BTreeSet::from(["hello"]));
    assert!(listing.damaged.is_empty());
    assert!(synced.patience.rejected().folders.lock().is_empty());
}

#[test]
fn a_file_that_could_not_be_read_is_tried_in_every_round() {
    let synced = Synced::new();
    let id = synced.vault().write(SCOPE, "hello").unwrap();
    for _ in 0..2 {
        let too_big = synced.round_with(synced.vault().with_sealed_limit(10));
        assert_eq!(too_big.damaged.len(), 1);
        assert!(!synced.round_without_reading(&id));
    }
    assert_eq!(opened(&synced.round()), BTreeSet::from(["hello"]));
}

#[derive(Default)]
struct NewerInTheCloud(Mutex<Vec<PathBuf>>);

impl Ubiquity for NewerInTheCloud {
    fn downloading(&self, _: &Path) -> bool {
        true
    }
    fn start_download(&self, path: &Path) {
        self.0.lock().push(path.to_path_buf());
    }
}

#[test]
fn an_unchanged_bad_file_is_downloaded_when_the_cloud_has_a_newer_one() {
    let synced = Synced::new();
    let (id, _) = synced.bad_file();
    assert_eq!(synced.round().damaged.len(), 1);
    assert!(synced.round_without_reading(&id));
    let cloud = Arc::new(NewerInTheCloud::default());
    let vault = Vault::new(synced.dir.path(), synced.keys.clone(), cloud.clone());
    let listing = synced.round_with(vault);
    assert_eq!(
        (listing.pending, listing.damaged),
        (vec![id.clone()], vec![])
    );
    assert_eq!(*cloud.0.lock(), [synced.path(&id)]);
}

#[cfg(unix)]
struct SwapsTheFolder {
    from: PathBuf,
    to: PathBuf,
}

#[cfg(unix)]
impl Ubiquity for SwapsTheFolder {
    fn downloading(&self, _: &Path) -> bool {
        std::fs::rename(&self.to, self.to.with_extension("before")).unwrap();
        std::fs::rename(&self.from, &self.to).unwrap();
        false
    }
    fn start_download(&self, _: &Path) {}
}

#[cfg(unix)]
#[test]
fn a_good_file_in_a_folder_swapped_in_during_the_read_is_read_in_the_next_round() {
    let synced = Synced::new();
    let (id, good) = synced.bad_file();
    let to = synced.path(&id).parent().unwrap().to_path_buf();
    let from = synced.dir.path().join("swapped-in");
    std::fs::create_dir(&from).unwrap();
    let healthy = from.join(core_vault::file_name(&id));
    std::fs::write(&healthy, good).unwrap();
    let bad = std::fs::metadata(synced.path(&id)).unwrap().modified();
    let file = std::fs::File::options().write(true).open(&healthy).unwrap();
    file.set_modified(bad.unwrap()).unwrap();
    let cloud = Arc::new(SwapsTheFolder { from, to });
    let vault = Vault::new(synced.dir.path(), synced.keys.clone(), cloud);
    assert_eq!(synced.round_with(vault).damaged.len(), 1);
    assert_eq!(opened(&synced.round()), BTreeSet::from(["hello"]));
}

#[test]
fn a_bad_file_has_the_same_age_whether_it_was_read_or_not() {
    let synced = Synced::new();
    let (id, _) = synced.bad_file();
    let years = |n: u64| Duration::from_secs(n * 365 * 86_400);
    let path = synced.path(&id);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH - years(10))
        .unwrap();
    drop(file);
    let read = synced.round().damaged[0].1;
    assert!(synced.round_without_reading(&id));
    let not_read = synced.round().damaged[0].1;
    assert!(
        (0..3_600_000).contains(&(not_read - read)),
        "{read} {not_read}"
    );
}

#[test]
fn nothing_is_remembered_of_a_folder_that_is_gone() {
    let synced = Synced::new();
    let (id, _) = synced.bad_file();
    assert_eq!(synced.round().damaged.len(), 1);
    let scope = synced.path(&id).parent().unwrap().to_path_buf();
    let aside = synced.dir.path().join("aside");
    std::fs::rename(&scope, &aside).unwrap();
    assert_eq!(synced.round(), Listing::default());
    assert!(synced.patience.rejected().folders.lock().is_empty());
    std::fs::rename(aside, scope).unwrap();
    assert!(!synced.round_without_reading(&id));
}

#[test]
fn a_bad_file_that_is_gone_is_forgotten() {
    let synced = Synced::new();
    let (id, _) = synced.bad_file();
    assert_eq!(synced.round().damaged.len(), 1);
    assert_eq!(synced.patience.rejected().folders.lock().len(), 1);
    std::fs::remove_file(synced.path(&id)).unwrap();
    assert_eq!(synced.round(), Listing::default());
    assert!(synced.patience.rejected().folders.lock().is_empty());
}
