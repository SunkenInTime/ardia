use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use zeroize::Zeroizing;

use crate::names::PARTIAL_SUFFIX;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

#[cfg(windows)]
fn reparse_point(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn reparse_point(_meta: &Metadata) -> bool {
    false
}

pub fn is_link(meta: &Metadata) -> bool {
    meta.file_type().is_symlink() || reparse_point(meta)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Missing,
    Link,
    Directory,
    File,
    Other,
}

pub fn entry(path: &Path) -> io::Result<Entry> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(kind_of(&meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Entry::Missing),
        Err(error) => Err(error),
    }
}

fn kind_of(meta: &Metadata) -> Entry {
    if is_link(meta) {
        Entry::Link
    } else if meta.is_dir() {
        Entry::Directory
    } else if meta.is_file() {
        Entry::File
    } else {
        Entry::Other
    }
}

#[derive(Debug)]
pub struct Unsafe(pub PathBuf);

impl std::fmt::Display for Unsafe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a folder on the way is a link, not a folder, or leads outside its root")
    }
}

impl std::error::Error for Unsafe {}

pub fn unsafe_path(path: PathBuf) -> io::Error {
    io::Error::other(Unsafe(path))
}

pub fn is_unsafe(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Unsafe>())
}

pub fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

fn folded_parts(path: &Path) -> Vec<String> {
    let mut parts: Vec<(bool, String)> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some((true, _)) => {
                    parts.pop();
                }
                Some((false, last)) if last != ".." => {}
                _ => parts.push((false, "..".into())),
            },
            other => parts.push((
                matches!(other, Component::Normal(_)),
                other.as_os_str().to_string_lossy().to_lowercase(),
            )),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

pub fn within(inner: &Path, outer: &Path) -> bool {
    let (inner, outer) = (folded_parts(inner), folded_parts(outer));
    inner.len() >= outer.len() && inner[..outer.len()] == outer[..]
}

pub fn same_place(a: &Path, b: &Path) -> bool {
    folded_parts(a) == folded_parts(b)
}

pub fn check_ancestors(path: &Path) -> io::Result<()> {
    let mut walked = PathBuf::new();
    for component in path.components() {
        walked.push(component);
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        match entry(&walked)? {
            Entry::Directory => {}
            Entry::Missing => return Ok(()),
            _ if walked == path => return Ok(()),
            _ => return Err(unsafe_path(walked)),
        }
    }
    Ok(())
}

fn child_name(name: &str) -> io::Result<&str> {
    let plain_name = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && (cfg!(not(windows)) || !name.contains(':'));
    if plain_name {
        Ok(name)
    } else {
        Err(unsafe_path(PathBuf::from(name)))
    }
}

#[cfg(windows)]
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let handle = file.as_raw_handle();
    let mut buffer = vec![0u16; 1024];
    loop {
        let length = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < buffer.len() {
            buffer.truncate(length);
            return Ok(plain(PathBuf::from(std::ffi::OsString::from_wide(&buffer))));
        }
        if buffer.len() >= 32_768 {
            return Err(io::Error::other("path too long"));
        }
        buffer.resize(length + 1, 0);
    }
}

#[cfg(target_os = "macos")]
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    let mut buffer = vec![0 as libc::c_char; libc::PATH_MAX as usize + 1];
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let text = unsafe { CStr::from_ptr(buffer.as_ptr()) };
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(text.to_bytes())))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::unix::io::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(windows)]
fn link_count(file: &File) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(info.nNumberOfLinks))
}

#[cfg(unix)]
fn link_count(file: &File) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink())
}

#[derive(Clone, Copy)]
enum Opening {
    Read,
    CreateNew,
    Lock,
    Hold,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Traverse,
    Read,
    Write,
}

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

mod root;
pub use root::Root;

pub enum Fetched {
    Data(Zeroizing<Vec<u8>>),
    Missing,
    Link,
    NotRegular,
    HardLinked,
    TooLarge,
}

pub enum Opened {
    File(File, Metadata),
    Missing,
    Link,
    NotRegular,
    HardLinked,
}

pub struct Staged {
    file: File,
    temp: String,
}

pub struct HeldLock {
    file: File,
    #[cfg(unix)]
    dir: File,
    #[cfg(unix)]
    name: String,
}

impl Drop for HeldLock {
    #[cfg(unix)]
    fn drop(&mut self) {
        let _ = sys::delete_when_closed(&self.file);
        let _ = sys::remove(&self.dir, &self.name);
    }

    #[cfg(windows)]
    fn drop(&mut self) {
        let _ = sys::delete_when_closed(&self.file);
    }
}

pub struct Dir {
    file: File,
    path: PathBuf,
}

static STAGED: AtomicU64 = AtomicU64::new(0);

