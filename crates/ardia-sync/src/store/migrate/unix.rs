use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::path::Path;

use ardia_fs::atomic::unlink_at;
use ardia_fs::beneath::Folder;

use super::{FOLDED, MAX_FOLDED, is_legacy_copy, parse_folded, unread_in_copy};
use crate::store::durable::Durable;
use crate::store::writer::store_root;

fn sync(folder: &Folder) -> io::Result<()> {
    if unsafe { libc::fsync(folder.as_fd().as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn unread_kept(_: &dyn Durable, data_dir: &Path) -> io::Result<()> {
    let root = match Folder::open_read_only(&store_root(data_dir)) {
        Ok(root) => root,
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(problem) => return Err(problem),
    };
    let mut unreadable = Ok(());
    for name in root.names()? {
        if !is_legacy_copy(&name) {
            continue;
        }
        let copy = match root.folder_at(&name) {
            Ok(copy) => copy,
            Err(problem)
                if matches!(
                    problem.raw_os_error(),
                    Some(libc::ELOOP) | Some(libc::ENOTDIR)
                ) =>
            {
                continue;
            }
            Err(problem) => return Err(problem),
        };
        let names = copy.names()?;
        let folded = match copy.read_bounded(FOLDED, MAX_FOLDED as usize) {
            Ok(bytes) => bytes.and_then(|bytes| parse_folded(&bytes)),
            Err(problem) => {
                unreadable = Err(problem);
                continue;
            }
        };
        let unread = unread_in_copy(&names, folded.as_ref(), &|part| {
            !matches!(copy.regular_size(part), Ok(Some(0)))
        });
        for part in &unread {
            unlink_at(&copy, part)?;
        }
        sync(&copy)?;
    }
    unreadable
}
