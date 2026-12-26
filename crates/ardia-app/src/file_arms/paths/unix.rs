use std::ffi::CString;
use std::os::fd::AsRawFd;
use std::path::Path;

use ardia_fs::atomic::{self, CopyMode};

use super::{
    MAX_NAME_BYTES, Placed, fit_bytes, join, last_of, numbered, parent_of, safe_name,
    split_extension, valid_name, well_formed,
};

const LONGEST_PATH_BYTES: usize = libc::PATH_MAX as usize - 1;
const SHORTEST_STAGED_NAME: usize = 16;

impl Placed {
    fn recovering(reason: &str, recovery: String) -> Self {
        Self {
            reason: Some(reason.into()),
            recovery_path: Some(recovery),
            ..Self::default()
        }
    }

    fn landed(target: &str, bytes: u64) -> Self {
        Self {
            ok: true,
            path: target.to_owned(),
            bytes,
            ..Self::default()
        }
    }
}

fn c_path(path: &str) -> Option<CString> {
    CString::new(path).ok()
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn lstat(path: &str) -> Result<libc::stat, i32> {
    let c = c_path(path).ok_or(libc::EINVAL)?;
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::lstat(c.as_ptr(), &mut info) } == 0 {
        Ok(info)
    } else {
        Err(errno())
    }
}

fn stat(path: &str) -> Result<libc::stat, i32> {
    let c = c_path(path).ok_or(libc::EINVAL)?;
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::stat(c.as_ptr(), &mut info) } == 0 {
        Ok(info)
    } else {
        Err(errno())
    }
}

fn accessible(path: &str, mode: libc::c_int) -> bool {
    c_path(path).is_some_and(|c| unsafe { libc::access(c.as_ptr(), mode) } == 0)
}

pub fn resolved(path: &str) -> Option<String> {
    let c = c_path(path)?;
    let mut buffer = vec![0 as libc::c_char; libc::PATH_MAX as usize + 1];
    let made = unsafe { libc::realpath(c.as_ptr(), buffer.as_mut_ptr()) };
    if made.is_null() {
        return None;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) };
    Some(text.to_string_lossy().into_owned())
}

pub(super) fn missing(path: &str) -> bool {
    matches!(lstat(path), Err(e) if e == libc::ENOENT)
}

pub fn chosen_path(value: &str) -> Result<String, &'static str> {
    let path = well_formed(value)?;
    if lstat(&path).is_ok_and(|leaf| atomic::is_symlink(&leaf)) {
        return Err("symlink");
    }
    let Some(folder) = resolved(&parent_of(&path)) else {
        let e = errno();
        return Err(if e == libc::ENOENT || e == libc::ENOTDIR {
            "missing"
        } else {
            "unreadable"
        });
    };
    let canonical = join(&folder, &last_of(&path));
    let info = match lstat(&canonical) {
        Ok(info) => info,
        Err(e) => {
            return Err(if e == libc::ENOENT || e == libc::ENOTDIR {
                "missing"
            } else {
                "unreadable"
            });
        }
    };
    if atomic::is_symlink(&info) {
        return Err("symlink");
    }
    if atomic::is_dir(&info) {
        return Err("folderUpload");
    }
    if !atomic::is_regular(&info) {
        return Err("notAFile");
    }
    if !accessible(&canonical, libc::R_OK) {
        return Err("unreadable");
    }
    Ok(canonical)
}

pub fn download_target(value: &str) -> Result<(String, bool), &'static str> {
    let path = well_formed(value)?;
    let name = last_of(&path);
    if !valid_name(&name) {
        return Err("badName");
    }
    match lstat(&path) {
        Ok(info) => {
            if atomic::is_symlink(&info) {
                return Err("symlink");
            }
            if !atomic::is_dir(&info) {
                return Err("exists");
            }
            let Some(canonical) =
                resolved(&path).filter(|c| accessible(c, libc::W_OK | libc::X_OK))
            else {
                return Err("folderNotWritable");
            };
            return Ok((canonical, true));
        }
        Err(e) if e != libc::ENOENT => {
            return Err(if e == libc::ENOTDIR {
                "notAFolder"
            } else {
                "unreadable"
            });
        }
        Err(_) => {}
    }
    let Some(parent) = resolved(&parent_of(&path)) else {
        return Err("folderMissing");
    };
    if !stat(&parent).is_ok_and(|info| atomic::is_dir(&info)) {
        return Err("notAFolder");
    }
    if !accessible(&parent, libc::W_OK | libc::X_OK) {
        return Err("folderNotWritable");
    }
    let target = join(&parent, &name);
    if !missing(&target) {
        return Err("exists");
    }
    Ok((target, false))
}

