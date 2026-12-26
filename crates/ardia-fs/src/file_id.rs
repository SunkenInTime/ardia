use std::fmt;
use std::fs::{File, Metadata};
use std::path::Path;

#[cfg(unix)]
#[path = "file_id/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "file_id/windows.rs"]
mod platform;
#[cfg(not(any(unix, windows)))]
#[path = "file_id/unsupported.rs"]
mod platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId {
    volume: u64,
    file: u128,
}

impl FileId {
    pub fn of(file: &File) -> Option<Self> {
        platform::of(file)
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:x}.{:x}", self.volume, self.file)
    }
}

pub fn entry(path: &Path) -> std::io::Result<(Metadata, Option<FileId>)> {
    platform::entry(path)
}

pub fn same_target(a: &Path, b: &Path) -> Option<bool> {
    match (platform::target(a), platform::target(b)) {
        (Ok(a), Ok(b)) => Some(a == b),
        (Ok(_), Err(problem)) | (Err(problem), Ok(_))
            if problem.kind() == std::io::ErrorKind::NotFound =>
        {
            Some(false)
        }
        _ => None,
    }
}

#[cfg(any(test, feature = "test-hooks"))]
pub fn give_the_same_times(files: [&Path; 2]) {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for file in files {
        let open = File::options().write(true).open(file).unwrap();
        open.set_times(platform::times_at(at)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_file_of_the_same_length_and_times_has_another_id() {
        let folder = tempfile::tempdir().unwrap();
        let [file, other] = ["file", "other"].map(|name| folder.path().join(name));
        std::fs::write(&file, "one").unwrap();
        std::fs::write(&other, "two").unwrap();
        give_the_same_times([&file, &other]);
        let (meta, id) = entry(&file).unwrap();
        assert!(id.is_some());
        assert_eq!(id, FileId::of(&File::open(&file).unwrap()));
        std::fs::write(&file, "One").unwrap();
        assert_eq!(id, entry(&file).unwrap().1, "written in place");
        give_the_same_times([&file, &other]);
        std::fs::rename(&other, &file).unwrap();
        let (replaced, now) = entry(&file).unwrap();
        assert_eq!(meta.len(), replaced.len());
        assert_eq!(meta.modified().unwrap(), replaced.modified().unwrap());
        assert_ne!(id, now);
    }

    #[test]
    fn a_folder_has_an_id_and_a_missing_entry_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let (meta, id) = entry(folder.path()).unwrap();
        assert!(meta.is_dir() && id.is_some());
        let missing = entry(&folder.path().join("missing")).unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn a_target_is_the_same_only_as_itself_and_two_missing_ones_are_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let [one, other, missing, gone] =
            ["one", "other", "missing", "gone"].map(|name| folder.path().join(name));
        std::fs::create_dir(&one).unwrap();
        std::fs::create_dir(&other).unwrap();
        let again = other.join("..").join("one");
        assert_eq!(same_target(&one, &again), Some(true));
        assert_eq!(same_target(&one, &other), Some(false));
        assert_eq!(same_target(&one, &missing), Some(false));
        assert_eq!(same_target(&missing, &one), Some(false));
        assert_eq!(same_target(&missing, &gone), None);
    }
}
