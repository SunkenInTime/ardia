use std::io;
use std::path::Path;

use super::{is_legacy_copy, may_hold_data, read_folded, unread_in_copy};
use crate::store::durable::Durable;
use crate::store::writer::store_root;

pub(super) fn unread_kept(fs: &dyn Durable, data_dir: &Path) -> io::Result<()> {
    let root = store_root(data_dir);
    let mut unreadable = Ok(());
    for name in fs.list(&root)? {
        let copy = root.join(&name);
        if !is_legacy_copy(&name)
            || !std::fs::symlink_metadata(&copy).is_ok_and(|meta| meta.file_type().is_dir())
        {
            continue;
        }
        let names = fs.list(&copy)?;
        let folded = match read_folded(fs, &copy) {
            Ok(folded) => folded,
            Err(problem) => {
                unreadable = Err(problem);
                continue;
            }
        };
        let unread = unread_in_copy(&names, folded.as_ref(), &|part| {
            may_hold_data(fs, &copy.join(part))
        });
        for part in &unread {
            fs.remove(&copy.join(part))?;
        }
        fs.fsync_dir(&copy)?;
    }
    unreadable
}
