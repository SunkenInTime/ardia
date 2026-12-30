use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    CSIDL_DESKTOP, IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
    SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
};
use windows_core::{BSTR, Interface};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::Trashed;

pub fn move_to_trash(path: &Path) -> Trashed {
    if !path.is_absolute() || std::fs::symlink_metadata(path).is_err() {
        return Trashed::NotMoved;
    }
    let owned = path.to_path_buf();
    let carried = crate::counted::carried();
    let recycled = std::thread::Builder::new()
        .name("move-to-trash".into())
        .spawn(move || {
            let _counting = carried.enter();
            super::recycle::recycle(&owned)
        })
        .ok()
        .and_then(|worker| worker.join().ok())
        .flatten();
    match recycled {
        Some(landed) if std::fs::symlink_metadata(path).is_err() => Trashed::Moved { landed },
        _ => Trashed::NotMoved,
    }
}

pub fn open_file(path: &Path) -> super::Opening {
    open_file_with(path, shell_open)
}

pub(super) fn open_file_with(
    path: &Path,
    dispatch: impl FnOnce(&BSTR) -> windows_core::Result<()> + Send + 'static,
) -> super::Opening {
    let (answer, answered) = futures::channel::oneshot::channel();
    let owned = path.to_path_buf();
    let started = crate::counted::thread_under("open-file", crate::counted::token(), move || {
        let _ = answer.send(open_target(&owned, dispatch));
    });
    if started.is_err() {
        return Box::pin(std::future::ready(false));
    }
    Box::pin(async move { answered.await.unwrap_or(false) })
}

pub(super) fn open(path: &Path) -> bool {
    let owned = path.to_path_buf();
    crate::counted::thread_under("open-link", crate::counted::token(), move || {
        if !open_target(&owned, shell_open) {
            log::info!("the desktop couldn't open an external link");
        }
    })
    .is_ok()
}

fn open_target(path: &Path, dispatch: impl FnOnce(&BSTR) -> windows_core::Result<()>) -> bool {
    let wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() || wide.contains(&0) {
        return false;
    }
    let Some(_apartment) = super::recycle::Apartment::enter() else {
        return false;
    };
    dispatch(&BSTR::from_wide(&wide)).is_ok()
}

fn desktop_shell() -> windows_core::Result<IShellDispatch2> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0;
        let desktop = windows.FindWindowSW(
            &VARIANT::from(CSIDL_DESKTOP as i32),
            &VARIANT::default(),
            SWC_DESKTOP,
            &mut hwnd,
            SWFO_NEEDDISPATCH,
        )?;
        let services: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = background.cast()?;
        folder.Application()?.cast()
    }
}

fn shell_open(file: &BSTR) -> windows_core::Result<()> {
    let shell = desktop_shell()?;
    unsafe {
        shell.ShellExecute(
            file,
            &VARIANT::default(),
            &VARIANT::default(),
            &VARIANT::from("open"),
            &VARIANT::from(SW_SHOWNORMAL),
        )
    }
}

fn explorer() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe")
}

pub fn reveal(path: &Path) -> super::Opening {
    Box::pin(std::future::ready(reveal_in_explorer(path)))
}

fn reveal_in_explorer(path: &Path) -> bool {
    let Some(text) = path.to_str().filter(|text| !text.contains(['"', '\0'])) else {
        return false;
    };
    if std::fs::symlink_metadata(path).is_err() {
        return path.parent().is_some_and(open);
    }
    let mut command = Command::new(explorer());
    command.raw_arg(format!("/select,\"{text}\""));
    match crate::spawn::spawn(&mut command) {
        Ok(child) => {
            super::helpers::reap_later("reveal-file", child);
            true
        }
        Err(problem) => {
            log::warn!("couldn't show a file in Explorer: {problem}");
            false
        }
    }
}
