use ardia_import_core::{
    BookmarkNode, ImportError, MAX_INPUT_BYTES, ProfileFile, chromium_bookmarks, netscape_bookmarks,
};
use std::fs;
use std::io::Read;
use std::path::Path;

pub mod pulse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BookmarkSource {
    Chromium,
    NetscapeHtml,
}

pub enum Capped {
    Missing,
    Oversized,
    Bytes(Vec<u8>),
}

fn open_without_waiting(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    options.open(path)
}

fn not_a_file() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, "it isn't a regular file")
}

pub fn read_capped(path: &Path) -> std::io::Result<Capped> {
    let file = match open_without_waiting(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Capped::Missing),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(not_a_file());
    }
    if meta.len() > MAX_INPUT_BYTES as u64 {
        return Ok(Capped::Oversized);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    pulse::Beating(file)
        .take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Ok(Capped::Oversized);
    }
    Ok(Capped::Bytes(bytes))
}

fn profile_file(read: &Capped) -> ProfileFile<'_> {
    match read {
        Capped::Missing => ProfileFile::Missing,
        Capped::Oversized => ProfileFile::Oversized,
        Capped::Bytes(bytes) => ProfileFile::Bytes(bytes),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImportFailure {
    #[error("couldn't read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the bookmarks couldn't be read: {0}")]
    Parse(ImportError),
}

pub fn import_chromium_profile(profile_dir: &Path) -> Result<BookmarkNode, ImportFailure> {
    let bookmarks = read_capped(&profile_dir.join("Bookmarks"))?;
    let account = read_capped(&profile_dir.join("AccountBookmarks"))?;
    chromium_bookmarks(profile_file(&bookmarks), profile_file(&account))
        .map_err(ImportFailure::Parse)
}

pub fn import_bookmarks_file(
    source: BookmarkSource,
    path: &Path,
) -> Result<BookmarkNode, ImportFailure> {
    let read = match read_capped(path)? {
        Capped::Missing => {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
        }
        read => read,
    };
    let file = profile_file(&read);
    match source {
        BookmarkSource::Chromium => chromium_bookmarks(file, ProfileFile::Missing),
        BookmarkSource::NetscapeHtml => netscape_bookmarks(file),
    }
    .map_err(ImportFailure::Parse)
}

pub fn import_bookmarks_bytes(
    source: BookmarkSource,
    bytes: &[u8],
) -> Result<BookmarkNode, ImportFailure> {
    let file = if bytes.len() > MAX_INPUT_BYTES {
        ProfileFile::Oversized
    } else {
        ProfileFile::Bytes(bytes)
    };
    match source {
        BookmarkSource::Chromium => chromium_bookmarks(file, ProfileFile::Missing),
        BookmarkSource::NetscapeHtml => netscape_bookmarks(file),
    }
    .map_err(ImportFailure::Parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netscape_html_imports_folders_and_links() {
        let html = br#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
<DT><H3>Work</H3>
<DL><p><DT><A HREF="https://a.example/" ADD_DATE="1700000000">A</A></DL><p>
<DT><A HREF="https://b.example/">B</A>
</DL><p>"#;
        let tree = import_bookmarks_bytes(BookmarkSource::NetscapeHtml, html).unwrap();
        assert_eq!(tree.link_count(), 2);
    }

    #[test]
    fn missing_profiles_and_garbage_fail_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            import_chromium_profile(dir.path()),
            Err(ImportFailure::Parse(ImportError::NotFound))
        ));
        std::fs::write(dir.path().join("Bookmarks"), b"{not json").unwrap();
        assert!(matches!(
            import_chromium_profile(dir.path()),
            Err(ImportFailure::Parse(_))
        ));
        assert!(matches!(
            import_bookmarks_bytes(BookmarkSource::Chromium, &vec![b' '; MAX_INPUT_BYTES + 1]),
            Err(ImportFailure::Parse(ImportError::TooLarge))
        ));
    }

    #[cfg(unix)]
    fn within(seconds: u64, run: impl FnOnce() -> bool + Send + 'static) -> Option<bool> {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(run());
        });
        finished
            .recv_timeout(std::time::Duration::from_secs(seconds))
            .ok()
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_bookmarks_file_that_is_a_fifo_or_oversized_is_refused_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().to_path_buf();
        let fifo = std::ffi::CString::new(profile.join("Bookmarks").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let reading = profile.clone();
        assert_eq!(
            within(5, move || matches!(
                import_chromium_profile(&reading),
                Err(ImportFailure::Io(_))
            )),
            Some(true),
            "a FIFO named Bookmarks is refused at once"
        );
        std::fs::remove_file(profile.join("Bookmarks")).unwrap();
        std::fs::create_dir(profile.join("Bookmarks")).unwrap();
        assert!(matches!(
            import_chromium_profile(&profile),
            Err(ImportFailure::Io(_))
        ));
        std::fs::remove_dir(profile.join("Bookmarks")).unwrap();
        let big = std::fs::File::create(profile.join("Bookmarks")).unwrap();
        big.set_len(MAX_INPUT_BYTES as u64 + 1).unwrap();
        assert!(matches!(
            import_chromium_profile(&profile),
            Err(ImportFailure::Parse(ImportError::TooLarge))
        ));
        let account =
            std::ffi::CString::new(profile.join("AccountBookmarks").to_str().unwrap()).unwrap();
        std::fs::remove_file(profile.join("Bookmarks")).unwrap();
        std::fs::write(profile.join("Bookmarks"), br#"{"roots":{}}"#).unwrap();
        assert_eq!(unsafe { libc::mkfifo(account.as_ptr(), 0o600) }, 0);
        assert_eq!(
            within(5, move || import_chromium_profile(&profile).is_err()),
            Some(true),
            "a FIFO named AccountBookmarks is refused at once"
        );
    }
}
