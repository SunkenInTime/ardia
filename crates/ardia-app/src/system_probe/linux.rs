use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::platform::linux_login::{
    linux_autostart_dir, linux_is_flatpak, linux_login_executable, linux_login_item_in,
    linux_set_open_at_login_in,
};
use crate::system_probe::{LoginItem, is_login_item_isolated};

pub use crate::platform::browser_settings::{
    app_version, is_default_browser, make_default_browser,
};

pub fn settings_can_change_system() -> bool {
    !is_login_item_isolated() && !is_flatpak() && browser_installed()
}

fn browser_installed() -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".local/share")));
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let entry = Path::new("applications").join(crate::system_setup::desktop_id(None));
    home.into_iter()
        .chain(std::env::split_paths(&dirs))
        .any(|dir| dir.is_absolute() && dir.join(&entry).is_file())
        && std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| {
                crate::platform::linux_login::is_executable_file(&dir.join("xdg-settings"))
            })
        })
}

pub fn login_item_supported() -> bool {
    !is_flatpak()
}

fn is_flatpak() -> bool {
    static IN_FLATPAK: OnceLock<bool> = OnceLock::new();
    *IN_FLATPAK.get_or_init(|| {
        linux_is_flatpak(
            std::env::var_os("FLATPAK_ID").as_deref(),
            Path::new("/.flatpak-info").exists(),
        )
    })
}

fn autostart_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME");
    let home = std::env::var_os("HOME");
    linux_autostart_dir(xdg.as_deref(), home.as_deref())
}

fn resolved_executable() -> Option<PathBuf> {
    let appimage = std::env::var_os("APPIMAGE");
    let current = std::env::current_exe().ok();
    linux_login_executable(appimage.as_deref(), current.as_deref())
}

pub fn login_item() -> LoginItem {
    if is_login_item_isolated() || is_flatpak() {
        return LoginItem::NotRegistered;
    }
    let Some(dir) = autostart_dir() else {
        return LoginItem::NotRegistered;
    };
    let Some(exe) = resolved_executable() else {
        return LoginItem::NotFound;
    };
    linux_login_item_in(&dir, &exe)
}

pub fn set_open_at_login(on: bool) -> bool {
    if is_flatpak() {
        log::info!("open-at-login: unsupported inside Flatpak");
        return false;
    }
    if is_login_item_isolated() {
        log::info!("open-at-login: refused in a scratch data-dir instance");
        return false;
    }
    let Some(dir) = autostart_dir() else {
        log::warn!("open-at-login: no XDG_CONFIG_HOME or HOME available");
        return false;
    };
    if !on {
        return linux_set_open_at_login_in(&dir, Path::new(""), false);
    }
    let Some(exe) = resolved_executable() else {
        log::warn!("open-at-login: couldn't resolve current executable");
        return false;
    };
    linux_set_open_at_login_in(&dir, &exe, true)
}

#[test]
fn a_flatpak_neither_offers_nor_changes_the_default_browser() {
    crate::platform::browser_settings::check_browser_settings(
        "flatpak",
        Some(("FLATPAK_ID", "dev.ardia.Ardia")),
    );
}

#[test]
fn the_default_browser_needs_a_desktop_entry_and_xdg_settings() {
    crate::platform::browser_settings::check_browser_settings("missing-entry", None);
    crate::platform::browser_settings::check_browser_settings("missing-tool", None);
}
