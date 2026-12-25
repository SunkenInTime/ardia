use super::*;

#[cfg(unix)]
use std::os::unix::fs::{symlink as link_folder, symlink as link_file};
#[cfg(windows)]
use std::os::windows::fs::{symlink_dir as link_folder, symlink_file as link_file};

fn refused(dir: &DataDir) {
    assert!(!prepare(dir, JUST_SET_ASIDE).unwrap());
    assert!(!dir.exists(SESSION) && !dir.exists(TRIED));
}

#[test]
fn a_linked_session_is_refused() {
    let (_folder, dir) = data_dir();
    put_aside(&dir, "20251231-235959", b"older");
    let elsewhere = dir.root().join("elsewhere.json");
    fs::write(&elsewhere, SAVED).unwrap();
    let aside = put_aside(&dir, STAMP, b"");
    fs::remove_file(&aside).unwrap();
    link_file(&elsewhere, &aside).unwrap();
    refused(&dir);
}

#[test]
fn a_linked_timestamp_folder_is_refused() {
    let (_folder, dir) = data_dir();
    let (_other, outside) = data_dir();
    put_aside(&outside, STAMP, SAVED.as_bytes());
    fs::create_dir(dir.root().join(RECOVERY_FOLDER)).unwrap();
    link_folder(
        outside.root().join(RECOVERY_FOLDER).join(STAMP),
        dir.root().join(RECOVERY_FOLDER).join(STAMP),
    )
    .unwrap();
    refused(&dir);
}

#[test]
fn a_linked_recovery_folder_is_refused() {
    let (_folder, dir) = data_dir();
    let (_other, outside) = data_dir();
    put_aside(&outside, STAMP, SAVED.as_bytes());
    link_folder(
        outside.root().join(RECOVERY_FOLDER),
        dir.root().join(RECOVERY_FOLDER),
    )
    .unwrap();
    refused(&dir);
}
