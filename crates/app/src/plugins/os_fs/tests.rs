use super::*;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[cfg(windows)]
#[test]
fn win32_verbatim_and_unc_paths_strip_their_prefix() {
    assert_eq!(
        strip_verbatim_str(r"\\?\C:\Users\me\plugin"),
        r"C:\Users\me\plugin"
    );
    assert_eq!(
        strip_verbatim_str(r"\\?\UNC\server\share\plugin"),
        r"\\server\share\plugin"
    );
}

#[test]
fn this_process_is_live_since_now() {
    assert!(process_live_since(std::process::id(), now_secs()));
}

#[test]
fn a_holder_is_known_by_its_start_and_not_by_the_wall_clock() {
    let me = std::process::id();
    let token = process_start_token(me).expect("this process has a start token");
    assert_eq!(
        process_start_token(me),
        Some(token.clone()),
        "the token is stable"
    );
    assert!(holder_still_running(me, Some(&token)));
    assert!(
        holder_still_running(me, None),
        "a file with no token trusts a live pid"
    );
    assert!(
        !holder_still_running(me, Some("1.000000")),
        "a reused pid with another start is not the holder"
    );
    assert!(!holder_still_running(u32::MAX - 7, None));
    assert_eq!(
        parse_holder(&holder_text(me)),
        Some((me, Some(token.as_str())))
    );
    assert_eq!(parse_holder("42\n"), Some((42, None)));
    assert_eq!(parse_holder("0 1"), None);
    assert_eq!(parse_holder("42 1 2"), None);
    assert_eq!(parse_holder(""), None);
}

#[test]
fn a_pid_of_zero_or_one_that_never_existed_is_not_live() {
    assert!(!process_live_since(0, now_secs()));
    assert!(!process_live_since(u32::MAX - 7, now_secs()));
}

#[test]
fn an_exited_child_no_longer_counts_as_live() {
    let mut child = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
    } else {
        std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
    }
    .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(!process_live_since(pid, now_secs()));
}

#[test]
fn a_second_lock_on_the_same_file_waits_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".lock");
    let open = || {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap()
    };
    let held = FileLock::acquire(open()).expect("first lock");
    assert!(matches!(FileLock::try_acquire(open()), TryLock::Busy(_)));
    drop(held);
    assert!(matches!(FileLock::try_acquire(open()), TryLock::Held(_)));
}

#[test]
fn a_pointer_swaps_reads_back_and_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(pointer::read(&folder, "current"), None);
    assert!(pointer::swap(&folder, "current", "1.0.0-abc"));
    assert_eq!(
        pointer::read(&folder, "current").as_deref(),
        Some("1.0.0-abc")
    );
    assert!(pointer::swap(&folder, "current", "2.0.0-def"));
    assert_eq!(
        pointer::read(&folder, "current").as_deref(),
        Some("2.0.0-def")
    );
    assert!(pointer::remove(&folder, "current"));
    assert_eq!(pointer::read(&folder, "current"), None);
    assert!(!pointer::remove(&folder, "current"));
}

#[cfg(unix)]
#[test]
fn removing_a_pointer_checks_the_link_even_when_the_target_is_not_text() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let entry = folder.join("launcher");
    for byte in 1..=u8::MAX {
        let bytes = [b'a', byte, b'b'];
        std::os::unix::fs::symlink(OsStr::from_bytes(&bytes), &entry).unwrap();
        assert_eq!(
            pointer::read(folder, "launcher").as_deref(),
            std::str::from_utf8(&bytes).ok()
        );
        assert!(pointer::remove(folder, "launcher"));
    }
    std::fs::write(&entry, "other").unwrap();
    assert!(!pointer::remove(folder, "launcher"));
    assert_eq!(std::fs::read(&entry).unwrap(), b"other");
}

#[cfg(unix)]
#[test]
fn a_pointer_publish_never_overwrites_an_entry_that_appears_during_staging() {
    for existing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let handle = ::fs::atomic::open_dir_no_follow(folder).unwrap();
        let entry = folder.join("current");
        if existing {
            assert!(pointer::swap(folder, "current", "old"));
        }
        let outcome = pointer::replace_at(&handle, "current", b"new", None, || {
            if existing {
                std::fs::remove_file(&entry).unwrap();
            }
            std::fs::write(&entry, b"other").unwrap();
        });
        assert_ne!(outcome, Swapped::Done);
        assert_eq!(std::fs::read(entry).unwrap(), b"other");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    }
}

