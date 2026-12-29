use super::*;

pub(super) fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

#[cfg(unix)]
fn opened_to_change_its_time(folder: &Path) -> File {
    File::open(folder).unwrap()
}

#[cfg(windows)]
fn opened_to_change_its_time(folder: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    File::options()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)
        .unwrap()
}

pub(super) fn folder_made(folder: &Path, made: SystemTime) {
    let folder = opened_to_change_its_time(folder);
    folder.set_modified(made).unwrap();
}

fn put_aside_at(dir: &DataDir, stamp: &str, session: &[u8], made: SystemTime) {
    let session = put_aside(dir, stamp, session);
    folder_made(session.parent().unwrap(), made);
}

fn reopened(dir: &DataDir) -> String {
    assert!(prepare(dir, JUST_SET_ASIDE).unwrap());
    String::from_utf8(saved_session(dir).unwrap()).unwrap()
}

#[test]
fn an_older_folder_with_a_higher_name_never_wins() {
    for (jump, older, newer, seconds_between) in [
        (
            "daylight saving ended",
            "20261025-023000",
            "20261025-021000",
            2_400,
        ),
        (
            "Tokyo to New York",
            "20261222-100000",
            "20261221-210500",
            3_900,
        ),
    ] {
        let (_folder, dir) = data_dir();
        put_aside_at(&dir, newer, b"the last session", at(seconds_between));
        put_aside_at(&dir, older, b"an older session", at(0));
        assert_eq!(reopened(&dir), "the last session", "{jump}");
    }
}

#[test]
fn the_name_decides_between_folders_of_the_same_moment() {
    let (_folder, dir) = data_dir();
    put_aside_at(&dir, "20261222-081501", b"higher name", at(0));
    put_aside_at(&dir, "20261222-081500", b"lower name", at(0));
    assert_eq!(reopened(&dir), "higher name");
}

#[test]
fn an_old_session_someone_put_back_by_hand_still_comes_back() {
    let (_folder, dir) = data_dir();
    put_aside_at(&dir, "20261222-081500", b"an empty session", at(100));
    let restored = put_aside(&dir, "20261222-091500", b"put back by hand");
    let file = File::options().write(true).open(&restored).unwrap();
    file.set_modified(at(0)).unwrap();
    folder_made(restored.parent().unwrap(), at(200));
    assert_eq!(reopened(&dir), "put back by hand");
}

#[test]
fn a_second_set_aside_is_noticed_even_with_an_earlier_time_and_name() {
    let (_folder, dir) = data_dir();
    put_aside_at(&dir, "20261222-081500", b"first", at(100));
    assert_eq!(reopened(&dir), "first");
    dir.remove(SESSION).unwrap();
    put_aside_at(&dir, "20261222-071500", b"second", at(0));
    assert!(!prepare(&dir, UNFINISHED).unwrap());
    assert!(!dir.exists(SESSION));
}
