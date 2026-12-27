use std::fs::Metadata;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::{ALLOWED_BROWSERS_LIMIT, EntryFacts, LINUX_ALLOWED_BROWSERS_FILE, trusted_entry};

fn entry_facts(meta: &Metadata) -> EntryFacts {
    EntryFacts {
        symlink: meta.file_type().is_symlink(),
        dir: meta.is_dir(),
        file: meta.is_file(),
        uid: meta.uid(),
        mode: meta.mode(),
    }
}

pub fn read_allowed_browsers(dir: &Path, require_root: bool) -> Option<String> {
    let dir_meta = std::fs::symlink_metadata(dir).ok()?;
    if !trusted_entry(&entry_facts(&dir_meta), true, require_root) {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(dir.join(LINUX_ALLOWED_BROWSERS_FILE))
        .ok()?;
    let opened = file.metadata().ok()?;
    if !trusted_entry(&entry_facts(&opened), false, require_root)
        || opened.len() > ALLOWED_BROWSERS_LIMIT
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(ALLOWED_BROWSERS_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > ALLOWED_BROWSERS_LIMIT {
        return None;
    }
    String::from_utf8(bytes).ok()
}
