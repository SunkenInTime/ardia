#![cfg(all(unix, target_env = "gnu"))]

use state::sync_engine::sync_core::{SyncKeys, new_file_id};
use std::cell::Cell;
use std::sync::Arc;
use sync::store::durable::{RealFs, write_atomic};
use sync::vault::{PlainFolders, Vault};

thread_local! {
    static FAIL_WRITABLE_FLUSHES: Cell<usize> = const { Cell::new(0) };
}

#[unsafe(no_mangle)]
extern "C" fn fsync(fd: libc::c_int) -> libc::c_int {
    let mut found: libc::stat = unsafe { std::mem::zeroed() };
    let file = unsafe { libc::fstat(fd, &mut found) } == 0
        && found.st_mode & libc::S_IFMT == libc::S_IFREG;
    if file {
        if unsafe { libc::fcntl(fd, libc::F_GETFL) } & libc::O_ACCMODE == libc::O_RDONLY {
            unsafe { *libc::__errno_location() = libc::EACCES };
            return -1;
        }
        let remaining = FAIL_WRITABLE_FLUSHES.get();
        if remaining > 0 {
            FAIL_WRITABLE_FLUSHES.set(remaining - 1);
            unsafe { *libc::__errno_location() = libc::EIO };
            return -1;
        }
    }
    unsafe { libc::syscall(libc::SYS_fsync, fd) as libc::c_int }
}

#[test]
fn a_stored_file_is_saved_on_a_share_that_refuses_to_flush_a_read_only_handle() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state");
    write_atomic(&RealFs, folder.path(), "state", b"saved").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"saved");

    FAIL_WRITABLE_FLUSHES.set(1);
    let error = write_atomic(&RealFs, folder.path(), "state", b"replacement").unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::EIO));
    assert_eq!(std::fs::read(path).unwrap(), b"saved");
}

#[test]
fn a_record_is_saved_on_a_share_that_refuses_to_flush_a_read_only_handle() {
    for failures in 0..=2 {
        let folder = tempfile::tempdir().unwrap();
        let keys = Arc::new(SyncKeys::new(&[7; 32]));
        let vault = Vault::new(folder.path(), keys, Arc::new(PlainFolders));
        vault.create_chain().unwrap();
        let id = new_file_id().unwrap();

        FAIL_WRITABLE_FLUSHES.set(failures);
        let result = vault.write_with_id("app", b"{}", &id);
        assert_eq!(FAIL_WRITABLE_FLUSHES.get(), 0);
        let saved = vault.read_scope("app", &Default::default()).unwrap();
        if failures == 2 {
            assert!(result.is_err());
            assert!(saved.files.is_empty());
        } else {
            assert_eq!(result, Ok(()));
            assert_eq!(saved.files, [(id, "{}".to_owned())]);
        }
    }
}
