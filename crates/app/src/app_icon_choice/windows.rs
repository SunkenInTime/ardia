use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use state::persistence::DataDir;
use windows::Win32::{
    Foundation::PROPERTYKEY,
    Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchIconResource},
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ, STGM_READWRITE,
            StructuredStorage::{PROPVARIANT, PVCHF_DEFAULT, PropVariantChangeType},
        },
        Variant::VT_LPWSTR,
    },
    UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, KF_FLAG_DEFAULT,
        PropertiesSystem::IPropertyStore, SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT,
        SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, ShellLink,
    },
};
use windows::core::{BSTR, GUID, HSTRING, Interface as _};

use super::PreparedIcon;
use super::taskbar::{
    default_icon_for, same_path, same_path_icase, shortcut_dirs_from, shortcut_matches,
};

const PATH_CHARS: usize = 1024;

#[derive(Default)]
enum SyncSlot {
    #[default]
    Idle,
    Running,
    NextDefault,
    NextCustom(PathBuf),
}

static SHORTCUT_SYNC: crate::control_scope::PerScope<Arc<Mutex<SyncSlot>>> =
    crate::control_scope::PerScope::new();

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) fn prepare(
    image: Arc<image::RgbaImage>,
    dir: Option<&DataDir>,
    id: &str,
) -> PreparedIcon {
    let taskbar = dir.and_then(|dir| super::taskbar::write(dir, id));
    PreparedIcon {
        image,
        taskbar_failed: dir.is_some() && taskbar.is_none(),
        taskbar,
    }
}

pub(super) fn show_on_taskbar(file: Option<PathBuf>, custom: bool) {
    gpui_platform::windows_use_taskbar_icon_file(file.clone());
    if cfg!(test) || super::super::is_scratch() {
        return;
    }
    let next = match (file, custom) {
        (Some(path), _) => SyncSlot::NextCustom(path),
        (None, true) => return,
        (None, false) => SyncSlot::NextDefault,
    };
    let sync = SHORTCUT_SYNC.with(|sync| Arc::clone(sync));
    let starts = {
        let mut slot = sync.lock().unwrap_or_else(|e| e.into_inner());
        matches!(std::mem::replace(&mut *slot, next), SyncSlot::Idle)
    };
    if !starts {
        return;
    }
    let worker = Arc::clone(&sync);
    let started =
        crate::counted::utility_under("ardia-shortcut-icon", crate::counted::token(), move || {
            let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
            loop {
                let target = {
                    let mut slot = worker.lock().unwrap_or_else(|e| e.into_inner());
                    match std::mem::replace(&mut *slot, SyncSlot::Running) {
                        SyncSlot::NextDefault => None,
                        SyncSlot::NextCustom(path) => Some(path),
                        SyncSlot::Running | SyncSlot::Idle => {
                            *slot = SyncSlot::Idle;
                            return;
                        }
                    }
                };
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    if let Ok(exe) = std::env::current_exe() {
                        let dirs = shortcut_dirs_from(
                            known_folder(&FOLDERID_Programs),
                            known_folder(&FOLDERID_RoamingAppData),
                            known_folder(&FOLDERID_Desktop),
                        );
                        sync_shortcuts_in(
                            &dirs,
                            crate::shell::WINDOWS_APP_ID,
                            &exe,
                            target.as_deref(),
                            true,
                        );
                    }
                }))
                .inspect_err(|_| log::error!("[app-icon] syncing shortcut icons crashed"));
            }
        });
    if let Err(problem) = started {
        log::warn!("[app-icon] couldn't start shortcut icon sync: {problem}");
        *sync.lock().unwrap_or_else(|e| e.into_inner()) = SyncSlot::Idle;
    }
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    unsafe {
        let folder = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(folder.as_wide()));
        CoTaskMemFree(Some(folder.0.cast()));
        Some(path)
    }
}

