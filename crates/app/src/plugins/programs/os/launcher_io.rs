use std::io::{self, Read};
use std::time::Duration;

use crate::plugins::os_fs::busy::{RETRY_DELAYS_MS, may_clear};

pub const LAUNCHER_LIMIT: usize = 8192;
pub(super) static LAUNCHER_IO: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

pub fn read_bytes<R: Read>(
    mut open: impl FnMut() -> io::Result<(R, u64)>,
    mut pause: impl FnMut(Duration),
) -> io::Result<Vec<u8>> {
    let mut delays = RETRY_DELAYS_MS.into_iter();
    loop {
        let snapshot = LAUNCHER_IO.read();
        let result = open().and_then(|(reader, length)| {
            let mut bytes = Vec::with_capacity(LAUNCHER_LIMIT + 1);
            reader
                .take(LAUNCHER_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > LAUNCHER_LIMIT {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            Ok((bytes.len() as u64 == length).then_some(bytes))
        });
        drop(snapshot);
        let conflict = match result {
            Ok(Some(bytes)) => return Ok(bytes),
            Ok(None) => io::Error::other("launcher length changed while reading"),
            Err(error) if may_clear(&error) => error,
            Err(error) => return Err(error),
        };
        let Some(delay) = delays.next() else {
            return Err(conflict);
        };
        pause(Duration::from_millis(delay));
    }
}
