use super::super::{Bin, Places};
use super::{launcher_target, path_entry, read_launcher_bytes};
use crate::plugins::beneath::Folder;
use crate::plugins::os_fs::strip_verbatim_str;
use windows::core::HRESULT;
use windows_registry::{CURRENT_USER, Key, Transaction, Type, Value};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

const OWNER: &str = "ProgramPath";

fn value(key: &Key, name: &str) -> windows_registry::Result<Option<Value>> {
    match key.get_value(name) {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND) => Ok(None),
        Err(e) => Err(e),
    }
}

fn update(bin: &str, linked: bool) -> anyhow::Result<bool> {
    let transaction = Transaction::new()?;
    let open = |key: &str| {
        CURRENT_USER
            .options()
            .transaction(&transaction)
            .read()
            .write()
            .create()
            .open(key)
    };
    let changed = edit(
        &open(r"Software\Ardia")?,
        &open("Environment")?,
        bin,
        linked,
    )?;
    transaction.commit()?;
    Ok(changed)
}

fn edit(app: &Key, environment: &Key, bin: &str, linked: bool) -> anyhow::Result<bool> {
    let owner = value(app, OWNER)?.map(String::try_from).transpose()?;
    let owned = owner.as_deref() == Some(bin);
    if !owned && !linked {
        return Ok(false);
    }
    let old = value(environment, "Path")?;
    let kind = old.as_ref().map_or(Type::ExpandString, Value::ty);
    let path = old.map(String::try_from).transpose()?.unwrap_or_default();
    if path.contains('\0') || bin.contains([';', '"', '%']) {
        anyhow::bail!("the folder or PATH contains unsupported characters");
    }
    let next = path_entry::change(&path, bin, owned, linked, kind == Type::ExpandString);
    if let Some(next) = &next {
        let mut value = Value::from(next.as_str());
        value.set_ty(kind);
        environment.set_value("Path", &value)?;
    }
    if linked && next.is_some() {
        app.set_string(OWNER, bin)?;
    } else if owned && (!linked || !path.split(';').any(|entry| entry == bin)) {
        app.remove_value(OWNER)?;
    }
    Ok(next.is_some())
}

pub fn sync_path(places: &Places, bin: &Bin, linked: bool) -> Result<(), String> {
    if cfg!(test) || places.confined.is_some() {
        return Ok(());
    }
    if !linked && has_launchers(bin) {
        return Ok(());
    }
    let path = strip_verbatim_str(bin.path.to_str().ok_or("invalid program folder")?);
    if update(&path, linked).map_err(|e| format!("Couldn't update your Windows PATH: {e}"))? {
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                windows_sys::w!("Environment") as isize,
                SMTO_ABORTIFHUNG,
                250,
                std::ptr::null_mut(),
            );
        }
    }
    Ok(())
}

fn has_launchers(bin: &Bin) -> bool {
    let Some(data) = bin.path.parent() else {
        return true;
    };
    let Ok(files) = Folder::open(&bin.path).and_then(|folder| folder.all_names()) else {
        return true;
    };
    files
        .iter()
        .filter(|file| file.ends_with(".cmd"))
        .any(|file| {
            let entry = bin.path.join(file);
            let Ok(bytes) = read_launcher_bytes(&entry) else {
                return true;
            };
            ["Programs", crate::plugins::v3::programs::STORE]
                .iter()
                .any(|store| launcher_target(&entry, &data.join(store), &bytes).is_some())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_changes_preserve_raw_values_and_only_remove_our_entry() {
        let transaction = Transaction::new().unwrap();
        let scratch = CURRENT_USER
            .options()
            .transaction(&transaction)
            .read()
            .write()
            .create()
            .open(format!(r"Software\ArdiaTest-{}", uuid::Uuid::new_v4()))
            .unwrap();
        let bin = r"C:\Users\Zoë\AppData\Local\Ardia\bin";
        let sync = |linked| edit(&scratch, &scratch, bin, linked);
        let path = || scratch.get_string("Path").unwrap();
        for ty in [Type::String, Type::ExpandString] {
            let mut initial = Value::from(r"%USERPROFILE%\tools;;C:\Other");
            initial.set_ty(ty);
            scratch.set_value("Path", &initial).unwrap();
            assert!(sync(true).unwrap());
            assert!(!sync(true).unwrap());
            assert_eq!(path(), format!(r"%USERPROFILE%\tools;;C:\Other;{bin}"));
            assert_eq!(scratch.get_type("Path").unwrap(), ty);
            assert!(sync(false).unwrap());
            assert_eq!(scratch.get_value("Path").unwrap(), initial);
            assert!(value(&scratch, OWNER).unwrap().is_none());
        }
        scratch.set_string("Path", bin).unwrap();
        assert!(!sync(true).unwrap());
        assert!(!sync(false).unwrap());
        assert_eq!(path(), bin);
        scratch.set_u32("Path", 7).unwrap();
        assert!(sync(true).is_err());
        assert_eq!(scratch.get_u32("Path").unwrap(), 7);
    }

    #[test]
    fn incomplete_scans_keep_the_account_path() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = crate::plugins::programs::tests::scratch();
        let mut bin = Bin::open(&s.places, true).unwrap();
        let entry = bin.entry("tool");
        std::fs::write(&entry, "@echo other").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&entry)
            .unwrap();
        assert!(has_launchers(&bin));
        drop(held);
        assert!(!has_launchers(&bin));
        bin.path = entry;
        assert!(has_launchers(&bin));
    }

    #[test]
    fn cleanup_counts_both_stores_but_ignores_unrelated_batch_files() {
        use crate::plugins::programs::{
            tests::{install_version, scratch},
            withdraw,
        };
        let mut s = scratch();
        install_version(&s, "kit", "1", &["kit"]).unwrap();
        s.places = crate::plugins::v3::programs::v3_places(s.places);
        install_version(&s, "tool", "1", &["tool"]).unwrap();
        let bin = Bin::open(&s.places, false).unwrap();
        assert!(has_launchers(&bin));
        withdraw("tool", &s.places, false);
        assert!(has_launchers(&bin));
        s.places.store = s.root.join("Programs");
        withdraw("kit", &s.places, false);
        std::fs::write(bin.entry("other"), "@echo other").unwrap();
        assert!(!has_launchers(&bin));
    }
}
