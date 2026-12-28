use super::rescan;
use crate::folder_watch::paths::{Root, paths_touch};
use crate::folder_watch::streams::StreamWatch;
use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
use notify::{Config, Event, EventHandler, EventKind, RecursiveMode, Watcher, WatcherKind};
use parking_lot::Mutex;
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{ERROR_NOTIFY_ENUM_DIR, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Threading::INFINITE;

const BUFFER_BYTES: usize = 16384;
const NAME_AT: usize = 12;
const TOO_MANY: i32 = ERROR_NOTIFY_ENUM_DIR as i32;
const CHANGES: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_ATTRIBUTES
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE
    | FILE_NOTIFY_CHANGE_CREATION
    | FILE_NOTIFY_CHANGE_SECURITY;

impl Root {
    pub(super) fn needs_refresh(&self, path: &Path) -> bool {
        paths_touch(path, &self.real) || self.matches_missing_child_case_insensitive(path)
    }
}

fn succeeded(worked: bool) -> io::Result<()> {
    worked.then_some(()).ok_or_else(io::Error::last_os_error)
}

fn port(file: HANDLE, port: HANDLE, key: usize) -> io::Result<HANDLE> {
    let port = unsafe { CreateIoCompletionPort(file, port, key, 1) };
    succeeded(!port.is_null()).map(|()| port)
}

struct Folder {
    handle: Mutex<Option<OwnedHandle>>,
    watched: PathBuf,
    at: PathBuf,
    recursive: bool,
    overlapped: UnsafeCell<OVERLAPPED>,
    buffer: UnsafeCell<[u32; BUFFER_BYTES / 4]>,
}

unsafe impl Send for Folder {}
unsafe impl Sync for Folder {}

impl Folder {
    fn holding(watched: &Path, recursive: bool) -> notify::Result<Arc<Folder>> {
        let folder_of_file = watched.parent().filter(|_| watched.is_file());
        let at = folder_of_file.unwrap_or(watched);
        let folder = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(at)
            .map_err(|problem| notify::Error::io(problem).add_path(watched.to_path_buf()))?;
        Ok(Arc::new(Folder {
            handle: Mutex::new(Some(folder.into())),
            watched: watched.to_path_buf(),
            at: at.to_path_buf(),
            recursive: recursive && at == watched,
            overlapped: UnsafeCell::new(OVERLAPPED::default()),
            buffer: UnsafeCell::new([0; BUFFER_BYTES / 4]),
        }))
    }

    fn raw(&self) -> HANDLE {
        self.handle
            .lock()
            .as_ref()
            .map_or(null_mut(), AsRawHandle::as_raw_handle)
    }

    fn close(&self) {
        self.handle.lock().take();
    }

    fn read(&self) -> io::Result<()> {
        let started = unsafe {
            *self.overlapped.get() = OVERLAPPED::default();
            ReadDirectoryChangesW(
                self.raw(),
                self.buffer.get().cast(),
                BUFFER_BYTES as u32,
                i32::from(self.recursive),
                CHANGES,
                null_mut(),
                self.overlapped.get(),
                None,
            )
        };
        succeeded(started != 0)
    }

    fn taken(&self, bytes: usize) -> Vec<u8> {
        let start = self.buffer.get().cast::<u8>();
        unsafe { std::slice::from_raw_parts(start, bytes.min(BUFFER_BYTES)) }.to_vec()
    }

    fn events(&self, bytes: &[u8]) -> Vec<notify::Result<Event>> {
        let (records, whole) = records(bytes);
        records
            .into_iter()
            .filter_map(|(action, name)| {
                let path = self.at.join(name);
                let wanted = self.at == self.watched || path == self.watched;
                wanted.then_some(Ok(Event::new(kind(action)?).add_path(path)))
            })
            .chain((!whole).then(|| Ok(rescan())))
            .collect()
    }

    fn lost(&self, problem: io::Error) -> Vec<notify::Result<Event>> {
        let gone = || matches!(self.at.try_exists(), Ok(false));
        if problem.kind() == io::ErrorKind::PermissionDenied && gone() {
            let removed = Event::new(EventKind::Remove(RemoveKind::Any));
            return vec![Ok(removed.add_path(self.at.clone()))];
        }
        let problem = notify::Error::io(problem).add_path(self.at.clone());
        vec![Err(problem), Ok(rescan())]
    }
}

fn kind(action: u32) -> Option<EventKind> {
    Some(match action {
        FILE_ACTION_ADDED => EventKind::Create(CreateKind::Any),
        FILE_ACTION_REMOVED => EventKind::Remove(RemoveKind::Any),
        FILE_ACTION_MODIFIED => EventKind::Modify(ModifyKind::Any),
        FILE_ACTION_RENAMED_OLD_NAME => EventKind::Modify(ModifyKind::Name(RenameMode::From)),
        FILE_ACTION_RENAMED_NEW_NAME => EventKind::Modify(ModifyKind::Name(RenameMode::To)),
        _ => return None,
    })
}

fn records(mut bytes: &[u8]) -> (Vec<(u32, OsString)>, bool) {
    let mut found = Vec::new();
    while let Some((next, action, name)) = record(bytes) {
        let units = name.as_chunks::<2>().0;
        let units: Vec<_> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
        found.push((action, OsString::from_wide(&units)));
        if next == 0 {
            return (found, true);
        }
        if next < NAME_AT + name.len() {
            break;
        }
        bytes = bytes.get(next..).unwrap_or_default();
    }
    (found, false)
}

fn record(bytes: &[u8]) -> Option<(usize, u32, &[u8])> {
    let field = |at: usize| Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
    let name = bytes.get(NAME_AT..)?.get(..field(8)? as usize)?;
    (name.len() % 2 == 0).then_some((field(0)? as usize, field(4)?, name))
}

struct Port {
    handle: OwnedHandle,
    folders: Mutex<HashMap<usize, Arc<Folder>>>,
    live: AtomicBool,
    on_event: Mutex<Box<dyn EventHandler>>,
}

impl Port {
    fn next(&self) -> io::Result<(usize, io::Result<usize>)> {
        let (mut bytes, mut key, mut overlapped) = (0, 0, null_mut());
        let taken = unsafe {
            GetQueuedCompletionStatus(
                self.handle.as_raw_handle(),
                &raw mut bytes,
                &raw mut key,
                &raw mut overlapped,
                INFINITE,
            )
        };
        match succeeded(taken != 0) {
            Ok(()) => Ok((key, Ok(bytes as usize))),
            Err(problem) if overlapped.is_null() => Err(problem),
            Err(problem) if problem.raw_os_error() == Some(TOO_MANY) => Ok((key, Ok(0))),
            Err(problem) => Ok((key, Err(problem))),
        }
    }

    fn completed(&self, key: usize, read: io::Result<usize>) -> (Vec<notify::Result<Event>>, bool) {
        let mut events = Vec::new();
        let mut folders = self.folders.lock();
        let open = |folder: &Arc<Folder>| !folder.raw().is_null();
        let Some(folder) = folders.remove(&key).filter(open) else {
            return (events, folders.is_empty());
        };
        let again = read.and_then(|bytes| {
            let bytes = folder.taken(bytes);
            let again = folder.read();
            events = folder.events(&bytes);
            again
        });
        let Err(problem) = again else {
            folders.insert(key, folder);
            return (events, false);
        };
        self.live.store(false, Ordering::Release);
        folder.close();
        let last = folders.is_empty();
        drop(folders);
        events.extend(folder.lost(problem));
        (events, last)
    }

    fn report(&self, events: Vec<notify::Result<Event>>) {
        let mut on_event = self.on_event.lock();
        for event in events {
            on_event.handle_event(event);
        }
    }
}

struct Pump {
    port: Arc<Port>,
    done: bool,
}

impl Pump {
    fn run(mut self) {
        while !self.done {
            match self.port.next() {
                Ok((key, read)) => {
                    let (events, last) = self.port.completed(key, read);
                    self.done = last;
                    self.port.report(events);
                }
                Err(problem) => {
                    let problem = Err(notify::Error::io(problem));
                    return self.port.report(vec![problem, Ok(rescan())]);
                }
            }
        }
    }
}

impl Drop for Pump {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut folders = self.port.folders.lock();
        self.port.live.store(false, Ordering::Release);
        for folder in folders.values() {
            folder.close();
        }
        while !folders.is_empty() {
            match self.port.next() {
                Ok((key, _)) => {
                    folders.remove(&key);
                }
                Err(problem) => {
                    log::error!("[watch] folders stay open until Ardia ends: {problem}");
                    std::mem::forget(std::mem::take(&mut *folders));
                }
            }
        }
    }
}

