use super::FOLDER;
use crate::{DataDir, PersistError};
use sha2::Digest;
use std::sync::Arc;

const MAGIC_AND_VERSION: [u8; 6] = *b"ARTSv1";
pub const HEADER_LEN: usize = 38;

pub trait SnapshotDisk {
    fn read(&self, name: &str, max_bytes: usize) -> Option<Arc<[u8]>>;
    fn write(&mut self, name: &str, picture: &[u8]) -> bool;
    fn remove(&mut self, name: &str) -> bool;
    fn sweep(&mut self, keep: &[String]) -> bool;
}

fn digest(name: &str, picture: &[u8]) -> [u8; 32] {
    let mut hash = sha2::Sha256::new();
    hash.update(name.as_bytes());
    hash.update([0]);
    hash.update(picture);
    hash.finalize().into()
}

pub(super) fn parse(bytes: &[u8]) -> Option<(&[u8; 32], &[u8])> {
    let (magic, rest) = bytes.split_first_chunk::<6>()?;
    let (digest, picture) = rest.split_first_chunk::<32>()?;
    (*magic == MAGIC_AND_VERSION && !picture.is_empty()).then_some((digest, picture))
}

pub struct SnapshotFolder(DataDir);

impl SnapshotFolder {
    pub fn of(data: &DataDir) -> Result<Self, PersistError> {
        data.folder(FOLDER).map(SnapshotFolder)
    }
}

impl SnapshotDisk for SnapshotFolder {
    fn read(&self, name: &str, max_bytes: usize) -> Option<Arc<[u8]>> {
        let bytes = self.0.read(name, max_bytes).ok().flatten()?;
        let (expected, picture) = parse(&bytes)?;
        (digest(name, picture) == *expected).then(|| picture.into())
    }

    fn write(&mut self, name: &str, picture: &[u8]) -> bool {
        if picture.is_empty() {
            return false;
        }
        let digest = digest(name, picture);
        let bytes = [MAGIC_AND_VERSION.as_slice(), &digest, picture].concat();
        self.0.write_atomic(name, &bytes).is_ok()
    }

    fn remove(&mut self, name: &str) -> bool {
        matches!(self.0.remove(name), Ok(_) | Err(PersistError::Fenced))
    }

    fn sweep(&mut self, keep: &[String]) -> bool {
        let root = self.0.root();
        let swept = self.0.fence().commit(|| {
            let mut gone = true;
            for entry in std::fs::read_dir(root)? {
                let entry = entry?;
                let stays = entry.file_type()?.is_dir()
                    || keep.iter().any(|name| entry.file_name() == name.as_str());
                gone &= stays || std::fs::remove_file(entry.path()).is_ok();
            }
            Ok(gone)
        });
        swept.unwrap_or(!root.exists())
    }
}