#[cfg(windows)]
#[test]
fn a_pointer_changes_in_one_step_and_never_leaves_its_name() {
    use crate::plugins::beneath::{Folder, file_identity};

    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let folder = Folder::open(&root).unwrap();
    let identity = || file_identity(&folder.open_regular("current").unwrap()).unwrap();
    assert!(pointer::swap(&root, "current", "1.0.0-abc"));
    let first = identity();
    for version in ["22.100.2000-longer", "3.0.0"] {
        assert!(pointer::swap(&root, "current", version));
        assert_eq!(pointer::read(&root, "current").as_deref(), Some(version));
        assert_eq!(identity(), first, "the file under the name stays the same");
        let length = std::fs::metadata(root.join("current")).unwrap().len();
        assert_eq!(length, 256, "the file keeps its length");
    }
    let entry = root.join("current");
    let before = std::fs::read(&entry).unwrap();
    let changed = platform::rewrite(
        &folder,
        "current",
        b"4.0.0\r\n",
        |_| Ok(true),
        || {
            assert_eq!(std::fs::read(&entry).unwrap(), before);
            Ok(())
        },
    );
    assert!(changed.unwrap());
    assert_eq!(std::fs::read(&entry).unwrap(), b"4.0.0\r\n");
    assert_eq!(folder.all_names().unwrap(), ["current"]);
}

#[cfg(windows)]
#[test]
fn a_reader_never_puts_two_versions_together() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const UPDATES: usize = 4000;
    const READS: usize = 100;
    const MOST_UPDATES: usize = 100_000;
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let versions = [("1", 40), ("2", 90), ("3", 64)].map(|(digit, length)| digit.repeat(length));
    assert!(pointer::swap(&root, "current", &versions[0]));
    let updating = AtomicBool::new(true);
    let reads = [(); 4].map(|()| AtomicUsize::new(0));
    let all_read = || {
        reads
            .iter()
            .all(|reads| reads.load(Ordering::Acquire) >= READS)
    };
    let torn = std::thread::scope(|scope| {
        let readers = reads.each_ref().map(|reads| {
            let (root, versions, updating) = (&root, &versions, &updating);
            scope.spawn(move || {
                let mut torn = Vec::new();
                while updating.load(Ordering::Acquire) {
                    let read = pointer::read(root, "current");
                    reads.fetch_add(1, Ordering::Release);
                    if !read.as_ref().is_some_and(|read| versions.contains(read)) {
                        torn.push(read);
                    }
                }
                torn
            })
        });
        let swapped = (1..=MOST_UPDATES)
            .take_while(|update| *update <= UPDATES || !all_read())
            .all(|update| pointer::swap(&root, "current", &versions[update % 3]));
        let read_during_updates = all_read();
        updating.store(false, Ordering::Release);
        assert!(swapped);
        assert!(read_during_updates, "a reader hardly read: {reads:?}");
        readers.map(|reader| reader.join().unwrap()).concat()
    });
    assert!(
        torn.is_empty(),
        "{} torn reads, first {:?}",
        torn.len(),
        torn[0]
    );
}

#[cfg(windows)]
#[test]
fn a_pointer_that_cant_change_in_one_step_is_still_replaced() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    assert!(pointer::swap(&root, "current", "1.0.0"));
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(root.join("current"))
        .unwrap();
    assert!(pointer::swap(&root, "current", "2.0.0"));
    drop(held);
    assert_eq!(pointer::read(&root, "current").as_deref(), Some("2.0.0"));
    std::fs::hard_link(root.join("current"), root.join("another")).unwrap();
    assert!(pointer::swap(&root, "current", "3.0.0"));
    assert_eq!(pointer::read(&root, "current").as_deref(), Some("3.0.0"));
    assert_eq!(pointer::read(&root, "another").as_deref(), Some("2.0.0"));
}

#[test]
fn a_pointer_never_replaces_a_real_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::create_dir(folder.join("current")).unwrap();
    assert!(!pointer::swap(&folder, "current", "1.0.0"));
    assert!(folder.join("current").is_dir());
    assert!(!pointer::remove(&folder, "current"));
}
