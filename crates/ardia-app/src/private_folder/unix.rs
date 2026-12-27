use std::io;
use std::path::Path;

pub fn ensure(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if let Some(parent) = dir.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(ardia_state::persistence::SHARED_PARENT_MODE)
            .create(parent)?;
    }
    match std::fs::DirBuilder::new()
        .mode(ardia_state::persistence::PRIVATE_FOLDER_MODE)
        .create(dir)
    {
        Ok(()) => {}
        Err(problem) if problem.kind() == io::ErrorKind::AlreadyExists => {}
        Err(problem) => return Err(problem),
    }
    if tighten(dir) {
        ardia_telemetry::counts::count("data_folders_tightened");
        log::info!(
            "{} was open to other users, so only you can use it now",
            dir.display()
        );
    }
    Ok(())
}

fn tighten(dir: &Path) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let Ok(absolute) = std::path::absolute(dir) else {
        return false;
    };
    let named = absolute.components().collect::<std::path::PathBuf>();
    if named.file_name().is_none()
        || named
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        || swappable_by_others(&named)
        || crate::ipc::socket::ancestor_problem(&named).is_some()
    {
        return false;
    }
    let Ok(name) = std::ffi::CString::new(named.as_os_str().as_bytes()) else {
        return false;
    };
    let fd = unsafe {
        libc::open(
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return false;
    }
    let folder = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let Ok(meta) = folder.metadata() else {
        return false;
    };
    let open_to_others = meta.mode() & 0o077;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || open_to_others == 0 {
        return false;
    }
    let private = (meta.mode() & 0o7777 & !0o077) as libc::mode_t;
    unsafe { libc::fchmod(folder.as_raw_fd(), private) == 0 }
}

fn swappable_by_others(named: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { libc::geteuid() };
    named.ancestors().skip(1).any(|ancestor| {
        let Ok(meta) = std::fs::symlink_metadata(ancestor) else {
            return true;
        };
        let trusted_owner = meta.uid() == 0 || meta.uid() == me;
        let sticky = meta.is_dir() && meta.mode() & 0o1000 != 0;
        let writable_by_others = !meta.file_type().is_symlink() && meta.mode() & 0o022 != 0;
        !trusted_owner || (writable_by_others && !sticky)
    })
}
