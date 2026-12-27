use std::path::{Path, PathBuf};

use super::{
    MAX_CANDIDATE_PATH_BYTES, drivefs_roots, google_drive_mount_candidates, may_be_dir,
    pick_default_sync_folder, read_dropbox_info_roots, validated_cloud_root,
};
use crate::vault;

pub(super) fn normalized_dedup_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn discover_windows_candidates() -> Vec<PathBuf> {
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

pub(crate) fn default_windows_sync_folder() -> Option<PathBuf> {
    let candidates = discover_windows_candidates();
    pick_default_sync_folder(&candidates, vault::has_sync_data)
}
