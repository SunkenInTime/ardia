use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::vault;

const DROPBOX_INFO_LIMIT: u64 = 64 * 1024;
const MAX_CANDIDATE_PATH_BYTES: usize = 4096;

fn drivefs_roots(configured: Vec<PathBuf>, default_mount: PathBuf) -> Vec<PathBuf> {
    let mut roots = configured;
    roots.retain(|root| may_be_dir(root));
    let listed = roots.iter().any(|root| std::fs::read_dir(root).is_ok());
    if !listed && vault::is_dir(&default_mount) {
        roots.push(default_mount);
    }
    roots
}

fn may_be_dir(path: &Path) -> bool {
    std::fs::metadata(path).map_or_else(
        |problem| !vault::contents::nothing_there(&problem),
        |found| found.is_dir(),
    )
}

pub(crate) fn pick_default_sync_folder<F>(roots: &[PathBuf], has_sync_data: F) -> Option<PathBuf>
where
    F: Fn(&Path) -> std::io::Result<bool>,
{
    let mut unread: Option<PathBuf> = None;
    let mut existing_folder: Option<PathBuf> = None;
    let mut fallback: Option<PathBuf> = None;
    let mut seen: HashSet<String> = HashSet::new();
    for root in roots {
        if !root.is_absolute() || !may_be_dir(root) {
            continue;
        }
        let target = root.join(vault::FOLDER_NAME);
        let dedup = normalized_dedup_key(&target);
        if !seen.insert(dedup) {
            continue;
        }
        let used = if matches!(target.try_exists(), Ok(false)) {
            root.join(vault::LEGACY_FOLDER_NAME)
        } else {
            target.clone()
        };
        match has_sync_data(&used) {
            Ok(true) => return Some(used),
            Ok(false) if vault::is_dir(root) => {}
            Ok(false) | Err(_) => {
                unread.get_or_insert(used);
            }
        }
        if existing_folder.is_none() && vault::is_dir(&target) {
            existing_folder = Some(target.clone());
        }
        if fallback.is_none() {
            fallback = Some(target);
        }
    }
    unread.or(existing_folder).or(fallback)
}

pub(crate) fn parse_dropbox_info_roots(bytes: &[u8]) -> Vec<PathBuf> {
    if bytes.len() as u64 > DROPBOX_INFO_LIMIT {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(object) = value.as_object() else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for account in ["personal", "business"] {
        if let Some(raw) = object
            .get(account)
            .and_then(|entry| entry.get("path"))
            .and_then(serde_json::Value::as_str)
            && let Some(path) = validated_cloud_root(raw)
        {
            roots.push(path);
        }
    }
    roots
}

pub(crate) fn read_dropbox_info_roots(info_path: &Path) -> Vec<PathBuf> {
    let Ok(meta) = std::fs::symlink_metadata(info_path) else {
        return Vec::new();
    };
    if !meta.file_type().is_file() || meta.len() > DROPBOX_INFO_LIMIT {
        return Vec::new();
    }
    let Ok(file) = std::fs::File::open(info_path) else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    if file
        .take(DROPBOX_INFO_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > DROPBOX_INFO_LIMIT
    {
        return Vec::new();
    }
    parse_dropbox_info_roots(&bytes)
}

pub(crate) fn google_drive_mount_candidates(raw: &str) -> Vec<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_CANDIDATE_PATH_BYTES
        || trimmed.bytes().any(|b| b < 0x20)
    {
        return Vec::new();
    }
    let bytes = trimmed.as_bytes();
    if bytes[0].is_ascii_alphabetic()
        && matches!(&bytes[1..], [] | [b':'] | [b':', b'\\'] | [b':', b'/'])
    {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        return vec![PathBuf::from(format!("{letter}:\\My Drive"))];
    }
    let Some(path) = validated_cloud_root(trimmed) else {
        return Vec::new();
    };
    let is_my_drive = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("My Drive"));
    if is_my_drive {
        vec![path]
    } else {
        vec![path.join("My Drive"), path]
    }
}

pub(crate) fn validated_cloud_root(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_CANDIDATE_PATH_BYTES
        || trimmed.bytes().any(|b| b < 0x20)
    {
        return None;
    }
    let path = PathBuf::from(trimmed);
    (path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)))
    .then_some(path)
}

fn normalized_dedup_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    } else {
        text.trim_end_matches('/').to_owned()
    }
}