fn sync_shortcuts_in(
    dirs: &[PathBuf],
    app_id: &str,
    executable: &Path,
    icon: Option<&Path>,
    notify: bool,
) -> usize {
    let target_icon = icon.map_or_else(|| default_icon_for(executable), Path::to_path_buf);
    let mut updated = 0usize;
    let mut stack: Vec<(PathBuf, u8)> = dirs.iter().cloned().map(|d| (d, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if depth < 3
                && entry
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink())
            {
                stack.push((path, depth + 1));
                continue;
            }
            let is_lnk = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            if !is_lnk {
                continue;
            }
            match update_shortcut_icon(&path, app_id, executable, &target_icon, icon.is_some()) {
                Ok(true) => {
                    updated += 1;
                    if notify {
                        let wide = HSTRING::from(path.as_os_str());
                        let ptr = Some(wide.as_ptr().cast());
                        unsafe {
                            SHChangeNotify(
                                SHCNE_UPDATEITEM,
                                SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                                ptr,
                                None,
                            );
                        }
                    }
                }
                Ok(false) => {}
                Err(e) => log::debug!("[app-icon] couldn't update {}: {e}", path.display()),
            }
        }
    }
    if updated > 0 && notify {
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED,
                SHCNF_IDLIST | SHCNF_FLUSHNOWAIT,
                None,
                None,
            )
        };
    }
    updated
}

fn read_wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&u| u == 0).unwrap_or(buf.len())])
}

fn read_property_text(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let text = BSTR::try_from(&unsafe { store.GetValue(key) }.ok()?)
        .ok()?
        .to_string();
    (!text.is_empty()).then_some(text)
}

fn lpstr_variant(text: &str) -> windows::core::Result<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    let src = PROPVARIANT::from(text);
    unsafe { PropVariantChangeType(&mut value, &src, PVCHF_DEFAULT, VT_LPWSTR) }?;
    Ok(value)
}

