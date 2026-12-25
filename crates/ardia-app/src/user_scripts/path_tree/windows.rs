use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(super) fn is_reparse(meta: &Metadata) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

pub(super) fn open_flags(options: &mut OpenOptions) {
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
}

pub(super) fn lock_flags(options: &mut OpenOptions) {
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
}

pub(in crate::user_scripts) fn stamp_of(file: &File) -> io::Result<String> {
    let meta = file.metadata()?;
    let (volume, id) = ardia_fs::beneath::file_identity(file)?;
    Ok(format!(
        "{:x}:{}:{}:{}:{volume:x}:{id:x}",
        meta.file_attributes(),
        meta.file_size(),
        meta.last_write_time(),
        meta.creation_time()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::os::windows::fs::FileTimesExt;
    use std::time::SystemTime;

    #[test]
    fn a_replacement_of_the_same_length_and_times_has_another_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let written = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
            file.set_times(FileTimes::new().set_modified(at).set_created(at))
                .unwrap();
            file
        };
        let (before, after) = (written("a.js", "one"), written("b.js", "two"));
        assert_eq!(stamp_of(&before).unwrap(), stamp_of(&before).unwrap());
        assert_ne!(stamp_of(&before).unwrap(), stamp_of(&after).unwrap());
    }
}
