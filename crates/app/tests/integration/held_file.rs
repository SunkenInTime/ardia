use std::fs::File;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

const GIVE_UP: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Reads {
    waiting: Vec<File>,
    begun: usize,
    let_go: bool,
    gave_up: bool,
}

struct Gate {
    link: PathBuf,
    fifos: tempfile::TempDir,
    bytes: Vec<u8>,
    reads: Mutex<Reads>,
    changed: Condvar,
}

impl Gate {
    fn fifo(&self, turn: usize) -> PathBuf {
        self.fifos.path().join(turn.to_string())
    }

    fn hold_next(&self, turn: usize) {
        let fifo = self.fifo(turn);
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("a path");
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let next = self.link.with_extension("next");
        symlink(&fifo, &next).expect("a link to the next held read");
        std::fs::rename(&next, &self.link).expect("the next read is held");
    }

    fn admit_readers(&self) {
        for turn in 0.. {
            let mut reader = File::options()
                .write(true)
                .open(self.fifo(turn))
                .expect("the gate opens");
            let mut reads = self.reads.lock();
            if reads.let_go {
                let _ = reader.write_all(&self.bytes);
                return;
            }
            self.hold_next(turn + 1);
            reads.waiting.push(reader);
            reads.begun += 1;
            self.changed.notify_all();
        }
    }

    fn give_up_after(&self, limit: Duration) {
        let mut reads = self.reads.lock();
        self.changed
            .wait_while_for(&mut reads, |reads| !reads.let_go, limit);
        if !reads.let_go {
            reads.gave_up = true;
            let _ = self.serve(&mut reads);
        }
    }

    fn let_go(&self) -> std::io::Result<()> {
        let mut reads = self.reads.lock();
        if reads.let_go {
            return Ok(());
        }
        self.serve(&mut reads)
    }

    fn serve(&self, reads: &mut Reads) -> std::io::Result<()> {
        reads.let_go = true;
        self.changed.notify_all();
        let later = self.put_plain_file(&self.link);
        reads
            .waiting
            .drain(..)
            .map(|mut reader| reader.write_all(&self.bytes))
            .fold(later, Result::and)
    }

    fn put_plain_file(&self, at: &Path) -> std::io::Result<()> {
        let ready = at.with_extension("ready");
        std::fs::write(&ready, &self.bytes)?;
        std::fs::rename(&ready, at)
    }
}

pub(super) fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    result
}

pub(super) struct HeldFile {
    gate: Arc<Gate>,
    threads: Vec<(&'static str, Mutex<Receiver<()>>)>,
}

impl HeldFile {
    pub(super) fn new(dir: &Path, name: &str, bytes: impl Into<Vec<u8>>) -> Self {
        Self::giving_up_after(GIVE_UP, dir, name, bytes)
    }

    fn giving_up_after(limit: Duration, dir: &Path, name: &str, bytes: impl Into<Vec<u8>>) -> Self {
        let gate = Arc::new(Gate {
            link: dir.join(format!(".held-{name}")),
            fifos: tempfile::tempdir().expect("the held reads' own folder"),
            bytes: bytes.into(),
            reads: Mutex::default(),
            changed: Condvar::new(),
        });
        assert!(
            gate.bytes.len() <= 512,
            "a held reply must fit in one write to an empty pipe"
        );
        gate.hold_next(0);
        symlink(&gate.link, dir.join(name)).expect("the file points at its gate");
        let opener = background({
            let gate = Arc::clone(&gate);
            move || gate.admit_readers()
        });
        let stuck = background({
            let gate = Arc::clone(&gate);
            move || gate.give_up_after(limit)
        });
        Self {
            gate,
            threads: vec![
                ("FIFO opener", Mutex::new(opener)),
                ("held file watchdog", Mutex::new(stuck)),
            ],
        }
    }

    pub(super) fn wait_for_readers(&self, count: usize) {
        let mut reads = self.gate.reads.lock();
        self.gate.changed.wait_while_for(
            &mut reads,
            |reads| reads.begun < count && !reads.let_go,
            GIVE_UP,
        );
        assert!(
            reads.begun >= count,
            "{} of {count} reads of {} began",
            reads.begun,
            self.gate.link.display()
        );
    }

