pub use desktop::DesktopSystem as PlatformSystem;

use crate::system_setup::{DefaultRequest, SystemCalls, confirm_default_while};

pub(crate) fn confirmed_default(calls: &PlatformSystem) -> bool {
    confirm_default_while(|| calls.is_default_browser(), &|| true, std::thread::sleep)
}

pub(crate) fn set_default_from_settings() -> DefaultRequest {
    if desktop::open_default_apps() {
        DefaultRequest::Started(Some(|waiting| {
            confirm_default_while(
                || PlatformSystem.is_default_browser(),
                waiting,
                std::thread::park_timeout,
            )
        }))
    } else {
        DefaultRequest::Failed
    }
}

pub mod desktop {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::Win32::UI::Shell::{
        ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, AssocQueryStringW, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::system_setup::{
        LoginStatus, SystemCalls, WINDOWS_DEFAULT_APPS, is_windows_default, windows_choice,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn shell_choice(scheme: &str) -> Option<String> {
        let scheme = wide(scheme);
        let mut buffer = [0u16; 256];
        let mut length = buffer.len() as u32;
        let answered = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                ASSOCSTR_PROGID,
                scheme.as_ptr(),
                std::ptr::null(),
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if answered != 0 || length == 0 {
            return None;
        }
        let text = &buffer[..(length as usize).min(buffer.len())];
        let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
        String::from_utf16(&text[..end])
            .ok()
            .filter(|id| !id.is_empty())
    }

    fn current_choice(scheme: &str) -> Option<String> {
        windows_choice(shell_choice(scheme), |key| user_choice(scheme, key))
    }

    fn user_choice(scheme: &str, leaf: &str) -> Option<String> {
        let key = wide(&format!(
            "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\{scheme}\\{leaf}"
        ));
        let name = wide("ProgId");
        let mut buffer = [0u16; 256];
        let mut bytes = (buffer.len() * 2) as u32;
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if read != ERROR_SUCCESS {
            return None;
        }
        let units = (bytes as usize / 2).min(buffer.len());
        let text = &buffer[..units];
        let end = text.iter().position(|&u| u == 0).unwrap_or(text.len());
        String::from_utf16(&text[..end]).ok()
    }

    pub(super) fn open_default_apps() -> bool {
        let open = wide("open");
        let page = wide(WINDOWS_DEFAULT_APPS);
        let shown = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                open.as_ptr(),
                page.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (shown as isize) <= 32 {
            log::warn!("[system] Windows' Default Apps settings didn't open");
        }
        (shown as isize) > 32
    }

    pub struct DesktopSystem;

    impl SystemCalls for DesktopSystem {
        fn is_default_browser(&self) -> bool {
            is_windows_default(
                current_choice("http").as_deref(),
                current_choice("https").as_deref(),
            )
        }

        fn set_default_browser(&self) -> bool {
            open_default_apps();
            self.is_default_browser()
        }

        fn in_dock(&self) -> Option<bool> {
            None
        }

        fn add_to_dock(&self) -> bool {
            false
        }

        fn login_status(&self) -> LoginStatus {
            crate::system_setup::login_status_from_probe()
        }

        fn set_login(&self, enabled: bool) -> bool {
            crate::system_probe::set_open_at_login_now(enabled)
        }
    }
}