pub const STAGED_PREFIX: &str = ".ardia-mig-";

pub fn partial_name() -> String {
    format!(
        "{STAGED_PREFIX}{:x}-{}-{}{PARTIAL_SUFFIX}",
        std::process::id(),
        STAGED.fetch_add(1, Ordering::Relaxed),
        random_hex(4)
    )
}

impl Dir {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn try_clone(&self) -> io::Result<Dir> {
        Ok(Dir {
            file: self.file.try_clone()?,
            path: self.path.clone(),
        })
    }

    pub fn entry(&self, name: &str) -> io::Result<Entry> {
        sys::child_entry(&self.file, child_name(name)?)
    }

    fn child_with(&self, name: &str, access: Access, create: bool) -> io::Result<Option<Dir>> {
        let name = child_name(name)?;
        let Some(file) = sys::child_dir(&self.file, name, access, create)? else {
            return Ok(None);
        };
        let meta = file.metadata()?;
        if is_link(&meta) || !meta.is_dir() {
            return Err(unsafe_path(self.path.join(name)));
        }
        Ok(Some(Dir {
            file,
            path: self.path.join(name),
        }))
    }

    pub fn child(&self, name: &str, create: bool) -> io::Result<Option<Dir>> {
        self.child_with(
            name,
            if create { Access::Write } else { Access::Read },
            create,
        )
    }

    pub fn list(&self) -> io::Result<Vec<String>> {
        let mut names = sys::list(&self.file)?;
        names.sort();
        Ok(names)
    }

