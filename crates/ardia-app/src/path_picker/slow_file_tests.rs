use super::{read_picked, write_picked};
use futures::executor::block_on;

#[test]
fn a_file_that_cannot_be_used_is_reported() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("missing").join("file");
    assert!(block_on(write_picked(missing.clone(), "text".into())).is_err());
    assert!(block_on(read_picked(missing, |text| Ok(text.to_owned()))).is_err());
    let file = folder.path().join("file");
    assert_eq!(
        block_on(write_picked(file.clone(), "text".into())),
        Ok(file.clone())
    );
    assert_eq!(
        block_on(read_picked(file, |text| Ok(text.to_owned()))),
        Ok("text".to_owned())
    );
}

#[cfg(unix)]
#[test]
fn a_slow_drive_never_holds_the_thread_that_writes_to_it() {
    use futures::FutureExt;
    let mut file = SlowFile::empty();
    let mut writing = std::pin::pin!(write_picked(file.path(), "text".into()));
    assert_eq!(writing.as_mut().now_or_never(), None);
    let path = file.path();
    assert_eq!(file.answer(), "text");
    assert_eq!(block_on(writing), Ok(path));
}

#[cfg(unix)]
#[test]
fn a_second_export_to_the_same_file_waits_for_the_first() {
    use futures::FutureExt;
    let mut file = SlowFile::empty();
    let path = file.path();
    let mut first = std::pin::pin!(write_picked(path.clone(), "first".into()));
    let mut second = std::pin::pin!(write_picked(path.clone(), "second".into()));
    assert_eq!(first.as_mut().now_or_never(), None);
    assert_eq!(second.as_mut().now_or_never(), None);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(file.answer(), "first");
    assert_eq!(block_on(first), Ok(path.clone()));
    let read = std::thread::spawn({
        let path = path.clone();
        move || std::fs::read_to_string(path).unwrap()
    });
    assert_eq!(block_on(second), Ok(path));
    assert_eq!(read.join().unwrap(), "second");
}

#[cfg(unix)]
pub(crate) use slow::SlowFile;

#[cfg(unix)]
mod slow {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    const GIVES_UP_AFTER: Duration = Duration::from_secs(3);

    pub(crate) struct SlowFile {
        path: PathBuf,
        answers: mpsc::Sender<()>,
        other_end: Option<JoinHandle<(bool, String)>>,
        _folder: tempfile::TempDir,
    }

    impl SlowFile {
        fn new(other_end: impl FnOnce(&Path) -> String + Send + 'static) -> SlowFile {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("slow");
            let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            let (answers, asked) = mpsc::channel();
            let pipe = path.clone();
            SlowFile {
                path,
                answers,
                other_end: Some(std::thread::spawn(move || {
                    let in_time = asked.recv_timeout(GIVES_UP_AFTER).is_ok();
                    (in_time, other_end(&pipe))
                })),
                _folder: folder,
            }
        }

        pub(crate) fn holding(text: &'static str) -> SlowFile {
            SlowFile::new(move |pipe| {
                std::fs::write(pipe, text).unwrap();
                String::new()
            })
        }

        pub(crate) fn empty() -> SlowFile {
            SlowFile::new(|pipe| std::fs::read_to_string(pipe).unwrap())
        }

        pub(crate) fn path(&self) -> PathBuf {
            self.path.clone()
        }

        pub(crate) fn answer(&mut self) -> String {
            let _ = self.answers.send(());
            let (in_time, text) = self.other_end.take().unwrap().join().unwrap();
            assert!(in_time, "the main thread waited for the file");
            text
        }
    }
}
