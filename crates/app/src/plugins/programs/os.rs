pub(super) use crate::platform::program_layout::{
    TELL_TERMINALS, USES_BROWSER_LAUNCHER, program_dirs,
};
pub use imp::*;

use super::Swapped;

#[cfg(unix)]
pub(super) use crate::platform::ardia_launcher;

#[cfg(any(windows, test))]
pub mod cmd;

#[cfg(unix)]
#[path = "os/platform/unix.rs"]
mod imp;

#[cfg(windows)]
mod runner;

#[cfg(windows)]
#[path = "os/platform/windows.rs"]
mod imp;

#[cfg(test)]
mod tests {
    use super::cmd::{LAUNCHER_IO, read_bytes};
    use std::io::{self, Read};

    #[test]
    fn launcher_read_excludes_transactions_from_open_through_close() {
        struct Reader;

        impl Read for Reader {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                assert!(LAUNCHER_IO.try_write().is_none());
                Ok(0)
            }
        }

        impl Drop for Reader {
            fn drop(&mut self) {
                assert!(LAUNCHER_IO.try_write().is_none());
            }
        }

        let bytes = read_bytes(
            || {
                assert!(LAUNCHER_IO.try_write().is_none());
                Ok((Reader, 0))
            },
            |_| panic!(),
        )
        .unwrap();
        assert!(bytes.is_empty());
    }
}