pub fn free_path_in(folder: &str, name: &str) -> Result<String, &'static str> {
    let safe = safe_name(name);
    let mut candidate = join(folder, &safe);
    let mut n = 1;
    while n < 100 && !missing(&candidate) {
        candidate = join(folder, &numbered(&safe, n));
        n += 1;
    }
    if missing(&candidate) {
        Ok(candidate)
    } else {
        Err("noFreeName")
    }
}

fn still_free(target: &str) -> Result<(), &'static str> {
    let parent = parent_of(target);
    if resolved(&parent).as_deref() != Some(parent.as_str()) {
        return Err("folderChanged");
    }
    if !missing(target) {
        return Err("exists");
    }
    Ok(())
}

pub fn make_dir(path: &str, mode: libc::mode_t) -> Result<(), i32> {
    let c = c_path(path).ok_or(libc::EINVAL)?;
    if unsafe { libc::mkdir(c.as_ptr(), mode) } == 0 {
        Ok(())
    } else {
        Err(errno())
    }
}

pub fn remove_empty_dir(path: &str) {
    if let Some(c) = c_path(path) {
        unsafe { libc::rmdir(c.as_ptr()) };
    }
}

pub fn private_folder(folder: &str) -> bool {
    let _ = std::fs::create_dir_all(parent_of(folder));
    if let Err(e) = make_dir(folder, 0o700)
        && e != libc::EEXIST
    {
        return false;
    }
    let Ok(info) = lstat(folder) else {
        return false;
    };
    if !atomic::is_dir(&info) || info.st_uid != unsafe { libc::geteuid() } {
        return false;
    }
    if info.st_mode & 0o077 != 0 {
        let Some(c) = c_path(folder) else {
            return false;
        };
        if unsafe { libc::chmod(c.as_ptr(), 0o700) } != 0 {
            return false;
        }
    }
    true
}

pub fn stage_upload(canonical: &str, dir: &str) -> Result<String, &'static str> {
    if let Err(e) = make_dir(dir, 0o700)
        && e != libc::EEXIST
    {
        return Err("stagingFailed");
    }
    let folder = atomic::open_dir_no_follow(dir).map_err(|_| "stagingFailed")?;
    let folder_info = atomic::fstat(&folder).map_err(|_| "stagingFailed")?;
    if folder_info.st_uid != unsafe { libc::geteuid() } || folder_info.st_mode & 0o077 != 0 {
        return Err("stagingFailed");
    }
    let from = match atomic::open_path(
        canonical,
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK,
    ) {
        Ok(fd) => fd,
        Err(err) => {
            return Err(if err.raw_os_error() == Some(libc::ELOOP) {
                "symlink"
            } else {
                "unreadable"
            });
        }
    };
    let info = atomic::fstat(&from).map_err(|_| "unreadable")?;
    if !atomic::is_regular(&info) {
        return Err("notAFile");
    }
    let name = last_of(canonical);
    if !valid_name(&name) {
        return Err("badName");
    }
    if atomic::clone_or_copy_at(&from, &folder, &name).is_err() {
        return Err("stagingFailed");
    }
    Ok(join(dir, &name))
}

fn fit_name(name: &str, budget: usize) -> String {
    if name.len() <= budget {
        return name.to_owned();
    }
    let (stem, ext) = split_extension(name);
    if !ext.is_empty() && !stem.is_empty() && ext.len() + 2 <= budget {
        return format!("{}.{ext}", fit_bytes(stem, budget - ext.len() - 1));
    }
    fit_bytes(name, budget)
}

fn make_temporary_folder(pattern: &str) -> Option<String> {
    let mut buffer = CString::new(pattern).ok()?.into_bytes_with_nul();
    let made = unsafe { libc::mkdtemp(buffer.as_mut_ptr().cast()) };
    if made.is_null() {
        return None;
    }
    buffer.pop();
    String::from_utf8(buffer).ok()
}

pub fn plan_staging(
    folder: &str,
    tag: &str,
    name: &str,
    fallback_root: Option<&str>,
) -> Result<(String, String), &'static str> {
    let mut patterns = vec![
        join(folder, &format!(".ardia-arm-{tag}-XXXXXX")),
        join(folder, ".ardia-XXXXXX"),
    ];
    if let Some(root) = fallback_root.filter(|r| !r.is_empty()) {
        patterns.push(join(root, &format!("{tag}-XXXXXX")));
    }
    let safe = safe_name(name);
    let mut chosen = None;
    'passes: for pass in 0..2 {
        for pattern in &patterns {
            let used = pattern.len() + 1;
            if used >= LONGEST_PATH_BYTES {
                continue;
            }
            let budget = (LONGEST_PATH_BYTES - used).min(MAX_NAME_BYTES);
            let fits = if pass == 0 {
                budget >= safe.len()
            } else {
                budget >= SHORTEST_STAGED_NAME
            };
            if fits {
                chosen = Some((pattern.clone(), fit_name(&safe, budget)));
                break 'passes;
            }
        }
    }
    let (pattern, fitted) = chosen.ok_or("tooLong")?;
    let made = make_temporary_folder(&pattern).ok_or("folderNotWritable")?;
    Ok((made, fitted))
}

