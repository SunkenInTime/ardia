pub(super) use crate::platform::program_layout::{USES_BROWSER_LAUNCHER, program_dirs};
pub use imp::*;

use super::Swapped;

#[cfg(unix)]
pub(super) use crate::platform::ardia_launcher;

#[cfg(windows)]
pub mod account;
#[cfg(any(windows, test))]
pub mod cmd;
#[cfg(windows)]
pub mod companion;
#[cfg(any(windows, test))]
pub mod launcher_io;
#[cfg(any(windows, test))]
mod path_entry;

pub(super) fn publish(
    bin: &super::Bin,
    program: &super::Program,
    places: &super::Places,
) -> Result<(), String> {
    if !sync_companion(&bin.path, &program.name, Some(program.path.as_bytes())) {
        return Err(format!(
            "Couldn't publish the launcher for {}",
            program.name
        ));
    }
    sync_path(places, bin, true)
}

pub(super) fn cleanup(places: &super::Places, bin: &super::Bin) {
    if let Err(error) = sync_path(places, bin, false) {
        log::warn!("{error}");
    }
}

#[cfg(unix)]
#[path = "os/platform/unix.rs"]
mod imp;

#[cfg(windows)]
#[path = "os/platform/windows.rs"]
mod imp;

#[cfg(test)]
mod tests {
    use super::launcher_io::{LAUNCHER_IO, read_bytes};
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