fn update_shortcut_icon(
    path: &Path,
    app_id: &str,
    executable: &Path,
    target_icon: &Path,
    custom_icon: bool,
) -> windows::core::Result<bool> {
    let path_wide = HSTRING::from(path.as_os_str());
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    unsafe { link.cast::<IPersistFile>()?.Load(&path_wide, STGM_READ) }?;
    let store: IPropertyStore = link.cast()?;
    let mut buf = [0u16; PATH_CHARS];
    let target = unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0) }
        .ok()
        .map(|()| read_wide(&buf))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let id = read_property_text(&store, &PKEY_AppUserModel_ID);
    if !shortcut_matches(id.as_deref(), target.as_deref(), app_id, executable) {
        return Ok(false);
    }
    let mut icon_index = 0i32;
    let current = unsafe { link.GetIconLocation(&mut buf, &mut icon_index) }
        .ok()
        .map(|()| read_wide(&buf))
        .unwrap_or_default();
    let target_text = target_icon.to_string_lossy();
    let expected_relaunch = format!("{target_text},0");
    let relaunch = read_property_text(&store, &PKEY_AppUserModel_RelaunchIconResource);
    let icon_ok = icon_index == 0 && same_path(Path::new(&current), target_icon);
    let relaunch_ok = relaunch
        .as_deref()
        .is_none_or(|s| custom_icon && same_path_icase(s, &expected_relaunch));
    if icon_ok && relaunch_ok {
        return Ok(false);
    }
    let writable: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let persist: IPersistFile = writable.cast()?;
    unsafe {
        persist.Load(&path_wide, STGM_READWRITE)?;
        writable.SetIconLocation(&HSTRING::from(target_icon.as_os_str()), 0)?;
    }
    if relaunch.is_some() {
        let wstore: IPropertyStore = writable.cast()?;
        let val = if custom_icon {
            lpstr_variant(&expected_relaunch)?
        } else {
            PROPVARIANT::default()
        };
        unsafe {
            wstore.SetValue(&PKEY_AppUserModel_RelaunchIconResource, &val)?;
            wstore.Commit()?;
        }
    }
    unsafe { persist.Save(&path_wide, true) }?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_shortcut(
        path: &Path,
        target: &Path,
        icon: &Path,
        app_id: Option<&str>,
        relaunch_icon: Option<&str>,
    ) {
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe {
            link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
            link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)
                .unwrap();
        }
        if app_id.is_some() || relaunch_icon.is_some() {
            let store: IPropertyStore = link.cast().unwrap();
            if let Some(app_id) = app_id {
                let value = lpstr_variant(app_id).unwrap();
                unsafe { store.SetValue(&PKEY_AppUserModel_ID, &value) }.unwrap();
            }
            if let Some(relaunch_icon) = relaunch_icon {
                let value = lpstr_variant(relaunch_icon).unwrap();
                unsafe { store.SetValue(&PKEY_AppUserModel_RelaunchIconResource, &value) }.unwrap();
            }
            unsafe { store.Commit() }.unwrap();
        }
        unsafe {
            link.cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(path.as_os_str()), true)
        }
        .unwrap();
    }

    fn read_shortcut(path: &Path) -> (String, i32, Option<String>, Option<String>) {
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe {
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
        }
        .unwrap();
        let mut icon_buf = [0u16; PATH_CHARS];
        let mut icon_index = -1i32;
        unsafe { link.GetIconLocation(&mut icon_buf, &mut icon_index) }.unwrap();
        let store: IPropertyStore = link.cast().unwrap();
        (
            read_wide(&icon_buf),
            icon_index,
            read_property_text(&store, &PKEY_AppUserModel_ID),
            read_property_text(&store, &PKEY_AppUserModel_RelaunchIconResource),
        )
    }

    #[test]
    fn picking_and_resetting_an_icon_updates_only_ardia_shortcuts() {
        let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        let root = tempfile::tempdir().unwrap();
        let app_dir = root.path().join("app");
        let start_menu = root.path().join("start_menu");
        let start_sub = start_menu.join("Browsers");
        let taskbar = root.path().join("taskbar");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&start_sub).unwrap();
        std::fs::create_dir_all(&taskbar).unwrap();

        let exe = app_dir.join("Ardia.exe");
        let default_ico = app_dir.join("Ardia.ico");
        let other_exe = app_dir.join("Other.exe");
        let other_ico = app_dir.join("Other.ico");
        let picked_ico = root.path().join("app-icon-midnight-flat.ico");
        for file in [&exe, &default_ico, &other_exe, &other_ico, &picked_ico] {
            std::fs::write(file, b"x").unwrap();
        }

        let start_lnk = start_sub.join("Ardia.lnk");
        let pinned_lnk = taskbar.join("Ardia.lnk");
        let target_only_lnk = taskbar.join("ArdiaDirect.lnk");
        let foreign_lnk = taskbar.join("Other.lnk");

        create_shortcut(&start_lnk, &exe, &default_ico, Some("Ardia.Browser"), None);
        create_shortcut(
            &pinned_lnk,
            &exe,
            &default_ico,
            Some("Ardia.Browser"),
            Some(&format!("{},0", default_ico.display())),
        );
        create_shortcut(&target_only_lnk, &exe, &default_ico, None, None);
        create_shortcut(
            &foreign_lnk,
            &other_exe,
            &other_ico,
            Some("Other.App"),
            None,
        );

        let dirs = [start_menu, taskbar];
        let updated = sync_shortcuts_in(&dirs, "Ardia.Browser", &exe, Some(&picked_ico), false);
        assert_eq!(updated, 3);

        let (start_icon, start_idx, start_id, start_relaunch) = read_shortcut(&start_lnk);
        assert!(same_path_icase(&start_icon, &picked_ico.to_string_lossy()));
        assert_eq!(start_idx, 0);
        assert_eq!(start_id.as_deref(), Some("Ardia.Browser"));
        assert_eq!(start_relaunch, None);

        let (pinned_icon, pinned_idx, pinned_id, pinned_relaunch) = read_shortcut(&pinned_lnk);
        assert!(same_path_icase(&pinned_icon, &picked_ico.to_string_lossy()));
        assert_eq!(pinned_idx, 0);
        assert_eq!(pinned_id.as_deref(), Some("Ardia.Browser"));
        assert!(same_path_icase(
            pinned_relaunch.as_deref().unwrap(),
            &format!("{},0", picked_ico.display())
        ));

        let (direct_icon, direct_idx, _, _) = read_shortcut(&target_only_lnk);
        assert!(same_path_icase(&direct_icon, &picked_ico.to_string_lossy()));
        assert_eq!(direct_idx, 0);

        let (foreign_icon, foreign_idx, foreign_id, _) = read_shortcut(&foreign_lnk);
        assert!(same_path_icase(&foreign_icon, &other_ico.to_string_lossy()));
        assert_eq!(foreign_idx, 0);
        assert_eq!(foreign_id.as_deref(), Some("Other.App"));

        let second = sync_shortcuts_in(&dirs, "Ardia.Browser", &exe, Some(&picked_ico), false);
        assert_eq!(second, 0);

        let reset = sync_shortcuts_in(&dirs, "Ardia.Browser", &exe, None, false);
        assert_eq!(reset, 3);
        let (reset_start_icon, _, _, _) = read_shortcut(&start_lnk);
        assert!(same_path_icase(
            &reset_start_icon,
            &default_ico.to_string_lossy()
        ));
        let (reset_pinned_icon, _, _, reset_pinned_relaunch) = read_shortcut(&pinned_lnk);
        assert!(same_path_icase(
            &reset_pinned_icon,
            &default_ico.to_string_lossy()
        ));
        assert_eq!(reset_pinned_relaunch, None);
    }
}