pub(crate) fn is_inside(folder: &Path, root: &Path) -> bool {
    let (folder, root) = (normalized_dedup_key(folder), normalized_dedup_key(root));
    folder
        .strip_prefix(&root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

#[cfg(windows)]
pub(crate) fn discover_windows_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push = |raw: PathBuf| {
        if let Some(valid) = validated_cloud_root(&raw.to_string_lossy()) {
            candidates.push(valid);
        }
    };

    if let Ok(accounts) =
        windows_registry::CURRENT_USER.open(r"Software\Microsoft\OneDrive\Accounts")
        && let Ok(subkeys) = accounts.keys()
    {
        let mut names: Vec<String> = subkeys.collect();
        names.sort_by(|a, b| {
            let a_personal = a.eq_ignore_ascii_case("Personal");
            let b_personal = b.eq_ignore_ascii_case("Personal");
            b_personal.cmp(&a_personal).then_with(|| a.cmp(b))
        });
        for account in names {
            if let Ok(key) = accounts.open(&account)
                && let Ok(folder) = key.get_string("UserFolder")
            {
                push(PathBuf::from(folder));
            }
        }
    }
    if let Some(skydrive) = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_SkyDrive) {
        push(skydrive);
    }

    if let Some(folder) = crate::host::icloud_drive_from_registry() {
        push(folder);
    }
    let mut drivefs_found = false;
    let mut drivefs_configured = Vec::new();
    for (hive, subkey, value) in [
        (
            windows_registry::LOCAL_MACHINE,
            r"Software\Policies\Google\DriveFS",
            "DefaultMountPoint",
        ),
        (
            windows_registry::CURRENT_USER,
            r"Software\Google\DriveFS",
            "DefaultMountPoint",
        ),
        (
            windows_registry::LOCAL_MACHINE,
            r"Software\Google\DriveFS",
            "DefaultMountPoint",
        ),
        (
            windows_registry::CURRENT_USER,
            r"Software\Google\DriveFS\Share",
            "MountPoint",
        ),
    ] {
        if let Ok(key) = hive.open(subkey) {
            drivefs_found = true;
            if let Ok(mount) = key.get_string(value) {
                drivefs_configured.extend(google_drive_mount_candidates(&mount));
            }
        }
    }
    if drivefs_found {
        for root in drivefs_roots(drivefs_configured, PathBuf::from(r"G:\My Drive")) {
            push(root);
        }
    }
    if let Some(profile) = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Profile) {
        for name in ["iCloudDrive", "Dropbox", "Google Drive"] {
            let dir = profile.join(name);
            if name == "Google Drive" {
                let my_drive = dir.join("My Drive");
                if may_be_dir(&my_drive) {
                    push(my_drive);
                }
            }
            if may_be_dir(&dir) {
                push(dir);
            }
        }
    }
    for folder_id in [
        &windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData,
        &windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData,
    ] {
        if let Some(app_data) = known_folder(folder_id) {
            for root in read_dropbox_info_roots(&app_data.join("Dropbox").join("info.json")) {
                push(root);
            }
        }
    }
    candidates
}

#[cfg(windows)]
pub(crate) fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw) };
    if hr < 0 || raw.is_null() {
        return None;
    }
    let path = unsafe {
        let mut len = 0usize;
        while *raw.add(len) != 0 && len < MAX_CANDIDATE_PATH_BYTES {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw, len);
        let value = PathBuf::from(OsString::from_wide(slice));
        CoTaskMemFree(raw.cast());
        value
    };
    (!path.as_os_str().is_empty()).then_some(path)
}