    pub fn read(&self, name: &str, limit: u64) -> io::Result<Fetched> {
        match self.entry(name)? {
            Entry::Missing => return Ok(Fetched::Missing),
            Entry::Link => return Ok(Fetched::Link),
            Entry::File => {}
            Entry::Directory | Entry::Other => return Ok(Fetched::NotRegular),
        }
        let mut file = match sys::child_file(&self.file, name, Opening::Read) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Fetched::Missing),
            Err(error) if is_unsafe(&error) => return Ok(Fetched::Link),
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if is_link(&meta) {
            return Ok(Fetched::Link);
        }
        if !meta.is_file() {
            return Ok(Fetched::NotRegular);
        }
        if link_count(&file)? != 1 {
            return Ok(Fetched::HardLinked);
        }
        if meta.len() > limit {
            return Ok(Fetched::TooLarge);
        }
        let mut bytes = Zeroizing::new(vec![0u8; meta.len() as usize]);
        file.read_exact(&mut bytes)?;
        let mut more = [0u8; 1];
        if file.read(&mut more)? != 0 {
            return Ok(Fetched::TooLarge);
        }
        Ok(Fetched::Data(bytes))
    }

    pub fn open_source(&self, name: &str) -> io::Result<Opened> {
        match self.entry(name)? {
            Entry::Missing => return Ok(Opened::Missing),
            Entry::Link => return Ok(Opened::Link),
            Entry::File => {}
            Entry::Directory | Entry::Other => return Ok(Opened::NotRegular),
        }
        let file = match sys::child_file(&self.file, name, Opening::Read) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Opened::Missing),
            Err(error) if is_unsafe(&error) => return Ok(Opened::Link),
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if is_link(&meta) {
            return Ok(Opened::Link);
        }
        if !meta.is_file() {
            return Ok(Opened::NotRegular);
        }
        if link_count(&file)? != 1 {
            return Ok(Opened::HardLinked);
        }
        Ok(Opened::File(file, meta))
    }

    pub fn remove_file(&self, name: &str) -> io::Result<()> {
        sys::remove(&self.file, child_name(name)?)
    }

    pub fn move_to(&self, name: &str, to: &Dir, to_name: &str) -> io::Result<()> {
        let (name, to_name) = (child_name(name)?, child_name(to_name)?);
        if !matches!(self.entry(name)?, Entry::Directory | Entry::File) {
            return Err(unsafe_path(self.path.join(name)));
        }
        if to.entry(to_name)? != Entry::Missing {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the destination is taken",
            ));
        }
        sys::move_entry(&self.file, name, &to.file, to_name)?;
        let _ = self.file.sync_all();
        let _ = to.file.sync_all();
        Ok(())
    }

    pub fn remove_tree(&self, name: &str) -> io::Result<usize> {
        let name = child_name(name)?;
        match self.entry(name)? {
            Entry::Missing => return Ok(0),
            Entry::Directory => {}
            _ => {
                sys::remove(&self.file, name)?;
                return Ok(1);
            }
        }
        let mut removed = 0;
        if let Some(child) = self.child(name, false)? {
            for inner in child.list()? {
                removed += child.remove_tree(&inner)?;
            }
        }
        sys::remove_folder(&self.file, name)?;
        Ok(removed + 1)
    }

    pub fn held_open(&self, name: &str) -> io::Result<bool> {
        sys::held_open(&self.file, child_name(name)?)
    }

    pub fn hold_lockfile(&self, name: &str) -> io::Result<HeldLock> {
        let name = child_name(name)?;
        if !matches!(self.entry(name)?, Entry::Missing | Entry::File) {
            return Err(unsafe_path(self.path.join(name)));
        }
        let file = sys::child_file(&self.file, name, Opening::Hold)?;
        let meta = file.metadata()?;
        if is_link(&meta) || !meta.is_file() || link_count(&file)? != 1 {
            return Err(unsafe_path(self.path.join(name)));
        }
        Ok(HeldLock {
            file,
            #[cfg(unix)]
            dir: self.file.try_clone()?,
            #[cfg(unix)]
            name: name.to_string(),
        })
    }

    pub fn stage_copy(
        &self,
        source: &mut File,
        buffer: &mut [u8],
        modified: Option<std::time::SystemTime>,
    ) -> io::Result<(Staged, u64)> {
        let temp = partial_name();
        let mut file = sys::child_file(&self.file, &temp, Opening::CreateNew)?;
        let mut copied = 0u64;
        let written = (|| -> io::Result<()> {
            loop {
                let read = match source.read(buffer) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                };
                file.write_all(&buffer[..read])?;
                copied += read as u64;
            }
            if let Some(time) = modified {
                file.set_modified(time)?;
            }
            file.sync_all()
        })();
        if let Err(error) = written {
            drop(file);
            let _ = sys::remove(&self.file, &temp);
            return Err(error);
        }
        Ok((Staged { file, temp }, copied))
    }

    pub fn stage_from(&self, source: &mut impl Read) -> io::Result<Staged> {
        let temp = partial_name();
        let mut file = sys::child_file(&self.file, &temp, Opening::CreateNew)?;
        if let Err(error) = io::copy(source, &mut file).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = sys::remove(&self.file, &temp);
            return Err(error);
        }
        Ok(Staged { file, temp })
    }

    pub fn stage(&self, bytes: &[u8]) -> io::Result<Staged> {
        let temp = partial_name();
        let mut file = sys::child_file(&self.file, &temp, Opening::CreateNew)?;
        if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = sys::remove(&self.file, &temp);
            return Err(error);
        }
        Ok(Staged { file, temp })
    }

    pub fn commit(&self, staged: Staged, name: &str) -> io::Result<()> {
        let name = child_name(name)?;
        let checked = match self.entry(name)? {
            Entry::Missing | Entry::File => {
                sys::rename(&self.file, &staged.file, &staged.temp, name)
            }
            _ => Err(unsafe_path(self.path.join(name))),
        };
        if let Err(error) = checked {
            self.discard(staged);
            return Err(error);
        }
        drop(staged);
        let _ = self.file.sync_all();
        Ok(())
    }

    pub fn discard(&self, staged: Staged) {
        let Staged { file, temp } = staged;
        drop(file);
        let _ = sys::remove(&self.file, &temp);
    }

    pub fn abandon(&self, staged: Staged) {
        drop(staged);
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let staged = self.stage(bytes)?;
        self.commit(staged, name)
    }

    pub fn sweep_partials(&self) -> io::Result<usize> {
        let mut swept = 0;
        for name in self.list()? {
            if !(name.starts_with(STAGED_PREFIX) && name.ends_with(PARTIAL_SUFFIX)) {
                continue;
            }
            if matches!(self.entry(&name)?, Entry::File | Entry::Link) {
                sys::remove(&self.file, &name)?;
                swept += 1;
            }
        }
        Ok(swept)
    }

    pub fn open_lock(&self, name: &str) -> io::Result<File> {
        let name = child_name(name)?;
        if !matches!(self.entry(name)?, Entry::Missing | Entry::File) {
            return Err(unsafe_path(self.path.join(name)));
        }
        let lock = sys::child_file(&self.file, name, Opening::Lock)?;
        let meta = lock.metadata()?;
        if is_link(&meta) || !meta.is_file() || link_count(&lock)? != 1 {
            return Err(unsafe_path(self.path.join(name)));
        }
        Ok(lock)
    }
}

pub fn free_space(path: &Path) -> io::Result<u64> {
    sys::free_space(path)
}

fn random_hex(bytes: usize) -> String {
    let mut random = vec![0u8; bytes];
    if getrandom::getrandom(&mut random).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        for (index, byte) in random.iter_mut().enumerate() {
            *byte = (nanos >> ((index % 16) * 8)) as u8 ^ (std::process::id() as u8);
        }
    }
    random.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn run_id() -> String {
    random_hex(16)
}