    pub(super) fn let_go(&self) {
        self.wait_for_readers(1);
        self.gate.let_go().expect("the held reads get the file");
        assert!(
            !self.gate.reads.lock().gave_up,
            "the test was stuck until {} was let go for it: something it ran waited on the file",
            self.gate.link.display()
        );
    }

    fn close(&mut self) -> bool {
        let _ = self.gate.let_go();
        let threads = std::mem::take(&mut self.threads);
        if threads.is_empty() {
            return true;
        }
        let last = self.gate.reads.lock().begun;
        let read_end = File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(self.gate.fifo(last));
        let replaced =
            (0..=last).all(|turn| self.gate.put_plain_file(&self.gate.fifo(turn)).is_ok());
        for (step, done) in threads {
            if let Err(error) = done.into_inner().recv_timeout(GIVE_UP) {
                assert!(
                    std::thread::panicking(),
                    "{step} did not finish during cleanup: {error}"
                );
                return false;
            }
        }
        read_end.is_ok() && replaced
    }
}

impl Drop for HeldFile {
    fn drop(&mut self) {
        let closed = self.close();
        assert!(
            closed || std::thread::panicking(),
            "failed to close the held file"
        );
    }
}

const TEXT: &[u8] =
    br#"{"v":1,"enabled":false,"deviceId":"a device id longer than one small read"}"#;

fn read_in_background(path: PathBuf) -> Receiver<Vec<u8>> {
    background(move || std::fs::read(path).expect("the held file"))
}

fn assert_whole(read: &Receiver<Vec<u8>>) {
    assert_eq!(read.recv_timeout(GIVE_UP).expect("the read ends"), TEXT);
}

#[test]
fn a_held_file_gives_every_waiting_reader_all_of_it_and_later_reads_never_wait() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.json");
    let held = HeldFile::new(dir.path(), "sync.json", TEXT);
    let reads: Vec<_> = (1..=3)
        .map(|count| {
            let read = read_in_background(path.clone());
            held.wait_for_readers(count);
            read
        })
        .collect();
    assert!(reads.iter().all(|read| read.try_recv().is_err()));
    held.let_go();
    reads.iter().for_each(assert_whole);
    assert_whole(&read_in_background(path));
}

#[test]
fn a_reader_that_found_the_gate_just_before_it_let_go_still_gets_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let held = HeldFile::new(dir.path(), "sync.json", TEXT);
    let found = held.gate.fifo(0);
    held.gate.let_go().unwrap();
    assert_whole(&read_in_background(found));
}

#[test]
fn a_reader_delayed_until_the_hold_has_closed_still_gets_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut held = HeldFile::new(dir.path(), "sync.json", TEXT);
    let first = read_in_background(dir.path().join("sync.json"));
    held.wait_for_readers(1);
    let found = [held.gate.fifo(0), held.gate.fifo(1)];
    held.let_go();
    assert_whole(&first);
    assert!(held.close());
    for delayed in found {
        assert_whole(&read_in_background(delayed));
    }
}

#[test]
fn a_dropped_held_file_frees_its_waiting_reader() {
    let dir = tempfile::tempdir().unwrap();
    let held = HeldFile::new(dir.path(), "sync.json", TEXT);
    let read = read_in_background(dir.path().join("sync.json"));
    held.wait_for_readers(1);
    drop(held);
    assert_whole(&read);
}

#[test]
fn a_held_file_nobody_reads_ends_its_threads_even_after_the_data_folder_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let mut held = HeldFile::new(dir.path(), "sync.json", TEXT);
    drop(dir);
    assert!(held.close(), "the threads waiting for a reader end");
    assert!(held.threads.is_empty());
}

#[test]
fn a_test_stuck_on_its_own_held_file_is_freed_and_then_fails() {
    let dir = tempfile::tempdir().unwrap();
    let held = HeldFile::giving_up_after(Duration::ZERO, dir.path(), "sync.json", TEXT);
    assert_whole(&read_in_background(dir.path().join("sync.json")));
    let let_go = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| held.let_go()));
    assert!(let_go.is_err(), "a hold that gave up can't pass as held");
}