pub(super) struct Folders {
    port: Arc<Port>,
    last_key: usize,
}

pub(super) fn live(folders: &Folders) -> bool {
    folders.port.live.load(Ordering::Acquire)
}

pub(super) fn ancestor_is_optional(_: &notify::Error) -> bool {
    true
}

pub(super) enum Ancestors {}

impl Ancestors {
    pub(super) fn live(&self) -> bool {
        match *self {}
    }

    pub(super) fn watch(
        plan: Vec<StreamWatch>,
        _: impl Fn(notify::Result<Event>) + Send + 'static,
    ) -> (Option<Ancestors>, Vec<StreamWatch>) {
        (None, plan)
    }
}

impl Watcher for Folders {
    fn new<F: EventHandler>(on_event: F, _: Config) -> notify::Result<Self> {
        let handle = port(INVALID_HANDLE_VALUE, null_mut(), 0)?;
        let port = Arc::new(Port {
            handle: unsafe { OwnedHandle::from_raw_handle(handle) },
            folders: Mutex::default(),
            live: AtomicBool::new(true),
            on_event: Mutex::new(Box::new(on_event)),
        });
        Ok(Folders { port, last_key: 0 })
    }

    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        let folder = Folder::holding(path, mode != RecursiveMode::NonRecursive)?;
        self.last_key += 1;
        let mut folders = self.port.folders.lock();
        if !live(self) {
            return Err(notify::Error::generic("the folder watcher ended"));
        }
        port(
            folder.raw(),
            self.port.handle.as_raw_handle(),
            self.last_key,
        )?;
        folder.read()?;
        let first = folders.is_empty();
        folders.insert(self.last_key, folder);
        drop(folders);
        if first {
            let port = Arc::clone(&self.port);
            let pump = Pump { port, done: false };
            let watching = crate::counted::token();
            crate::counted::thread_under("ardia-folder-changes", watching, move || pump.run())?;
        }
        Ok(())
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        let folders = self.port.folders.lock();
        for folder in folders.values().filter(|folder| folder.watched == path) {
            folder.close();
        }
        Ok(())
    }

    fn kind() -> WatcherKind {
        WatcherKind::ReadDirectoryChangesWatcher
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        for folder in self.port.folders.lock().values() {
            folder.close();
        }
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
