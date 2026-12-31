use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};

use parking_lot::Mutex;
use zeroize::Zeroizing;

use super::GIVE_UP;
use crate::sync_engine::keys::KeyStore;

thread_local! {
    static HOLDS: RefCell<HashMap<PathBuf, Hold>> = RefCell::default();
}

pub(crate) struct Hold {
    reading: Sender<()>,
    released: Receiver<()>,
}

pub(crate) struct HeldKey {
    dir: PathBuf,
    reading: Receiver<()>,
    release: Sender<()>,
}

impl HeldKey {
    pub(crate) fn new(dir: &Path) -> Self {
        let (tell_reading, reading) = channel();
        let (release, released) = channel();
        let hold = Hold {
            reading: tell_reading,
            released,
        };
        let earlier = HOLDS.with_borrow_mut(|holds| holds.insert(dir.to_path_buf(), hold));
        assert!(earlier.is_none(), "the sync key is already held");
        Self {
            dir: dir.to_path_buf(),
            reading,
            release,
        }
    }

    pub(crate) fn once_read(self) -> WaitingReader {
        self.reading
            .recv_timeout(GIVE_UP)
            .expect("nothing read the sync key");
        WaitingReader(self)
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        drop(take(&self.dir));
    }
}

pub(crate) struct WaitingReader(HeldKey);

impl WaitingReader {
    pub(crate) fn hand_over(self) {
        self.0.release.send(()).expect("the waiting read");
    }
}

struct HeldKeyStore {
    keys: Box<dyn KeyStore>,
    hold: Mutex<Option<Hold>>,
}

impl HeldKeyStore {
    fn wait(&self) -> Result<(), String> {
        let Some(hold) = self.hold.lock().take() else {
            return Ok(());
        };
        let _ = hold.reading.send(());
        match hold.released.recv_timeout(GIVE_UP) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => Ok(()),
            Err(RecvTimeoutError::Timeout) => Err("the test never let go of the sync key".into()),
        }
    }
}

impl KeyStore for HeldKeyStore {
    fn lookup(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        self.wait()?;
        self.keys.lookup(account)
    }

    fn load(&self, account: &str) -> Option<Zeroizing<Vec<u8>>> {
        self.wait().ok()?;
        self.keys.load(account)
    }

    fn save(&self, secret: &[u8], account: &str) -> bool {
        self.keys.save(secret, account)
    }

    fn delete(&self, account: &str) {
        self.keys.delete(account);
    }

    fn reachable(&self, account: &str) -> bool {
        self.keys.reachable(account)
    }
}

pub(crate) fn take(dir: &Path) -> Option<Hold> {
    HOLDS.with_borrow_mut(|holds| holds.remove(dir))
}

pub(crate) fn holding(keys: Box<dyn KeyStore>, hold: Option<Hold>) -> Box<dyn KeyStore> {
    if hold.is_none() {
        return keys;
    }
    Box::new(HeldKeyStore {
        keys,
        hold: Mutex::new(hold),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_engine::keys::FileKeyStore;

    const KEY: [u8; 32] = [7; 32];

    fn read_held(dir: &Path) -> (WaitingReader, Receiver<Option<Zeroizing<Vec<u8>>>>) {
        let files = FileKeyStore::new(dir);
        assert!(files.save(&KEY, "dev"));
        let key = HeldKey::new(dir);
        let keys = holding(Box::new(files), take(dir));
        let (send, read) = channel();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let _ = send.send(keys.load("dev"));
            }
        });
        let waiting = key.once_read();
        assert!(read.try_recv().is_err(), "the first read waits for the key");
        (waiting, read)
    }

    fn assert_both_read(read: &Receiver<Option<Zeroizing<Vec<u8>>>>) {
        for turn in ["held", "later"] {
            let key = read.recv_timeout(GIVE_UP).expect(turn).expect("a key");
            assert_eq!(key.as_slice(), KEY, "{turn}");
        }
    }

    #[test]
    fn a_held_key_waits_for_its_reader_and_later_reads_never_wait() {
        let dir = tempfile::tempdir().expect("data dir");
        let (waiting, read) = read_held(dir.path());
        waiting.hand_over();
        assert_both_read(&read);
    }

    #[test]
    fn a_dropped_held_key_frees_its_waiting_reader() {
        let dir = tempfile::tempdir().expect("data dir");
        let (waiting, read) = read_held(dir.path());
        drop(waiting);
        assert_both_read(&read);
    }

    #[test]
    fn a_held_key_nobody_read_holds_nothing_once_it_is_dropped() {
        let dir = tempfile::tempdir().expect("data dir");
        drop(HeldKey::new(dir.path()));
        assert!(take(dir.path()).is_none());
    }
}
