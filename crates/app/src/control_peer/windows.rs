use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::Ordering;

use sha2::{Digest, Sha256};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, GetDriveTypeW, GetLongPathNameW};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

use crate::control_peer::{ControlPeer, PeerToken, Signer, acts_for_others, started_of, token_for};
use crate::ipc::socket::identity::{process_image, same_image};
use crate::platform::plugin_fs::strip_verbatim_str;

#[path = "scan.rs"]
mod scan;

const READ_CHUNK: usize = 256 * 1024;
const EXECUTABLE_HASH_LIMIT: u64 = 512 * 1024 * 1024;
const DRIVE_REMOTE: u32 = 4;

fn started(pid: u32) -> Option<u64> {
    crate::plugins::os_fs::process_start_token(pid)?
        .parse()
        .ok()
}

pub(crate) fn token_of(pid: u32) -> Option<PeerToken> {
    token_for(0, 0, i32::try_from(pid).ok()?, started(pid)?)
}

pub(crate) fn peer_token(pipe: &impl AsRawHandle) -> Option<PeerToken> {
    let mut pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        telemetry::counts::count("cli_socket_peer_lookup_failures");
        return None;
    }
    token_of(pid)
}

pub fn alive(token: &PeerToken) -> bool {
    started(token.pid() as u32) == Some(started_of(token))
}

pub(crate) fn launched_from_ardia(token: &PeerToken) -> bool {
    process_image(token.pid() as u32)
        .zip(own_executable())
        .is_some_and(|(image, own)| {
            (on_a_local_drive(&image) || !on_a_local_drive(own)) && same_image(&image, own)
        })
        && alive(token)
}

fn long_name(path: &Path) -> Option<String> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut long = vec![0u16; 32 * 1024];
    let length =
        unsafe { GetLongPathNameW(name.as_ptr(), long.as_mut_ptr(), long.len() as u32) } as usize;
    String::from_utf16(long.get(..length).filter(|name| !name.is_empty())?).ok()
}

pub(super) fn is_really_at(file: &File, path: &Path) -> bool {
    let real = ::fs::opened_file::opened_path(file)
        .and_then(|real| Some(strip_verbatim_str(real.to_str()?).to_lowercase()));
    real.is_some() && real == long_name(path).map(|name| name.to_lowercase())
}

pub(super) fn pinned_image(pid: u32) -> Option<(PathBuf, File)> {
    let path = process_image(pid)?;
    if !on_a_local_drive(&path) {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .ok()?;
    (is_really_at(&file, &path) && process_image(pid).as_ref() == Some(&path))
        .then_some((path, file))
}

pub(super) fn on_a_local_drive(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind != DRIVE_REMOTE
}

pub(super) fn digest(file: &mut File, left: &dyn Fn() -> bool) -> Option<String> {
    let size = file.metadata().ok()?.len();
    if size > EXECUTABLE_HASH_LIMIT {
        return None;
    }
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; READ_CHUNK];
    let mut read = 0u64;
    while !left() {
        match file.read(&mut chunk).ok()? {
            0 => return (read == size).then(|| format!("{:x}", hasher.finalize())),
            got => {
                hasher.update(&chunk[..got]);
                read += got as u64;
            }
        }
    }
    None
}

fn runs_other_code(path: &Path) -> bool {
    path.to_str().is_none_or(acts_for_others)
}

pub(super) fn copies_a_runner(
    folders: impl IntoIterator<Item = PathBuf>,
    size: u64,
    hash: &str,
    left: &dyn Fn() -> bool,
) -> io::Result<bool> {
    let still_here = || {
        if left() {
            return Err(io::Error::other("the program left"));
        }
        Ok(())
    };
    for folder in folders {
        still_here()?;
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(problem)
                if matches!(
                    problem.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::NotADirectory
                        | io::ErrorKind::PermissionDenied
                ) =>
            {
                continue;
            }
            Err(problem) => return Err(problem),
        };
        for entry in entries {
            still_here()?;
            let path = entry?.path();
            if runs_other_code(&path)
                && std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() == size)
                && digest(&mut File::open(&path)?, left)
                    .ok_or_else(|| io::Error::other("a runner couldn't be read"))?
                    == hash
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn fingerprint(path: &Path, file: &mut File, left: &dyn Fn() -> bool) -> Option<String> {
    if runs_other_code(path) {
        return None;
    }
    let hash = digest(file, left)?;
    let size = file.metadata().ok()?.len();
    let sought = hash.clone();
    let copied = scan::within(
        &scan::RUNNER_SCANS,
        scan::LIMIT,
        scan::DEADLINE,
        left,
        move |given_up| {
            let searched = std::env::var_os("PATH").unwrap_or_default();
            let folders = std::env::split_paths(&searched).filter(|path| on_a_local_drive(path));
            copies_a_runner(folders, size, &sought, &|| given_up.load(Ordering::Acquire))
        },
    )?
    .inspect_err(|problem| log::warn!("couldn't look through the program folders: {problem}"))
    .ok()?;
    (!copied).then_some(hash)
}

pub(crate) fn resolve(token: &PeerToken, left: &dyn Fn() -> bool) -> ControlPeer {
    let pid = token.pid() as u32;
    let (path, cdhash) = match pinned_image(pid) {
        Some((path, mut file)) => {
            let hash = (!launched_from_ardia(token))
                .then(|| fingerprint(&path, &mut file, left))
                .flatten();
            (Some(path), hash)
        }
        None => (process_image(pid), None),
    };
    if !alive(token) {
        return ControlPeer::unknown(token.pid());
    }
    ControlPeer {
        path: path.and_then(|path| path.to_str().map(str::to_owned)),
        cdhash,
        signer: Signer::Unchecked,
        ..ControlPeer::unknown(token.pid())
    }
}

pub fn resolve_self() -> ControlPeer {
    ControlPeer {
        path: own_executable().and_then(Path::to_str).map(str::to_owned),
        signer: Signer::Unchecked,
        ..ControlPeer::unknown(std::process::id() as i32)
    }
}

pub(crate) fn own_executable() -> Option<&'static Path> {
    static OWN_EXECUTABLE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    OWN_EXECUTABLE
        .get_or_init(|| std::env::current_exe().ok())
        .as_deref()
}

pub fn signed_for_distribution() -> bool {
    false
}

#[cfg(test)]
#[path = "tests/windows.rs"]
mod windows_tests;
