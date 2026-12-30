use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::{
    Foundation::{HWND, PROPERTYKEY},
    Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
    },
    System::{
        Com::{
            CoTaskMemFree,
            StructuredStorage::{PROPVARIANT, PVCHF_DEFAULT, PropVariantChangeType},
        },
        Variant::VT_LPWSTR,
    },
    UI::Shell::{
        GetCurrentProcessExplicitAppUserModelID,
        PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
    },
};

static ICON_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static APP_ID: Mutex<Option<String>> = Mutex::new(None);

pub fn use_taskbar_icon_file(file: Option<PathBuf>) {
    *ICON_FILE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = file;
}

fn icon_file() -> Option<PathBuf> {
    ICON_FILE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Relaunch {
    pub(crate) app_id: String,
    pub(crate) command: String,
    pub(crate) name: String,
    pub(crate) icon: String,
}

impl Relaunch {
    pub(crate) fn new(app_id: String, executable: &Path, icon_file: &Path) -> Self {
        Self {
            app_id,
            command: format!("\"{}\"", executable.display()),
            name: executable
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned()),
            icon: format!("{},0", icon_file.display()),
        }
    }

    fn values(&self) -> [(&'static PROPERTYKEY, &str); 4] {
        [
            (&PKEY_AppUserModel_RelaunchIconResource, self.icon.as_str()),
            (
                &PKEY_AppUserModel_RelaunchDisplayNameResource,
                self.name.as_str(),
            ),
            (&PKEY_AppUserModel_RelaunchCommand, self.command.as_str()),
            (&PKEY_AppUserModel_ID, self.app_id.as_str()),
        ]
    }
}

const KEYS: [&PROPERTYKEY; 4] = [
    &PKEY_AppUserModel_RelaunchIconResource,
    &PKEY_AppUserModel_RelaunchDisplayNameResource,
    &PKEY_AppUserModel_RelaunchCommand,
    &PKEY_AppUserModel_ID,
];

pub(crate) fn process_app_id() -> Option<String> {
    let id = unsafe { GetCurrentProcessExplicitAppUserModelID() }.ok()?;
    let text = unsafe { id.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(id.0.cast())) };
    text.filter(|text| !text.is_empty())
}

pub(crate) fn use_app_id(app_id: &str) {
    *APP_ID
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(app_id.to_owned());
}

pub(crate) fn app_id() -> Option<String> {
    APP_ID
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .filter(|app_id| !app_id.is_empty())
        .or_else(process_app_id)
}

pub(crate) fn relaunch_for(app_id: Option<String>, icon_file: &Path) -> Option<Relaunch> {
    let app_id = app_id?;
    let executable = std::env::current_exe().ok()?;
    Some(Relaunch::new(app_id, &executable, icon_file))
}

pub(crate) fn show(hwnd: HWND, shown: bool) {
    show_file(hwnd, shown.then(icon_file).flatten().as_deref(), app_id());
}

pub(crate) fn show_file(hwnd: HWND, file: Option<&Path>, app_id: Option<String>) {
    let applied = match file {
        None => apply(hwnd, None),
        Some(file) => match relaunch_for(app_id, file) {
            Some(relaunch) => apply(hwnd, Some(&relaunch)),
            None => {
                log::warn!("The taskbar icon needs an AppUserModelID, so the window keeps its own");
                return;
            }
        },
    };
    if let Err(error) = applied {
        log::warn!("Setting the taskbar icon failed: {error}");
    }
}

pub(crate) fn forget(hwnd: HWND) {
    if let Err(error) = apply(hwnd, None) {
        log::warn!("Clearing the taskbar icon failed: {error}");
    }
}

pub(crate) fn apply(hwnd: HWND, relaunch: Option<&Relaunch>) -> windows::core::Result<()> {
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }?;
    match relaunch {
        Some(relaunch) => {
            for (key, value) in relaunch.values() {
                unsafe { store.SetValue(key, &text_value(value)?) }?;
            }
        }
        None => {
            for key in KEYS {
                unsafe { store.SetValue(key, &PROPVARIANT::default()) }?;
            }
        }
    }
    unsafe { store.Commit() }
}

