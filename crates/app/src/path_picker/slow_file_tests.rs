use super::{read_picked, write_picked};
use futures::FutureExt;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

const GIVE_UP: Duration = Duration::from_secs(5);

pub(crate) fn finish<T>(step: &str, future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(GIVE_UP, future)
                .await
                .unwrap_or_else(|_| panic!("timed out after {GIVE_UP:?} waiting for {step}"))
        })
}

thread_local! {
    static HOLDS: RefCell<HashMap<PathBuf, mpsc::Receiver<()>>> = RefCell::default();
}

pub(super) fn on_schedule(path: &Path) -> impl FnOnce() -> Result<(), String> + use<> {
    let held = HOLDS.with_borrow_mut(|holds| holds.remove(path));
    move || {
        if let Some(held) = held {
            held.recv_timeout(GIVE_UP).map_err(|error| {
                format!("waiting for the test to release the picked file: {error}")
            })?;
        }
        Ok(())
    }
}

pub(crate) struct SlowFile {
    folder: tempfile::TempDir,
}

impl SlowFile {
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.folder.path().join("slow")
    }

    pub(crate) fn hold(&self) -> mpsc::Sender<()> {
        let (release, held) = mpsc::channel();
        let previous = HOLDS.with_borrow_mut(|holds| holds.insert(self.path(), held));
        assert!(
            previous.is_none(),
            "the previous file operation was never scheduled"
        );
        release
    }

    pub(crate) fn scheduled(&self) -> bool {
        HOLDS.with_borrow(|holds| !holds.contains_key(&self.path()))
    }

    pub(crate) fn contents(&self) -> String {
        std::fs::read_to_string(self.path()).unwrap()
    }
}

impl Drop for SlowFile {
    fn drop(&mut self) {
        HOLDS.with_borrow_mut(|holds| holds.remove(&self.path()));
    }
}

#[test]
fn a_file_that_cannot_be_used_is_reported() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("missing").join("file");
    assert!(
        finish(
            "write to missing folder",
            write_picked(missing.clone(), "text".into())
        )
        .is_err()
    );
    assert!(
        finish(
            "read of missing file",
            read_picked(missing, |text| Ok(text.to_owned()))
        )
        .is_err()
    );
    let file = folder.path().join("file");
    assert_eq!(
        finish(
            "write to regular file",
            write_picked(file.clone(), "text".into())
        ),
        Ok(file.clone())
    );
    assert_eq!(
        finish(
            "read of regular file",
            read_picked(file, |text| Ok(text.to_owned()))
        ),
        Ok("text".to_owned())
    );
}

#[test]
fn a_slow_drive_never_holds_the_thread_that_writes_to_it() {
    let file = SlowFile::new();
    let release = file.hold();
    let mut writing = std::pin::pin!(write_picked(file.path(), "text".into()));
    assert_eq!(writing.as_mut().now_or_never(), None);
    assert!(file.scheduled(), "the write was never scheduled");
    release
        .send(())
        .expect("the write waited for the slow drive");
    assert_eq!(finish("slow write", writing), Ok(file.path()));
    assert_eq!(file.contents(), "text");
}

#[test]
fn a_second_export_to_the_same_file_waits_for_the_first() {
    let file = SlowFile::new();
    let first_release = file.hold();
    let mut first = std::pin::pin!(write_picked(file.path(), "first".into()));
    assert_eq!(first.as_mut().now_or_never(), None);
    assert!(file.scheduled(), "the first export was never scheduled");
    let second_release = file.hold();
    let mut second = std::pin::pin!(write_picked(file.path(), "second".into()));
    assert_eq!(second.as_mut().now_or_never(), None);
    assert!(
        !file.scheduled(),
        "the second export started while the first was held"
    );
    first_release.send(()).expect("release first export");
    assert_eq!(finish("first export", first), Ok(file.path()));
    assert_eq!(file.contents(), "first");
    assert_eq!(second.as_mut().now_or_never(), None);
    assert!(
        file.scheduled(),
        "the second export did not start after the first"
    );
    second_release.send(()).expect("release second export");
    assert_eq!(finish("second export", second), Ok(file.path()));
    assert_eq!(file.contents(), "second");
}
