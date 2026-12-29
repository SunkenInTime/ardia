use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    DUPLICATE_CLOSE_SOURCE, DUPLICATE_HANDLE_OPTIONS, DUPLICATE_SAME_ACCESS, DuplicateHandle,
    HANDLE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::process::EngineProcess;

pub fn give_to_engine(engine: &EngineProcess, handle: BorrowedHandle<'_>) -> io::Result<u64> {
    let given = duplicate(
        unsafe { GetCurrentProcess() },
        handle.as_raw_handle(),
        engine.child.as_raw_handle(),
        DUPLICATE_SAME_ACCESS,
    )?;
    u64::try_from(given.addr()).map_err(io::Error::other)
}

pub fn take_from_engine(engine: &EngineProcess, value: u64) -> io::Result<OwnedHandle> {
    let handle = real_handle(value).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the engine named a handle no process can own",
        )
    })?;
    let taken = duplicate(
        engine.child.as_raw_handle(),
        handle,
        unsafe { GetCurrentProcess() },
        DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE,
    )?;
    Ok(unsafe { OwnedHandle::from_raw_handle(taken) })
}

fn real_handle(value: u64) -> Option<HANDLE> {
    let value = i32::try_from(value).ok().filter(|&value| value > 0)?;
    usize::try_from(value)
        .ok()
        .map(std::ptr::without_provenance_mut)
}

fn duplicate(
    from: HANDLE,
    handle: HANDLE,
    to: HANDLE,
    options: DUPLICATE_HANDLE_OPTIONS,
) -> io::Result<HANDLE> {
    let mut copy: HANDLE = null_mut();
    if unsafe { DuplicateHandle(from, handle, to, &mut copy, 0, 0, options) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pseudo_handle_from_the_engine_is_never_duplicated() {
        for pseudo in 1..=12u64 {
            assert_eq!(real_handle(pseudo.wrapping_neg()), None);
            assert_eq!(real_handle(u64::from(u32::MAX) + 1 - pseudo), None);
        }
        assert_eq!(real_handle(0), None);
        assert_eq!(real_handle(u64::MAX / 2), None);
        assert_eq!(
            real_handle(0x1234).map(|handle| handle.addr()),
            Some(0x1234)
        );
    }
}