fn text_value(text: &str) -> windows::core::Result<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    unsafe {
        PropVariantChangeType(
            &mut value,
            &PROPVARIANT::from(text),
            PVCHF_DEFAULT,
            VT_LPWSTR,
        )
    }?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Shell::SetCurrentProcessExplicitAppUserModelID,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE,
                WNDCLASSW, WS_OVERLAPPEDWINDOW,
            },
        },
    };
    use windows::core::{BSTR, PCWSTR, w};

    const CLASS: PCWSTR = w!("gpui_taskbar_icon_fixture");
    const APP_ID: &str = "Ardia.TaskbarIconTest";

    static GLOBALS: Mutex<()> = Mutex::new(());

    fn globals() -> std::sync::MutexGuard<'static, ()> {
        GLOBALS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    unsafe extern "system" fn fixture_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    struct AppWindow(HWND);

    impl AppWindow {
        fn new() -> Self {
            crate::fast::winrt_factory::keep_factories_loaded();
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
                .ok()
                .ok();
            let instance = unsafe { GetModuleHandleW(None) }.expect("the test module");
            let class = WNDCLASSW {
                lpfnWndProc: Some(fixture_proc),
                lpszClassName: CLASS,
                hInstance: instance.into(),
                ..Default::default()
            };
            unsafe { RegisterClassW(&class) };
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS,
                    w!("gpui_taskbar_icon_test"),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    200,
                    200,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )
            }
            .expect("a test app window");
            Self(hwnd)
        }

        fn property(&self, key: &PROPERTYKEY) -> String {
            let store: IPropertyStore =
                unsafe { SHGetPropertyStoreForWindow(self.0) }.expect("the window's properties");
            let value = unsafe { store.GetValue(key) }.expect("a property read");
            BSTR::try_from(&value).map_or_else(|_| String::new(), |text| text.to_string())
        }
    }

    impl Drop for AppWindow {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) }.ok();
        }
    }

    fn with_process_app_id() {
        let id = windows::core::HSTRING::from(APP_ID);
        unsafe { SetCurrentProcessExplicitAppUserModelID(&id) }.expect("a process app id");
    }

    #[test]
    fn the_relaunch_details_name_the_executable_and_the_first_icon_in_the_file() {
        let _globals = globals();
        let relaunch = Relaunch::new(
            "Ardia.Browser".into(),
            Path::new(r"C:\Program Files\Ardia\Ardia.exe"),
            Path::new(r"C:\Users\me\AppData\Local\Ardia\app-icon-plum.ico"),
        );
        assert_eq!(relaunch.app_id, "Ardia.Browser");
        assert_eq!(relaunch.command, r#""C:\Program Files\Ardia\Ardia.exe""#);
        assert_eq!(relaunch.name, "Ardia");
        assert_eq!(
            relaunch.icon,
            r"C:\Users\me\AppData\Local\Ardia\app-icon-plum.ico,0"
        );
    }

    #[test]
    fn a_picked_icon_becomes_the_windows_taskbar_icon_and_the_default_gives_it_back() {
        let _globals = globals();
        with_process_app_id();
        let window = AppWindow::new();
        let file = std::env::temp_dir().join("gpui-taskbar-icon-test.ico");
        show_file(window.0, Some(&file), Some(APP_ID.to_owned()));
        assert_eq!(window.property(&PKEY_AppUserModel_ID), APP_ID);
        assert_eq!(
            window.property(&PKEY_AppUserModel_RelaunchIconResource),
            format!("{},0", file.display())
        );
        let executable = std::env::current_exe().expect("the test executable");
        assert_eq!(
            window.property(&PKEY_AppUserModel_RelaunchCommand),
            format!("\"{}\"", executable.display())
        );
        assert!(
            !window
                .property(&PKEY_AppUserModel_RelaunchDisplayNameResource)
                .is_empty()
        );

        show_file(window.0, None, Some(APP_ID.to_owned()));
        for key in KEYS {
            assert_eq!(window.property(key), "");
        }
    }

    #[test]
    fn without_an_app_id_a_picked_icon_leaves_the_windows_taskbar_details_alone() {
        let _globals = globals();
        let window = AppWindow::new();
        let first = std::env::temp_dir().join("gpui-taskbar-icon-first.ico");
        show_file(window.0, Some(&first), Some(APP_ID.to_owned()));
        let second = std::env::temp_dir().join("gpui-taskbar-icon-second.ico");
        show_file(window.0, Some(&second), None);
        assert_eq!(window.property(&PKEY_AppUserModel_ID), APP_ID);
        assert_eq!(
            window.property(&PKEY_AppUserModel_RelaunchIconResource),
            format!("{},0", first.display())
        );
    }

    #[test]
    fn the_app_id_is_written_after_the_relaunch_details_and_cleared_last() {
        let _globals = globals();
        let relaunch = Relaunch::new(
            APP_ID.to_owned(),
            Path::new(r"C:\Ardia\Ardia.exe"),
            Path::new(r"C:\Ardia\app-icon-plum.ico"),
        );
        let written: Vec<PROPERTYKEY> = relaunch.values().iter().map(|(key, _)| **key).collect();
        assert_eq!(written.last(), Some(&PKEY_AppUserModel_ID));
        assert_eq!(
            written
                .iter()
                .filter(|key| **key == PKEY_AppUserModel_ID)
                .count(),
            1
        );
        assert_eq!(KEYS.last().copied(), Some(&PKEY_AppUserModel_ID));
        let cleared: Vec<PROPERTYKEY> = KEYS.iter().map(|key| **key).collect();
        for key in &written {
            assert!(cleared.contains(key));
        }
    }

    #[test]
    fn the_identity_the_app_claims_names_the_taskbar_icon() {
        let _globals = globals();
        use_app_id("Ardia.Claimed");
        assert_eq!(app_id().as_deref(), Some("Ardia.Claimed"));
        let window = AppWindow::new();
        let file = std::env::temp_dir().join("gpui-taskbar-icon-claimed.ico");
        show_file(window.0, Some(&file), app_id());
        assert_eq!(window.property(&PKEY_AppUserModel_ID), "Ardia.Claimed");
        use_app_id(APP_ID);
    }

    #[test]
    fn closing_a_window_with_a_picked_icon_clears_its_taskbar_details() {
        let _globals = globals();
        with_process_app_id();
        let window = AppWindow::new();
        let file = std::env::temp_dir().join("gpui-taskbar-icon-closing.ico");
        use_taskbar_icon_file(Some(file));
        let icon = crate::window_icon::WindowIcon::default();
        assert!(icon.show(
            window.0,
            Some(std::sync::Arc::new(image::RgbaImage::from_pixel(
                16,
                16,
                image::Rgba([4, 5, 6, 255])
            )))
        ));
        assert!(
            !window
                .property(&PKEY_AppUserModel_RelaunchIconResource)
                .is_empty()
        );
        icon.forget_taskbar(window.0);
        for key in KEYS {
            assert_eq!(window.property(key), "");
        }
        use_taskbar_icon_file(None);
    }

    #[test]
    fn a_new_window_picks_up_the_icon_through_the_window_icon() {
        let _globals = globals();
        with_process_app_id();
        let file = std::env::temp_dir().join("gpui-taskbar-icon-new-window.ico");
        use_taskbar_icon_file(Some(file.clone()));
        let window = AppWindow::new();
        let icon = crate::window_icon::WindowIcon::default();
        assert!(icon.show(
            window.0,
            Some(std::sync::Arc::new(image::RgbaImage::from_pixel(
                32,
                32,
                image::Rgba([10, 20, 30, 255])
            )))
        ));
        assert_eq!(
            window.property(&PKEY_AppUserModel_RelaunchIconResource),
            format!("{},0", file.display())
        );
        assert!(icon.show(window.0, None));
        assert_eq!(window.property(&PKEY_AppUserModel_RelaunchIconResource), "");
        use_taskbar_icon_file(None);
        assert!(icon.show(
            window.0,
            Some(std::sync::Arc::new(image::RgbaImage::from_pixel(
                16,
                16,
                image::Rgba([1, 2, 3, 255])
            )))
        ));
        assert_eq!(window.property(&PKEY_AppUserModel_RelaunchIconResource), "");
    }
}
