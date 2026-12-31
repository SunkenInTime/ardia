use std::path::{Path, PathBuf};

use crate::cloud_folders::platform::known_folder;
use crate::cloud_folders::{is_inside, validated_cloud_root};
use crate::host::format_windows_os_version;

pub(crate) fn os_label() -> Option<String> {
    let key = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok();
    let build = key
        .as_ref()
        .and_then(|k| k.get_string("CurrentBuildNumber").ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let display = key
        .as_ref()
        .and_then(|k| k.get_string("DisplayVersion").ok());
    Some(format_windows_os_version(build, display.as_deref()))
}

pub(crate) fn machine_id() -> Option<String> {
    let key = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Cryptography")
        .ok()?;
    key.get_string("MachineGuid").ok()
}

pub(crate) fn ordinary_default_folder() -> Option<std::path::PathBuf> {
    crate::cloud_folders::platform::default_windows_sync_folder()
}

pub(crate) fn icloud_drive_from_registry() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER
        .open(r"Software\Apple Inc.\Internet Services\iCloudDrive")
        .ok()?;
    key.get_string("Path").ok().map(PathBuf::from)
}

pub(crate) fn removing_fills_the_trash(folder: &Path) -> bool {
    let profile = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Profile);
    let usual = profile.map(|profile| profile.join("iCloudDrive"));
    let found = icloud_drive_from_registry().into_iter().chain(usual);
    found
        .filter_map(|root| validated_cloud_root(&root.to_string_lossy()))
        .any(|root| is_inside(folder, &root))
}

pub(crate) fn computer_name() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::{
        COMPUTER_NAME_FORMAT, ComputerNameDnsHostname, ComputerNamePhysicalNetBIOS,
        GetComputerNameExW,
    };

    fn query(format: COMPUTER_NAME_FORMAT) -> Option<String> {
        let mut len = 0u32;
        let _ = unsafe { GetComputerNameExW(format, std::ptr::null_mut(), &mut len) };
        if len == 0 || len > 1024 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let mut cap = len;
        if unsafe { GetComputerNameExW(format, buf.as_mut_ptr(), &mut cap) } == 0 {
            return None;
        }
        let text = String::from_utf16_lossy(&buf[..(cap as usize).min(buf.len())]);
        let trimmed = text.trim_end_matches('\0').trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    query(ComputerNameDnsHostname).or_else(|| query(ComputerNamePhysicalNetBIOS))
}
