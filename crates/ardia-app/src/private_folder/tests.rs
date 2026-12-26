#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
#[cfg(unix)]
use std::path::Path;

use super::ensure;

#[cfg(unix)]
const UMASK_CASE: &str = "ARDIA_PRIVATE_FOLDER_UMASK_CASE";

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

#[cfg(unix)]
fn real_temp() -> (tempfile::TempDir, std::path::PathBuf) {
    let root = crate::test_folders::tempdir().unwrap();
    let real = std::fs::canonicalize(root.path()).unwrap();
    (root, real)
}

#[test]
#[cfg(unix)]
fn under_umask_case() {
    let Some(mask) = std::env::var(UMASK_CASE)
        .ok()
        .and_then(|mask| u32::from_str_radix(&mask, 8).ok())
    else {
        return;
    };
    unsafe { libc::umask(mask as libc::mode_t) };
    let (_root, real) = real_temp();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
    let fresh = real.join("share/ardia-gpui");
    ensure(&fresh).unwrap();
    assert_eq!(mode(&fresh), 0o700);
    assert_eq!(mode(&real.join("share")), 0o755 & !mask);
    let data = ardia_state::persistence::DataDir::new(&fresh);
    data.write_atomic("session.json", b"{}").unwrap();
    assert_eq!(mode(&fresh.join("session.json")), 0o600);
    let nested = real.join("state-parent/state");
    ardia_state::persistence::DataDir::new(&nested)
        .write_atomic("session.json", b"{}")
        .unwrap();
    assert_eq!(mode(&nested), 0o700);
    assert_eq!(mode(&real.join("state-parent")), 0o755 & !mask);
    let earlier = real.join("earlier");
    std::fs::create_dir(&earlier).unwrap();
    assert_eq!(mode(&earlier), 0o777 & !mask);
    ensure(&earlier).unwrap();
    assert_eq!(mode(&earlier), 0o700);
}

#[test]
#[cfg(unix)]
fn the_data_folder_and_session_are_private_under_umask_0002_and_0000() {
    for mask in ["0002", "0000"] {
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "private_folder::tests::under_umask_case",
                "--test-threads=1",
            ])
            .env(UMASK_CASE, mask)
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&ran.stdout).into_owned()
            + &String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "umask {mask}: {report}");
        assert!(report.contains("1 passed"), "umask {mask}: {report}");
    }
}

#[test]
#[cfg(unix)]
fn an_owned_data_folder_left_open_by_an_older_ardia_is_tightened() {
    let (_root, real) = real_temp();
    let dir = real.join("ardia-gpui");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    ensure(&dir).unwrap();
    assert_eq!(mode(&dir), 0o700);
    ensure(&dir).unwrap();
    assert_eq!(mode(&dir), 0o700);
}

#[test]
#[cfg(unix)]
fn a_linked_data_folder_is_left_for_the_safety_checks_to_refuse() {
    let (_root, real) = real_temp();
    let target = real.join("real");
    std::fs::create_dir(&target).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o777)).unwrap();
    let link = real.join("ardia-gpui");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    for named in [link.clone(), link.join(""), link.join(".")] {
        ensure(&named).unwrap();
        assert_eq!(mode(&target), 0o777, "{}", named.display());
    }
}

#[test]
#[cfg(unix)]
fn a_folder_reached_through_a_link_others_can_swap_is_left_alone() {
    let (_root, real) = real_temp();
    let mine = real.join("mine");
    crate::test_folders::create_dir_all(&mine).unwrap();
    let target = mine.join("ardia-gpui");
    std::fs::create_dir(&target).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o775)).unwrap();
    let shared = real.join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    std::os::unix::fs::symlink(&mine, shared.join("alias")).unwrap();
    ensure(&shared.join("alias/ardia-gpui")).unwrap();
    assert_eq!(mode(&target), 0o775);
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
    ensure(&shared.join("alias/ardia-gpui")).unwrap();
    assert_eq!(mode(&target), 0o700);
}

#[test]
#[cfg(unix)]
fn a_folder_under_an_ancestor_others_can_swap_is_left_alone() {
    let (_root, real) = real_temp();
    let shared = real.join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    let dir = shared.join("ardia-gpui");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    ensure(&dir).unwrap();
    assert_eq!(mode(&dir), 0o775);
}

#[test]
fn a_missing_folder_is_made_with_its_parents_and_an_existing_one_keeps_its_files() {
    let root = crate::test_folders::tempdir().unwrap();
    let dir = root.path().join("share/ardia-gpui");
    ensure(&dir).unwrap();
    assert!(dir.is_dir());
    std::fs::write(dir.join("session.json"), b"{}").unwrap();
    ensure(&dir).unwrap();
    assert_eq!(std::fs::read(dir.join("session.json")).unwrap(), b"{}");
}