fn random_suffix() -> String {
    let (a, b) = (crate::posix::random_u32(), crate::posix::random_u32());
    format!("{a:08x}{b:08x}")
}

fn remove_if_same(path: &str, device: libc::dev_t, inode: libc::ino_t) -> (bool, Option<String>) {
    let removing = join(
        &parent_of(path),
        &format!(".ardia-removing-{}", random_suffix()),
    );
    if atomic::rename_excl_raw(libc::AT_FDCWD, path, libc::AT_FDCWD, &removing).is_err() {
        return (false, None);
    }
    if let Ok(taken) = lstat(&removing)
        && taken.st_dev == device
        && taken.st_ino == inode
        && std::fs::remove_file(&removing).is_ok()
    {
        return (true, None);
    }
    if atomic::rename_excl_raw(libc::AT_FDCWD, &removing, libc::AT_FDCWD, path).is_err() {
        return (false, Some(removing));
    }
    (false, None)
}

pub fn place_file(source: &str, target: &str) -> Placed {
    if let Err(reason) = well_formed(source).and_then(|_| well_formed(target)) {
        return Placed::failure(reason);
    }
    let from = match atomic::open_path(source, libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK)
    {
        Ok(fd) => fd,
        Err(err) => {
            return Placed::failure(if err.raw_os_error() == Some(libc::ELOOP) {
                "symlink"
            } else {
                "sourceMissing"
            });
        }
    };
    let Ok(info) = atomic::fstat(&from) else {
        return Placed::failure("sourceMissing");
    };
    if !atomic::is_regular(&info) {
        return Placed::failure("notAFile");
    }
    let bytes = info.st_size.max(0) as u64;
    if source == target {
        return Placed::landed(target, bytes);
    }
    let parent = parent_of(target);
    let name = last_of(target);
    if !valid_name(&name) {
        return Placed::failure("badName");
    }
    if let Err(reason) = still_free(target) {
        return Placed::failure(reason);
    }
    let Ok(dir) = atomic::open_dir_no_follow(&parent) else {
        return Placed::failure("folderChanged");
    };
    if atomic::directory_path(&dir).as_deref() != Some(Path::new(&parent)) {
        return Placed::failure("folderChanged");
    }
    let temporary = format!(".ardia-placing-{}", random_suffix());
    let d = dir.as_raw_fd();
    match atomic::rename_excl_raw(libc::AT_FDCWD, source, d, &temporary) {
        Ok(()) => {
            let same = atomic::fstat_at(&dir, &temporary)
                .is_ok_and(|moved| moved.st_dev == info.st_dev && moved.st_ino == info.st_ino);
            if !same {
                if atomic::rename_excl_raw(d, &temporary, libc::AT_FDCWD, source).is_err() {
                    return Placed::recovering("sourceChanged", join(&parent, &temporary));
                }
                return Placed::failure("sourceChanged");
            }
            match atomic::rename_excl_at(&dir, &temporary, &dir, &name) {
                Ok(()) => Placed::landed(target, bytes),
                Err(failed) => {
                    let reason = if failed.raw_os_error() == Some(libc::EEXIST) {
                        "exists"
                    } else {
                        "moveFailed"
                    };
                    if atomic::rename_excl_raw(d, &temporary, libc::AT_FDCWD, source).is_err() {
                        return Placed::recovering(reason, join(&parent, &temporary));
                    }
                    Placed::failure(reason)
                }
            }
        }
        Err(e) if e.raw_os_error() != Some(libc::EXDEV) => Placed::failure("moveFailed"),
        Err(_) => {
            if atomic::copy_file_at(&from, &dir, &temporary, CopyMode::PreserveMetadata).is_err() {
                return Placed::failure("moveFailed");
            }
            if let Err(failed) = atomic::rename_excl_at(&dir, &temporary, &dir, &name) {
                let _ = atomic::unlink_at(&dir, &temporary);
                return Placed::failure(if failed.raw_os_error() == Some(libc::EEXIST) {
                    "exists"
                } else {
                    "moveFailed"
                });
            }
            let (removed, retained) = remove_if_same(source, info.st_dev, info.st_ino);
            let mut placed = Placed::landed(target, bytes);
            if !removed {
                placed.source_left = true;
                placed.recovery_path = retained;
            }
            placed
        }
    }
}