#[cfg(windows)]
pub(crate) fn default_windows_sync_folder() -> Option<PathBuf> {
    let candidates = discover_windows_candidates();
    pick_default_sync_folder(&candidates, vault::has_sync_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sync_folder_that_cant_be_read_is_the_default_unless_another_one_holds_data() {
        for name in [vault::LEGACY_FOLDER_NAME, vault::FOLDER_NAME] {
            let tmp = tempfile::tempdir().unwrap();
            let (one, other) = (tmp.path().join("OneDrive"), tmp.path().join("Dropbox"));
            let (unread, readable) = (one.join(name), other.join(vault::FOLDER_NAME));
            std::fs::create_dir_all(&unread).unwrap();
            std::fs::create_dir_all(&readable).unwrap();
            for roots in [[one.clone(), other.clone()], [other, one]] {
                let pick = |holds_data: bool| {
                    pick_default_sync_folder(&roots, |folder| {
                        if folder == unread {
                            Err(std::io::Error::other("read failed"))
                        } else {
                            Ok(holds_data)
                        }
                    })
                };
                assert_eq!(pick(false).as_ref(), Some(&unread), "{roots:?}");
                assert_eq!(pick(true).as_ref(), Some(&readable), "{roots:?}");
            }
        }
    }

    #[test]
    fn a_cloud_folder_that_cant_be_looked_up_counts_as_unread_and_a_missing_one_doesnt() {
        let tmp = tempfile::tempdir().unwrap();
        let (unknown, missing, file, empty) = (
            tmp.path().join("One\0Drive"),
            tmp.path().join("Missing"),
            tmp.path().join("File"),
            tmp.path().join("Dropbox"),
        );
        std::fs::write(&file, b"").unwrap();
        std::fs::create_dir_all(empty.join(vault::FOLDER_NAME)).unwrap();
        assert!(
            std::fs::metadata(&unknown).is_err_and(|p| p.kind() != std::io::ErrorKind::NotFound)
        );
        for flip in [false, true] {
            let pick = |first: &PathBuf, holds_data: bool| {
                let mut roots = [first.clone(), empty.clone()];
                if flip {
                    roots.reverse();
                }
                pick_default_sync_folder(&roots, |folder| {
                    Ok(holds_data && folder.starts_with(&empty))
                })
            };
            let ours = |root: &PathBuf| Some(root.join(vault::FOLDER_NAME));
            assert_eq!(pick(&unknown, false), ours(&unknown), "flip {flip}");
            assert_eq!(pick(&unknown, true), ours(&empty), "flip {flip}");
            for root in [&missing, &file] {
                assert_eq!(pick(root, false), ours(&empty), "{root:?}, flip {flip}");
            }
        }
    }

    #[cfg(unix)]
    fn unlisted(folder: &Path) -> impl FnOnce() + use<> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder.to_path_buf();
        let allow = move |mode| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o311);
        move || allow(0o755)
    }

    #[cfg(windows)]
    fn unlisted(folder: &Path) -> impl FnOnce() + use<> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(folder)
            .unwrap();
        move || drop(held)
    }

    #[test]
    fn a_google_drive_mount_that_cant_be_listed_never_hides_the_usual_one() {
        use ardia_state::sync_engine::sync_core::SyncKeys;
        let tmp = tempfile::tempdir().unwrap();
        let [locked, usual, set] =
            ["H", "G", "I"].map(|drive| tmp.path().join(drive).join("My Drive"));
        for mount in [&locked, &usual, &set] {
            std::fs::create_dir_all(mount).unwrap();
        }
        let roots = |configured: &[&PathBuf]| {
            drivefs_roots(configured.iter().copied().cloned().collect(), usual.clone())
        };
        let pick = || pick_default_sync_folder(&roots(&[&locked]), vault::has_sync_data);
        assert_eq!(roots(&[&locked]), std::slice::from_ref(&locked));
        let list_again = unlisted(&locked);
        if cfg!(unix) && std::fs::read_dir(&locked).is_ok() {
            return list_again();
        }
        let (alone, beside_a_good_one) = (roots(&[&locked]), roots(&[&locked, &set]));
        let without_data = pick();
        let synced = usual.join(vault::FOLDER_NAME);
        std::fs::create_dir_all(synced.join(SyncKeys::new(&[7; 32]).chain_tag())).unwrap();
        let with_data = pick();
        list_again();
        assert_eq!(alone, [locked.clone(), usual.clone()]);
        assert_eq!(beside_a_good_one, [locked.clone(), set]);
        assert_eq!(without_data, Some(locked.join(vault::FOLDER_NAME)));
        assert_eq!(with_data, Some(synced));
    }

    #[test]
    fn an_unreadable_google_drive_mount_never_hides_the_usual_one() {
        let tmp = tempfile::tempdir().unwrap();
        let (unknown, usual, set) = (
            tmp.path().join("H\0/My Drive"),
            tmp.path().join("G/My Drive"),
            tmp.path().join("I/My Drive"),
        );
        let missing = tmp.path().join("J/My Drive");
        std::fs::create_dir_all(usual.join(vault::FOLDER_NAME)).unwrap();
        std::fs::create_dir_all(&set).unwrap();
        let roots = |configured: &[&PathBuf]| {
            drivefs_roots(configured.iter().copied().cloned().collect(), usual.clone())
        };
        for (configured, offered) in [
            (vec![], vec![&usual]),
            (vec![&missing], vec![&usual]),
            (vec![&set], vec![&set]),
            (vec![&unknown, &set], vec![&unknown, &set]),
            (vec![&unknown], vec![&unknown, &usual]),
        ] {
            assert_eq!(roots(&configured).iter().collect::<Vec<_>>(), offered);
        }
        let both = roots(&[&unknown]);
        let pick = |holds_data: bool| {
            pick_default_sync_folder(&both, |folder| Ok(holds_data && folder.starts_with(&usual)))
        };
        assert_eq!(pick(true), Some(usual.join(vault::FOLDER_NAME)));
        assert_eq!(pick(false), Some(unknown.join(vault::FOLDER_NAME)));
    }

    #[test]
    fn dropbox_info_parser_bounds_size_and_rejects_traversal_and_control_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let (onedrive, icloud, missing) = (
            tmp.path().join("OneDrive"),
            tmp.path().join("iCloudDrive"),
            tmp.path().join("Missing"),
        );
        std::fs::create_dir_all(onedrive.join(vault::FOLDER_NAME)).unwrap();
        std::fs::create_dir_all(icloud.join(vault::FOLDER_NAME)).unwrap();
        let expected = icloud.join(vault::FOLDER_NAME);
        assert_eq!(
            pick_default_sync_folder(&[missing, onedrive.clone(), icloud], |p| Ok(p == expected)),
            Some(expected)
        );
        assert_eq!(
            pick_default_sync_folder(std::slice::from_ref(&onedrive), |_| Ok(false)),
            Some(onedrive.join(vault::FOLDER_NAME))
        );

        let good = tmp.path().join("Dropbox");
        let json = serde_json::json!({
            "personal": { "path": good.to_string_lossy() },
            "business": { "path": "../escape" }
        });
        assert_eq!(
            parse_dropbox_info_roots(json.to_string().as_bytes()),
            vec![good]
        );
        assert!(parse_dropbox_info_roots(br#"{"personal":{"path":"/tmp/a/../b"}}"#).is_empty());
        assert!(
            parse_dropbox_info_roots(b"{\"personal\":{\"path\":\"/tmp/bad\\u0007\"}}").is_empty()
        );
        let oversized = vec![b' '; (DROPBOX_INFO_LIMIT + 10) as usize];
        assert!(parse_dropbox_info_roots(&oversized).is_empty());
        let info_file = tmp.path().join("info.json");
        std::fs::write(&info_file, &oversized).unwrap();
        assert!(read_dropbox_info_roots(&info_file).is_empty());

        assert_eq!(
            google_drive_mount_candidates("g"),
            vec![PathBuf::from(r"G:\My Drive")]
        );
        assert_eq!(
            google_drive_mount_candidates("H:\\"),
            vec![PathBuf::from(r"H:\My Drive")]
        );
        let gdrive = tmp.path().join("GoogleDrive");
        assert_eq!(
            google_drive_mount_candidates(&gdrive.to_string_lossy()),
            vec![gdrive.join("My Drive"), gdrive.clone()]
        );
        assert_eq!(
            google_drive_mount_candidates(&gdrive.join("My Drive").to_string_lossy()),
            vec![gdrive.join("My Drive")]
        );
        assert!(google_drive_mount_candidates("../escape").is_empty());
        assert!(google_drive_mount_candidates("G\x07").is_empty());
    }

    #[test]
    fn a_folder_is_inside_its_cloud_drive_only_when_the_whole_name_matches() {
        let root = Path::new("/Users/ann/iCloudDrive/");
        for (folder, inside) in [
            ("/Users/ann/iCloudDrive", true),
            ("/Users/ann/iCloudDrive/Ardia Sync", true),
            ("/Users/ann/iCloudDrive/Work/Ardia Sync/", true),
            ("/Users/ann/iCloudDrive 2/Ardia Sync", false),
            ("/Users/ann/Dropbox/Ardia Sync", false),
            ("/Users/ann", false),
        ] {
            assert_eq!(is_inside(Path::new(folder), root), inside, "{folder}");
        }
        let (folder, root) = (
            Path::new(r"c:\users\ann\icloudDRIVE\Ardia Sync"),
            Path::new(r"C:\Users\Ann\iCloudDrive"),
        );
        assert_eq!(is_inside(folder, root), cfg!(windows));
    }

    #[test]
    fn only_a_folder_that_fills_the_trash_leaves_removing_to_other_devices_for_a_day() {
        use crate::sync_folder::{FolderPatience, SyncFolder};
        use crate::vault::{PlainFolders, Vault};
        use ardia_state::sync_engine::Transport;
        use std::sync::Arc;
        const HOUR: i64 = 3_600_000;

        let keys = Arc::new(ardia_state::sync_engine::sync_core::SyncKeys::new(&[5; 32]));
        let patience = FolderPatience::new(Arc::default());
        let home = tempfile::tempdir().unwrap();
        let vault = || Vault::new(home.path(), keys.clone(), Arc::new(PlainFolders));
        let wait = |vault, usual| SyncFolder::new(vault, &patience).removal_wait(usual);
        assert_eq!(wait(vault(), HOUR), HOUR);
        assert_eq!(wait(vault().filling_the_trash(), HOUR), 24 * HOUR);
        assert_eq!(wait(vault().filling_the_trash(), 30 * HOUR), 30 * HOUR);
    }
}
