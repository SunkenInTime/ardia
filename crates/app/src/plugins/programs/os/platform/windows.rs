use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::super::{CURRENT, launcher_owner, resolved};
pub use super::{account::sync_path, companion::sync_companion};
use super::{cmd, companion, launcher_io};
use crate::fs_modes::{NO_FOLLOW, OpenFlags};
pub use crate::platform::plugin_fs::link_count;
use crate::platform::plugin_fs::rewrite;
use crate::plugins::beneath::{
    ANCESTOR_CHANGES, FOLDER_CHANGES, open_for_security, others_may_change, ours,
    owned_by_us_or_the_system,
};
use crate::plugins::os_fs::busy::once_free;
use crate::plugins::os_fs::{is_reparse, pointer};

const RUNNABLE: [&str; 4] = ["exe", "com", "cmd", "bat"];

pub fn system_dirs() -> Vec<PathBuf> {
    let root = std::env::var_os("SYSTEMROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    vec![
        root.join("System32"),
        root.clone(),
        root.join(r"System32\Wbem"),
        root.join(r"System32\WindowsPowerShell\v1.0"),
        root.join(r"System32\OpenSSH"),
    ]
}

pub fn path_bytes(path: &Path) -> Vec<u8> {
    normalized(path).into_bytes()
}

fn normalized(path: &Path) -> String {
    crate::plugins::os_fs::strip_verbatim_str(&path.to_string_lossy()).replace('\\', "/")
}

pub fn private_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !is_reparse(&meta))
        && open_for_security(path)
            .is_ok_and(|file| ours(&file) && !others_may_change(&file, FOLDER_CHANGES, true))
}

pub fn owned_folder(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_dir())
        && open_for_security(path).is_ok_and(|file| ours(&file))
}

pub fn others_can_write(path: &Path) -> bool {
    open_for_security(path).map_or(true, |file| others_may_change(&file, FOLDER_CHANGES, true))
}

pub fn trusted_ancestor(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_dir())
        && open_for_security(path).is_ok_and(|file| {
            owned_by_us_or_the_system(&file) && !others_may_change(&file, ANCESTOR_CHANGES, false)
        })
}

pub fn launcher_file(name: &str) -> String {
    format!("{name}.cmd")
}

pub fn program_of(file: &str) -> Option<String> {
    file.strip_suffix(".cmd").map(str::to_owned)
}

struct Launcher {
    owner: String,
    rest: String,
}

fn parse(target: &[u8], store: &Path) -> Option<Launcher> {
    let owner = launcher_owner(target, store)?;
    let text = std::str::from_utf8(target).ok()?;
    let base = normalized(store);
    let rest = text
        .strip_prefix(base.trim_end_matches('/'))?
        .strip_prefix('/')?
        .strip_prefix(owner.as_str())?
        .strip_prefix('/')?
        .strip_prefix(CURRENT)?
        .strip_prefix('/')?
        .to_owned();
    Some(Launcher { owner, rest })
}

pub fn launcher_text(target: &[u8], store: &Path, bin: &Path) -> Option<String> {
    let Launcher { owner, rest } = parse(target, store)?;
    let climb = cmd::climb(&normalized(&resolved(bin)?), &normalized(&resolved(store)?))?;
    cmd::text(&owner, CURRENT, &rest, &climb)
}

pub fn read_launcher(entry: &Path, store: &Path) -> Option<Vec<u8>> {
    launcher_target(entry, store, &read_launcher_bytes(entry).ok()?)
}

pub(super) fn read_launcher_bytes(entry: &Path) -> io::Result<Vec<u8>> {
    launcher_io::read_bytes(
        || {
            let file = OpenOptions::new()
                .read(true)
                .open_flags(NO_FOLLOW)
                .open(entry)?;
            let meta = file.metadata()?;
            if !meta.is_file() || is_reparse(&meta) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok((file, meta.len()))
        },
        std::thread::sleep,
    )
}

pub(super) fn launcher_target(entry: &Path, store: &Path, bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let base = normalized(store);
    let target = format!("{}/{}", base.trim_end_matches('/'), cmd::marker_of(text)?).into_bytes();
    (launcher_text(&target, store, entry.parent()?)? == text).then_some(target)
}

pub fn write_launcher(entry: &Path, target: &[u8], store: &Path) -> bool {
    let (Some(bin), Some(name)) = (entry.parent(), entry.file_name().and_then(|s| s.to_str()))
    else {
        return false;
    };
    let Some(text) = launcher_text(target, store, bin) else {
        return false;
    };
    crate::plugins::beneath::Folder::open(bin)
        .and_then(|folder| folder.write_atomic(name, text.as_bytes(), false))
        .is_ok()
}

pub fn replace_launcher(
    bin: &Path,
    name: &str,
    existing: &[u8],
    existing_store: &Path,
    target: &[u8],
    target_store: &Path,
    before_publish: impl FnOnce(),
) -> super::Swapped {
    use super::Swapped;
    let (Ok(folder), Some(text), Some(expected)) = (
        crate::plugins::beneath::Folder::open(bin),
        launcher_text(target, target_store, bin),
        launcher_text(existing, existing_store, bin),
    ) else {
        return Swapped::Failed;
    };
    before_publish();
    let swap = || {
        replace_checked(&folder, name, expected.as_bytes(), text.as_bytes(), || {
            Ok(())
        })
    };
    match once_free(swap, std::thread::sleep) {
        Ok(true) => Swapped::Done,
        Ok(false) => Swapped::Changed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Swapped::Changed,
        Err(error) => {
            log::warn!("{name} wasn't swapped: {error}");
            Swapped::Failed
        }
    }
}

