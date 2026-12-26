use std::path::Path;
use std::time::Duration;

use ardia_fs::file_coordination;
use ardia_state::sync_engine::TransportError;
use ardia_state::sync_engine::sync_core::vault::file_name;
use ardia_state::sync_engine::sync_core::{MAGIC, NONCE_BYTES, PADDING, TAG_BYTES};
use zeroize::Zeroizing;

use super::Vault;

const STILL_COPIED: Duration = Duration::from_secs(600);

fn sealed_bytes(size: u64) -> u64 {
    let around = MAGIC.len() + NONCE_BYTES + TAG_BYTES;
    (size + 4).next_multiple_of(PADDING as u64) + around as u64
}

pub enum BlobRead {
    Waiting,
    Refused,
    Opened(Zeroizing<Vec<u8>>),
}

fn blob_scope(scope: &str) -> String {
    format!("files/{scope}")
}

impl Vault {
    pub fn carries_files(&self) -> bool {
        self.drive.is_none()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn request_download(&self, path: &Path) {
        self.ubiquity.start_download(path);
    }

    pub fn still_downloading(&self, path: &Path) -> bool {
        let away = self.ubiquity.downloading(path);
        if away {
            self.ubiquity.start_download(path);
        }
        away
    }

    pub fn blob_folder_name(&self, scope: &str) -> String {
        self.keys.scope_tag(&blob_scope(scope))
    }

    pub fn write_blob(&self, scope: &str, id: &str, bytes: &[u8]) -> Result<(), TransportError> {
        self.write_with_id(&blob_scope(scope), bytes, id)
    }

    pub fn read_blob(&self, scope: &str, id: &str, size: u64) -> BlobRead {
        let tag = self.blob_folder_name(scope);
        let name = file_name(id);
        let path = self.chain_path().join(&tag).join(&name);
        let Ok(folder) = self.open_scope(&tag) else {
            return BlobRead::Waiting;
        };
        let Ok(Some(modified)) = folder.regular_modified(&name) else {
            self.ubiquity.start_download(&path);
            return BlobRead::Waiting;
        };
        if self.still_downloading(&path) {
            return BlobRead::Waiting;
        }
        let whole = sealed_bytes(size);
        let settled = modified.elapsed().unwrap_or_default() >= STILL_COPIED;
        match std::fs::symlink_metadata(&path).map_or(0, |meta| meta.len()) {
            length if length > whole && settled => return BlobRead::Refused,
            length if length != whole => return BlobRead::Waiting,
            _ => {}
        }
        let limit = usize::try_from(whole).unwrap_or(usize::MAX);
        let sealed = match file_coordination::read(&path, || folder.read_bounded(&name, limit)) {
            Ok(Ok(Some(sealed))) => sealed,
            _ => return BlobRead::Waiting,
        };
        match self.keys.open(&sealed, &tag, id) {
            Ok(bytes) => BlobRead::Opened(bytes),
            Err(_) if settled => BlobRead::Refused,
            Err(_) => BlobRead::Waiting,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_state::sync_engine::sync_core::SyncKeys;

    use super::*;

    const FILE: &[u8] = b"%PDF-1.7 the quarterly secret";

    #[test]
    fn a_blob_opens_only_in_its_own_profile_and_under_its_own_name() {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(
            folder.path(),
            Arc::new(SyncKeys::new(&[7; 32])),
            Arc::new(crate::vault::PlainFolders),
        );
        vault.create_chain().unwrap();
        let (one, two) = ("a".repeat(26), "b".repeat(26));
        vault.write_blob("p:one", &one, FILE).unwrap();
        let size = FILE.len() as u64;
        assert!(matches!(vault.read_blob("p:one", &one, size), BlobRead::Opened(b) if *b == FILE));
        assert!(matches!(
            vault.read_blob("p:two", &one, size),
            BlobRead::Waiting
        ));
        let folder = vault.chain_path().join(vault.blob_folder_name("p:one"));
        let named = |id: &str| folder.join(format!("{id}.nns"));
        std::fs::copy(named(&one), named(&two)).unwrap();
        let copied = std::fs::File::options()
            .write(true)
            .open(named(&two))
            .unwrap();
        assert!(matches!(
            vault.read_blob("p:one", &two, size),
            BlobRead::Waiting
        ));
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        copied.set_modified(hour_ago).unwrap();
        assert!(matches!(
            vault.read_blob("p:one", &two, size),
            BlobRead::Refused
        ));
    }

    #[test]
    fn only_a_record_id_names_a_vault_file() {
        let folder = tempfile::tempdir().unwrap();
        let keys = Arc::new(SyncKeys::new(&[7; 32]));
        let vault = Vault::new(folder.path(), keys, Arc::new(crate::vault::PlainFolders));
        vault.create_chain().unwrap();
        for id in ["", "short", "../outside", &"A".repeat(26), &"a".repeat(27)] {
            assert!(vault.write_blob("p:one", id, FILE).is_err(), "{id}");
        }
        vault.write_blob("p:one", &"a".repeat(26), FILE).unwrap();
    }

    #[derive(Default)]
    struct Asked(parking_lot::Mutex<Vec<std::path::PathBuf>>);

    impl crate::vault::Ubiquity for Asked {
        fn downloading(&self, _path: &Path) -> bool {
            false
        }

        fn start_download(&self, path: &Path) {
            self.0.lock().push(path.to_path_buf());
        }
    }

    #[test]
    fn a_file_the_cloud_took_away_is_asked_for() {
        let folder = tempfile::tempdir().unwrap();
        let asked = Arc::new(Asked::default());
        let keys = Arc::new(SyncKeys::new(&[7; 32]));
        let vault = Vault::new(folder.path(), keys, asked.clone());
        let files = crate::local_files::LocalFiles {
            vault: &vault,
            data_dir: folder.path(),
            home: None,
        };
        let away = folder.path().join("away.pdf");
        let url = url::Url::from_file_path(&away).unwrap();
        assert!(files.send("p:one", url.as_str()).is_err());
        assert_eq!(*asked.0.lock(), [away]);
    }

    #[test]
    fn a_blob_that_stays_too_long_is_refused_and_a_short_one_waits() {
        let folder = tempfile::tempdir().unwrap();
        let keys = Arc::new(SyncKeys::new(&[7; 32]));
        let vault = Vault::new(folder.path(), keys, Arc::new(crate::vault::PlainFolders));
        vault.create_chain().unwrap();
        let id = "a".repeat(26);
        vault.write_blob("p:one", &id, FILE).unwrap();
        let place = vault.chain_path().join(vault.blob_folder_name("p:one"));
        let sealed = place.join(file_name(&id));
        let whole = std::fs::metadata(&sealed).unwrap().len();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        let read = |length: u64, old: bool| {
            let file = std::fs::File::options().write(true).open(&sealed).unwrap();
            file.set_len(length).unwrap();
            if old {
                file.set_modified(hour_ago).unwrap();
            }
            vault.read_blob("p:one", &id, FILE.len() as u64)
        };
        assert!(matches!(read(whole + 1, false), BlobRead::Waiting));
        assert!(matches!(read(whole + 1, true), BlobRead::Refused));
        assert!(matches!(read(whole - 1, true), BlobRead::Waiting));
    }

    #[test]
    fn every_length_seals_to_the_size_a_reader_waits_for() {
        let keys = SyncKeys::new(&[7; 32]);
        for size in (0..3100).chain([1 << 20, (1 << 20) + 1]) {
            let sealed = keys.seal(&vec![0; size], "scope", "id").unwrap();
            assert_eq!(sealed.len() as u64, sealed_bytes(size as u64), "{size}");
        }
    }
}
