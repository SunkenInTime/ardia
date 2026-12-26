use std::io;
use std::time::Duration;

use windows_sys::Wdk::Storage::FileSystem as nt;
use windows_sys::Win32::Foundation as win;
use windows_sys::Win32::Storage::FileSystem as fs;

use super::{Folder, absent, contents};
use crate::swaps::{Swaps, once_swapped};

const PROBE_SHARING: u32 = fs::FILE_SHARE_READ | fs::FILE_SHARE_DELETE;

struct Reading<'a, P> {
    folder: &'a Folder,
    name: &'a str,
    pause: P,
}

impl<P: FnMut(Duration)> Swaps for Reading<'_, P> {
    type Found = std::fs::File;

    fn open(&mut self) -> io::Result<Option<Self::Found>> {
        absent(self.folder.open_regular(self.name))
    }

    fn names(&mut self) -> io::Result<Vec<String>> {
        self.folder.names()
    }

    fn is_held(&mut self, staged: &str) -> bool {
        self.folder.is_held(staged)
    }

    fn pause(&mut self, wait: Duration) {
        (self.pause)(wait);
    }
}

impl Folder {
    pub fn read_bounded(&self, name: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        self.read_once_swapped(name, limit, std::thread::sleep)
    }

    pub fn read_in_one_step(&self, name: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        self.open_once_swapped(name, std::thread::sleep)?
            .map(|file| contents_in_one_step(&file, limit))
            .transpose()
    }

    fn read_once_swapped(
        &self,
        name: &str,
        limit: usize,
        pause: impl FnMut(Duration),
    ) -> io::Result<Option<Vec<u8>>> {
        self.open_once_swapped(name, pause)?
            .map(|file| contents(file, limit))
            .transpose()
    }

    fn open_once_swapped(
        &self,
        name: &str,
        pause: impl FnMut(Duration),
    ) -> io::Result<Option<std::fs::File>> {
        let folder = self;
        once_swapped(
            name,
            &mut Reading {
                folder,
                name,
                pause,
            },
        )
    }

    fn is_held(&self, staged: &str) -> bool {
        let alone = self.open_entry_shared(
            staged,
            fs::FILE_GENERIC_READ,
            nt::FILE_OPEN,
            nt::FILE_NON_DIRECTORY_FILE,
            PROBE_SHARING,
        );
        alone.is_err_and(|error| {
            error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(win::ERROR_SHARING_VIOLATION as i32)
        })
    }
}

fn contents_in_one_step(file: &std::fs::File, limit: usize) -> io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;

    let mut data = vec![0; limit.saturating_add(1)];
    let length = file.seek_read(&mut data, 0)?;
    if length > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    data.truncate(length);
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn folder(dir: &tempfile::TempDir) -> Folder {
        Folder::open(&std::fs::canonicalize(dir.path()).unwrap()).unwrap()
    }

    fn staged(folder: &Folder) -> (String, std::fs::File) {
        let name = crate::swaps::staged_name("current", 1);
        let access = fs::FILE_GENERIC_WRITE | fs::DELETE;
        let file = folder
            .entry(&name, access, nt::FILE_CREATE, nt::FILE_NON_DIRECTORY_FILE)
            .unwrap();
        (name, file)
    }

    #[test]
    fn a_name_missing_during_its_swap_is_read_once_the_swap_ends() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        let (name, file) = staged(&folder);
        let swap = RefCell::new(Some(file));
        let pauses = Cell::new(0);
        let read = folder
            .read_once_swapped("current", 64, |_| {
                pauses.set(pauses.get() + 1);
                if pauses.get() == 3 {
                    std::fs::write(dir.path().join(&name), b"2.0.0").unwrap();
                    drop(swap.take());
                    folder.rename(&name, "current").unwrap();
                }
            })
            .unwrap();
        assert_eq!(read.as_deref(), Some(&b"2.0.0"[..]));
        assert_eq!(pauses.get(), 3);
    }

    #[test]
    fn a_missing_name_is_missing_at_once_unless_a_swap_runs() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        folder.replace("other", b"1.0.0").unwrap();
        let read = folder.read_once_swapped("current", 64, |_| panic!("nothing to wait for"));
        assert!(read.unwrap().is_none());
        drop(staged(&folder));
        let read = folder.read_once_swapped("current", 64, |_| panic!("its writer is gone"));
        assert!(read.unwrap().is_none());
    }

    #[test]
    fn readers_that_look_at_a_leftover_together_dont_take_each_other_for_its_writer() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        let (name, writer) = staged(&folder);
        assert!(folder.is_held(&name));
        drop(writer);
        let _other_reader = folder
            .open_entry_shared(
                &name,
                fs::FILE_GENERIC_READ,
                nt::FILE_OPEN,
                nt::FILE_NON_DIRECTORY_FILE,
                PROBE_SHARING,
            )
            .unwrap();
        assert!(!folder.is_held(&name));
        folder.delete_regular(&name).unwrap();
    }

    #[test]
    fn a_file_read_in_one_step_is_whole_up_to_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        let text = b"22.100.2000-".repeat(8);
        for length in [0, 1, 33, 64] {
            folder.replace("current", &text[..length]).unwrap();
            let read = folder.read_in_one_step("current", 64).unwrap();
            assert_eq!(read.as_deref(), Some(&text[..length]));
        }
        folder.replace("current", &text[..65]).unwrap();
        let refused = folder.read_in_one_step("current", 64).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::FileTooLarge);
        assert!(folder.read_in_one_step("previous", 64).unwrap().is_none());
    }

    #[test]
    fn a_missing_name_never_waits_for_another_files_swap() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        let _swap = staged(&folder);
        let read = folder.read_once_swapped("previous", 64, |_| panic!("not its swap"));
        assert!(read.unwrap().is_none());
    }

    #[test]
    fn a_swap_that_never_ends_is_waited_for_a_quarter_second() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(&dir);
        let _swap = staged(&folder);
        let waited = Cell::new(Duration::ZERO);
        let read = folder.read_once_swapped("current", 64, |pause| {
            waited.set(waited.get() + pause);
        });
        assert!(read.unwrap().is_none());
        assert_eq!(waited.get(), Duration::from_millis(255));
    }
}