fn replace_checked(
    folder: &crate::plugins::beneath::Folder,
    name: &str,
    expected: &[u8],
    replacement: &[u8],
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<bool> {
    let _exclusive = launcher_io::LAUNCHER_IO.write();
    let is_expected = |file: &mut File| file_matches(file, expected);
    rewrite(folder, name, replacement, is_expected, before_commit)
}

pub(super) fn file_matches(file: &mut File, expected: &[u8]) -> io::Result<bool> {
    if file.metadata()?.len() != expected.len() as u64 {
        return Ok(false);
    }
    let mut actual = vec![0; expected.len()];
    file.read_exact(&mut actual)?;
    Ok(actual == expected)
}

pub fn launcher_runs(_entry: &Path, target: &[u8], store: &Path) -> bool {
    let Some(Launcher { owner, rest }) = parse(target, store) else {
        return false;
    };
    let plugin_dir = store.join(owner);
    pointer::read(&plugin_dir, CURRENT)
        .filter(|version| cmd::is_version(version))
        .is_some_and(|version| plugin_dir.join(version).join(rest).is_file())
}

pub fn same_file(_entry: &Path, _other: &Path) -> bool {
    false
}

pub fn shadowed(dir: &Path, name: &str) -> Option<PathBuf> {
    let listed = std::env::var("PATHEXT").unwrap_or_default();
    cmd::shadowing_extensions(&listed)
        .into_iter()
        .chain([".cmd".to_owned()])
        .map(|extension| dir.join(format!("{name}{extension}")))
        .find(|path| path.is_file())
}

pub fn is_ardia_launcher(_path: &Path) -> bool {
    false
}

pub fn browser_launcher(_dirs: &[PathBuf], _name: &str) -> Option<PathBuf> {
    None
}

pub fn without_links(path: &Path) -> bool {
    path.ancestors()
        .filter(|step| std::fs::symlink_metadata(step).is_ok())
        .all(|step| std::fs::symlink_metadata(step).is_ok_and(|meta| !is_reparse(&meta)))
}

pub fn bin_shadow(bin: &Path, name: &str) -> Option<PathBuf> {
    let listed = std::env::var("PATHEXT").unwrap_or_default();
    cmd::shadowing_extensions(&listed)
        .into_iter()
        .filter(|extension| extension != ".exe")
        .chain((!companion::owned(bin, name)).then(|| ".exe".to_owned()))
        .map(|extension| bin.join(format!("{name}{extension}")))
        .find(|path| std::fs::symlink_metadata(path).is_ok())
}

pub fn launchable_path(relative: &str) -> bool {
    cmd::launchable(relative)
}

pub fn runnable_name(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            RUNNABLE
                .iter()
                .any(|runnable| runnable.eq_ignore_ascii_case(extension))
        })
}

pub fn executable(_meta: &Metadata) -> bool {
    true
}

pub fn plain_mode(_meta: &Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::beneath::Folder;

    #[test]
    fn a_verified_launcher_stays_protected_through_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let folder = Folder::open(&root).unwrap();
        let name = "ardia.cmd";
        let entry = root.join(name);
        std::fs::write(&entry, b"previous launcher").unwrap();
        let changed = replace_checked(&folder, name, b"previous launcher", b"next", || {
            assert!(launcher_io::LAUNCHER_IO.is_locked_exclusive());
            assert_eq!(std::fs::read(&entry).unwrap(), b"previous launcher");
            assert!(folder.replace(name, b"another installer").is_err());
            Ok(())
        });
        assert!(changed.unwrap());
        assert_eq!(std::fs::read(&entry).unwrap(), b"next");
        assert_eq!(folder.all_names().unwrap(), [name]);
    }

    #[test]
    fn a_launcher_held_for_a_moment_is_swapped_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let folder = Folder::open(&root).unwrap();
        let entry = root.join("ardia.cmd");
        std::fs::write(&entry, b"previous").unwrap();
        let swap = || replace_checked(&folder, "ardia.cmd", b"previous", b"next", || Ok(()));
        let hold = || {
            OpenOptions::new()
                .read(true)
                .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
                .open(&entry)
                .unwrap()
        };
        let held = hold();
        let mut waited = 0;
        let refused = once_free(swap, |_| waited += 1);
        assert_eq!(refused.unwrap_err().raw_os_error(), Some(32));
        assert_eq!(waited, 6);
        let mut held = Some(held);
        assert!(once_free(swap, |_| drop(held.take())).unwrap());
        assert_eq!(std::fs::read(&entry).unwrap(), b"next");
    }

    #[test]
    fn aborting_a_verified_launcher_update_leaves_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let folder = Folder::open(&root).unwrap();
        let entry = root.join("ardia.cmd");
        std::fs::write(&entry, b"original").unwrap();
        let result = replace_checked(
            &folder,
            "ardia.cmd",
            b"original",
            b"longer launcher",
            || Err(io::ErrorKind::Interrupted.into()),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(std::fs::read(entry).unwrap(), b"original");
    }
}
