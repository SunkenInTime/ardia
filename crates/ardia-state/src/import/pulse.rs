use std::cell::RefCell;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Default)]
pub struct Pulse {
    beats: AtomicU64,
    stop: AtomicBool,
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Pulse>>> = const { RefCell::new(None) };
}

impl Pulse {
    pub fn during<R>(self: &Arc<Self>, read: impl FnOnce() -> R) -> R {
        let outer = CURRENT.replace(Some(Arc::clone(self)));
        let found = read();
        CURRENT.set(outer);
        found
    }

    pub fn beats(&self) -> u64 {
        self.beats.load(Ordering::Acquire)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }
}

pub fn beat() {
    CURRENT.with_borrow(|current| {
        if let Some(pulse) = current {
            pulse.beats.fetch_add(1, Ordering::Release);
        }
    });
}

pub fn stopped() -> bool {
    CURRENT.with_borrow(|current| {
        current
            .as_ref()
            .is_some_and(|pulse| pulse.stop.load(Ordering::Acquire))
    })
}

pub struct Beating<R>(pub R);

impl<R: Read> Read for Beating<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if stopped() {
            return Err(std::io::Error::other("nobody waits for this read"));
        }
        let most = into.len().min(CHUNK_BYTES);
        let read = self.0.read(&mut into[..most])?;
        beat();
        Ok(read)
    }
}

pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let opened = File::open(path);
    beat();
    let mut bytes = Vec::new();
    Beating(opened?).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_read_beats_for_every_chunk_and_ends_once_nobody_waits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("data");
        let whole = vec![7u8; CHUNK_BYTES * 20];
        std::fs::write(&file, &whole).unwrap();

        let pulse = Arc::new(Pulse::default());
        assert_eq!(pulse.during(|| read(&file)).unwrap(), whole);
        assert!(pulse.beats() >= 20, "{} beats", pulse.beats());

        pulse.stop();
        assert!(pulse.during(|| read(&file)).is_err());
        assert_eq!(read(&file).unwrap(), whole, "a read nobody times goes on");
    }
}
