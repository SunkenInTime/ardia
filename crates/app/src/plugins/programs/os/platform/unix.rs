use std::fs::{File, Metadata};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const SYSTEM_DIRS: [&str; 6] = [
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
];

fn me() -> u32 {
    unsafe { libc::geteuid() }
}

pub fn system_dirs() -> Vec<PathBuf> {
    SYSTEM_DIRS.iter().map(PathBuf::from).collect()
}

pub fn path_bytes(path: &Path) -> Vec<u8> {
    path.as_os_str().as_bytes().to_vec()
}

pub fn private_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_dir() && meta.uid() == me() && meta.mode() & 0o022 == 0)
}

pub fn owned_folder(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_dir() && meta.uid() == me())
}

pub fn others_can_write(path: &Path) -> bool {
    std::fs::metadata(path).map_or(true, |meta| meta.mode() & 0o022 != 0)
}

pub fn trusted_ancestor(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| {
        meta.is_dir()
            && (meta.uid() == me() || meta.uid() == 0)
            && (meta.mode() & 0o022 == 0 || meta.mode() & 0o1000 != 0)
    })
}

pub fn launcher_file(name: &str) -> String {
    name.to_owned()
}

pub fn program_of(file: &str) -> Option<String> {
    Some(file.to_owned())
}

pub fn read_launcher(entry: &Path, _store: &Path) -> Option<Vec<u8>> {
    if !std::fs::symlink_metadata(entry)
        .ok()?
        .file_type()
        .is_symlink()
    {
        return None;
    }
    std::fs::read_link(entry)
        .ok()
        .map(|target| target.as_os_str().as_bytes().to_vec())
}

pub fn write_launcher(entry: &Path, target: &[u8], _store: &Path) -> bool {
    std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), entry).is_ok()
}

pub fn replace_launcher(
    bin: &Path,
    name: &str,
    existing: &[u8],
    _existing_store: &Path,
    target: &[u8],
    _target_store: &Path,
    before_publish: impl FnOnce(),
) -> super::Swapped {
    let Ok(dir) = ::fs::atomic::open_dir_no_follow(bin) else {
        return super::Swapped::Failed;
    };
    crate::plugins::os_fs::pointer::replace_at(&dir, name, target, Some(existing), before_publish)
}

pub fn launcher_runs(entry: &Path, _target: &[u8], _store: &Path) -> bool {
    std::fs::metadata(entry).is_ok()
}

pub fn same_file(entry: &Path, other: &Path) -> bool {
    match (std::fs::metadata(entry), std::fs::metadata(other)) {
        (Ok(here), Ok(there)) => here.dev() == there.dev() && here.ino() == there.ino(),
        _ => false,
    }
}

pub fn shadowed(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    ::fs::fs_modes::is_runnable_file(&path).then_some(path)
}

pub fn is_ardia_launcher(path: &Path) -> bool {
    super::USES_BROWSER_LAUNCHER && super::ardia_launcher::is_ardia_launcher(path)
}

pub fn browser_launcher(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    if !super::USES_BROWSER_LAUNCHER || name != "ardia" {
        return None;
    }
    dirs.iter()
        .filter_map(|dir| shadowed(dir, name))
        .find_map(|path| super::ardia_launcher::launch_script(&path))
        .or_else(|| {
            super::ardia_launcher::installed_launcher(crate::control_peer::own_executable()?)
        })
}

pub fn runnable_name(_path: &Path) -> bool {
    true
}

pub fn launchable_path(_relative: &str) -> bool {
    true
}

pub fn bin_shadow(_bin: &Path, _name: &str) -> Option<PathBuf> {
    None
}

pub fn without_links(_path: &Path) -> bool {
    true
}

pub fn executable(meta: &Metadata) -> bool {
    meta.mode() & 0o111 != 0
}

pub fn plain_mode(meta: &Metadata) -> bool {
    meta.mode() & 0o7022 == 0
}

pub fn link_count(file: &File) -> Option<u64> {
    file.metadata().ok().map(|meta| meta.nlink())
}

pub fn sync_companion(_bin: &Path, _name: &str, _target: Option<&[u8]>) -> bool {
    true
}

pub fn sync_path(
    _places: &super::super::Places,
    _bin: &super::super::Bin,
    _linked: bool,
) -> Result<(), String> {
    Ok(())
}
