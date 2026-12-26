use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use ardia_fs::atomic;

use super::{LOCK, LegacyInstall, is_component, process_live_since};
use crate::plugins::programs::LEASES;

pub(super) type Root = OwnedFd;

fn rand_tag() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_owned()
}

fn c_name(name: &str) -> Option<CString> {
    CString::new(name).ok()
}

fn open_dir_at(parent: RawFd, name: &str, follow: bool) -> Option<OwnedFd> {
    let name = c_name(name)?;
    let mut flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    if !follow {
        flags |= libc::O_NOFOLLOW;
    }
    let fd = unsafe { libc::openat(parent, name.as_ptr(), flags) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn stat_fd(fd: RawFd) -> Option<libc::stat> {
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    (unsafe { libc::fstat(fd, &mut info) } == 0).then_some(info)
}

fn stat_at(dir: RawFd, name: &str) -> Option<libc::stat> {
    let name = c_name(name)?;
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    (unsafe { libc::fstatat(dir, name.as_ptr(), &mut info, libc::AT_SYMLINK_NOFOLLOW) } == 0)
        .then_some(info)
}

fn is_type(info: &libc::stat, kind: libc::mode_t) -> bool {
    info.st_mode & libc::S_IFMT == kind
}

fn owned_folder_at(parent: RawFd, name: &str) -> Option<OwnedFd> {
    let fd = open_dir_at(parent, name, false)?;
    let info = stat_fd(fd.as_raw_fd())?;
    (is_type(&info, libc::S_IFDIR) && info.st_uid == unsafe { libc::geteuid() }).then_some(fd)
}

fn open_path(path: &Path) -> Option<OwnedFd> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(super) fn open_root(entry: &LegacyInstall) -> Option<Root> {
    if !entry.base.is_absolute() {
        return None;
    }
    if entry.relative.is_empty() {
        let parent = open_path(entry.base.parent()?)?;
        let name = entry.base.file_name()?.to_str()?;
        return owned_folder_at(parent.as_raw_fd(), name);
    }
    let mut fd = open_path(&entry.base)?;
    for part in entry.relative.split('/') {
        if !is_component(part) {
            return None;
        }
        fd = owned_folder_at(fd.as_raw_fd(), part)?;
    }
    Some(fd)
}

pub(super) fn open_lock(root: &Root) -> Option<std::fs::File> {
    let name = c_name(LOCK)?;
    let fd = unsafe {
        libc::openat(
            root.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o644 as libc::c_uint,
        )
    };
    if fd < 0 {
        return None;
    }
    let lock = unsafe { OwnedFd::from_raw_fd(fd) };
    stat_fd(fd)
        .is_some_and(|info| {
            is_type(&info, libc::S_IFREG) && info.st_uid == unsafe { libc::geteuid() }
        })
        .then(|| std::fs::File::from(lock))
}

pub(super) fn read_pointer(root: &Root, name: &str) -> Option<String> {
    let name = c_name(name)?;
    let mut buffer = vec![0u8; libc::PATH_MAX as usize + 1];
    let count = unsafe {
        libc::readlinkat(
            root.as_raw_fd(),
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            libc::PATH_MAX as usize,
        )
    };
    if count <= 0 {
        return None;
    }
    buffer.truncate(count as usize);
    String::from_utf8(buffer).ok()
}

pub(super) fn swap_pointer(root: &Root, name: &str, target: &Path) -> bool {
    use crate::plugins::os_fs::{Swapped, pointer};
    pointer::replace_at(root, name, target.as_os_str().as_bytes(), None, || {}) == Swapped::Done
}

pub(super) fn has_owned_launcher(root: &Root, version: &str, program: &str) -> bool {
    let Some(folder) = owned_folder_at(root.as_raw_fd(), version) else {
        return false;
    };
    let Some(bin) = owned_folder_at(folder.as_raw_fd(), "bin") else {
        return false;
    };
    stat_at(bin.as_raw_fd(), program).is_some_and(|info| is_type(&info, libc::S_IFREG))
}

fn entries_at(dir: impl AsFd) -> std::io::Result<Vec<String>> {
    let names = atomic::read_dir_names(dir)?;
    Ok(names
        .into_iter()
        .filter_map(|name| name.into_string().ok())
        .collect())
}

pub(super) fn list_entries(root: &Root) -> Vec<String> {
    entries_at(root).unwrap_or_default()
}

pub(super) fn is_leased(root: &Root, version: &str) -> bool {
    let Some(folder) = owned_folder_at(root.as_raw_fd(), version) else {
        return true;
    };
    let Some(leases) = owned_folder_at(folder.as_raw_fd(), LEASES) else {
        return !atomic::fstat_at(&folder, LEASES)
            .is_err_and(|problem| problem.kind() == std::io::ErrorKind::NotFound);
    };
    entries_at(&leases).map_or(true, |names| any_live_lease(&leases, names))
}

pub(super) fn any_live_lease(leases: &OwnedFd, names: Vec<String>) -> bool {
    let mut live = false;
    for name in names {
        let Some(pid) = name.parse::<u32>().ok().filter(|p| *p > 0) else {
            continue;
        };
        let info = match atomic::fstat_at(leases, &name) {
            Ok(info) if atomic::is_regular(&info) => info,
            Err(problem) if problem.kind() != std::io::ErrorKind::NotFound => {
                live = true;
                continue;
            }
            _ => continue,
        };
        let written = u64::try_from(info.st_mtime).unwrap_or(0);
        if process_live_since(pid, written) {
            live = true;
        } else if let Some(name) = c_name(&name) {
            unsafe { libc::unlinkat(leases.as_raw_fd(), name.as_ptr(), 0) };
        }
    }
    live
}

fn remove_tree_at(parent: RawFd, name: &str) {
    if let Some(folder) = owned_folder_at(parent, name) {
        for entry in entries_at(&folder).unwrap_or_default() {
            match stat_at(folder.as_raw_fd(), &entry) {
                Some(info) if is_type(&info, libc::S_IFDIR) => {
                    remove_tree_at(folder.as_raw_fd(), &entry)
                }
                Some(_) => {
                    if let Some(entry) = c_name(&entry) {
                        unsafe { libc::unlinkat(folder.as_raw_fd(), entry.as_ptr(), 0) };
                    }
                }
                None => {}
            }
        }
    }
    if let Some(name) = c_name(name) {
        unsafe { libc::unlinkat(parent, name.as_ptr(), libc::AT_REMOVEDIR) };
    }
}

pub(super) fn trash_version(root: &Root, name: &str) {
    if owned_folder_at(root.as_raw_fd(), name).is_none() {
        return;
    }
    let trash = format!(".trash-{}-{}", std::process::id(), rand_tag());
    let (Some(from), Some(to)) = (c_name(name), c_name(&trash)) else {
        return;
    };
    if unsafe {
        libc::renameat(
            root.as_raw_fd(),
            from.as_ptr(),
            root.as_raw_fd(),
            to.as_ptr(),
        )
    } != 0
    {
        return;
    }
    remove_tree_at(root.as_raw_fd(), &trash);
}
