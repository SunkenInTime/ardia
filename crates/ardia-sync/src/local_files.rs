use std::path::{Component, Path, PathBuf, Prefix};

use ardia_fs::durable;
use ardia_fs::fs_modes::UnixMode;
use ardia_fs::opened_file::{self, Links, Opened};
use ardia_state::sync_engine::sync_core::new_file_id;
use ardia_sync_protocol::local_files::{
    FileRecord, FileType, MAX_FILE_BYTES, clean_name, shareable_place,
};
use sha2::{Digest, Sha256};
use url::Url;

use crate::vault::{BlobRead, Vault};

pub const CACHE_FOLDER: &str = "SyncedFiles";

pub struct LocalFiles<'a> {
    pub vault: &'a Vault,
    pub data_dir: &'a Path,
    pub home: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotShareable,
    TooLarge(String),
    TryLater,
}

pub enum Received {
    Here(String),
    Waiting,
    Refused,
}

fn parts_of(path: &Path) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    parts.push(format!("{}:", char::from(letter)));
                }
                _ => return None,
            },
            Component::RootDir => {}
            Component::Normal(part) => parts.push(part.to_str()?.to_owned()),
            Component::CurDir | Component::ParentDir => return None,
        }
    }
    Some(parts)
}

fn hash_of(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

impl LocalFiles<'_> {
    fn may_share(&self, real: &Path) -> bool {
        let Some(home) = self
            .home
            .as_ref()
            .and_then(|home| std::fs::canonicalize(home).ok())
        else {
            return false;
        };
        let inside = |folder: &Path| {
            real.starts_with(folder)
                || std::fs::canonicalize(folder).is_ok_and(|folder| real.starts_with(folder))
        };
        if inside(self.data_dir) || inside(self.vault.folder()) {
            return false;
        }
        let (Some(file), Some(home)) = (parts_of(real), parts_of(&home)) else {
            return false;
        };
        let file: Vec<&str> = file.iter().map(String::as_str).collect();
        let home: Vec<&str> = home.iter().map(String::as_str).collect();
        shareable_place(&file, &home)
    }

    fn read_shareable(&self, url: &str) -> Result<(String, FileType, Vec<u8>), Refusal> {
        let path = Url::parse(url)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .ok_or(Refusal::NotShareable)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(clean_name)
            .ok_or(Refusal::NotShareable)?;
        let kind = FileType::of_name(&name).ok_or(Refusal::NotShareable)?;
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(Refusal::NotShareable),
            Err(_) => {
                self.vault.request_download(&path);
                return Err(Refusal::TryLater);
            }
        }
        if self.vault.still_downloading(&path) {
            return Err(Refusal::TryLater);
        }
        let Opened::File(file, meta) = opened_file::open(&path, Links::Refuse) else {
            return Err(Refusal::NotShareable);
        };
        let allowed = meta.is_file()
            && opened_file::opened_path(&file).is_some_and(|real| self.may_share(&real));
        if !allowed {
            return Err(Refusal::NotShareable);
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(Refusal::TooLarge(name));
        }
        opened_file::read_limited(file, MAX_FILE_BYTES)
            .filter(|bytes| kind.matches(bytes))
            .map(|bytes| (name, kind, bytes))
            .ok_or(Refusal::NotShareable)
    }

    pub fn send(&self, scope: &str, url: &str) -> Result<FileRecord, Refusal> {
        if !self.vault.carries_files() {
            return Err(Refusal::TryLater);
        }
        let (name, kind, bytes) = self.read_shareable(url)?;
        let record = FileRecord {
            name,
            kind,
            size: bytes.len() as u64,
            sha256: hash_of(&bytes),
            blob: new_file_id().map_err(|_| Refusal::TryLater)?,
        };
        self.vault
            .write_blob(scope, &record.blob, &bytes)
            .map_err(|_| Refusal::TryLater)?;
        Ok(record)
    }

    pub fn receive(&self, scope: &str, record: &FileRecord) -> Received {
        if !self.vault.carries_files() {
            return Received::Waiting;
        }
        let bytes = match self.vault.read_blob(scope, &record.blob, record.size) {
            BlobRead::Waiting => return Received::Waiting,
            BlobRead::Refused => return Received::Refused,
            BlobRead::Opened(bytes) => bytes,
        };
        if !record.describes(&bytes, &hash_of(&bytes)) {
            return Received::Refused;
        }
        let folder = self
            .data_dir
            .join(CACHE_FOLDER)
            .join(self.vault.blob_folder_name(scope));
        let path = folder.join(format!("{}.{}", record.blob, record.kind.extension()));
        let written = std::fs::DirBuilder::new()
            .recursive(true)
            .unix_mode(0o700)
            .create(&folder)
            .and_then(|()| durable::replace(&path, &bytes, durable::Options::PLAIN.private()));
        match written {
            Ok(_) => Url::from_file_path(&path)
                .map_or(Received::Refused, |url| Received::Here(String::from(url))),
            Err(problem) => {
                log::warn!(
                    "[sync] a synced file couldn't be saved: {:?}",
                    problem.kind()
                );
                Received::Waiting
            }
        }
    }
}
