use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde_json::json;

use super::{
    HOST_INSTALLED, bridge_host, call_json, ensure_bridge_host, ffi, status_error, submit_async,
};
use crate::abi::c_string;
use crate::error::{EngineError, EngineResult};
use crate::reply::{Completion, Reply};
use crate::types::{EngineWindowId, NativeWindow};

fn checked(status: ffi::Status) -> EngineResult<()> {
    if status == ffi::OK {
        Ok(())
    } else {
        Err(status_error(status, || {
            EngineError::bad_argument("that object is gone")
        }))
    }
}

pub fn prepare_little_link_window(window: &NativeWindow) {
    if let Some(object) = window.live_object() {
        unsafe { ffi::ardia_bridge_prepare_little_link_window(object) };
    }
}

pub fn bring_little_window_here(window: crate::types::NativeWindowHandle) {
    unsafe { ffi::ardia_bridge_bring_little_window_here(window.0) };
}

pub fn show_in_front_with_keyboard(window: crate::types::NativeWindowHandle) {
    unsafe { ffi::ardia_bridge_show_in_front_with_keyboard(window.0) };
}

pub fn give_keyboard(window: crate::types::NativeWindowHandle) {
    unsafe { ffi::ardia_bridge_give_keyboard(window.0) };
}

pub fn close_foreign_window(window: crate::types::NativeWindowHandle) -> bool {
    unsafe { ffi::ardia_bridge_close_foreign_window(window.0) }
}

pub fn install_background_guard() -> EngineResult<()> {
    checked(unsafe { ffi::ardia_bridge_install_background_guard() })
}

pub fn background_guard_installed() -> bool {
    unsafe { ffi::ardia_bridge_background_guard_installed() }
}

pub fn set_consent_epoch(epoch: &str) {
    let Ok(epoch) = std::ffi::CString::new(epoch) else {
        return;
    };
    unsafe { ffi::ardia_bridge_set_consent_epoch(epoch.as_ptr()) }
}

pub fn install_background_guard_if_requested() -> EngineResult<bool> {
    if !crate::launch::is_background() {
        return Ok(false);
    }
    install_background_guard().map(|_| true)
}

pub fn external_url_allowed(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    let valid = !scheme.is_empty()
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid
        && !rest.is_empty()
        && !matches!(
            scheme.as_str(),
            "javascript" | "data" | "file" | "blob" | "about" | "vbscript"
        )
}

fn workspace(request: serde_json::Value) -> EngineResult<bool> {
    let value = call_json(
        |json: *const c_char, out| unsafe { ffi::ardia_bridge_workspace(json, out) },
        &request,
        false,
        || EngineError::NotStarted,
    )?;
    Ok(value.as_bool().unwrap_or(false))
}

fn workspace_open(request: serde_json::Value) -> Reply<bool> {
    if let Err(problem) = ensure_bridge_host() {
        return Reply::err(problem);
    }
    submit_async(
        |json, request| unsafe { ffi::ardia_bridge_workspace_open(json, request) },
        &request,
        |completion: Completion| {
            Ok(completion
                .into_json()?
                .get("opened")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false))
        },
        || EngineError::NotStarted,
    )
}

pub fn open_external_url(url: &str) -> Reply<bool> {
    if !external_url_allowed(url) {
        return Reply::err(EngineError::bad_argument(
            "that link can't be handed to another app",
        ));
    }
    workspace_open(json!({ "op": "openUrl", "url": url }))
}

pub fn open_path(path: &Path) -> Reply<bool> {
    if !path.is_absolute() {
        return Reply::err(EngineError::bad_argument("open needs an absolute path"));
    }
    workspace_open(json!({ "op": "openPath", "path": path }))
}

pub fn reveal_in_finder(paths: &[PathBuf]) -> EngineResult<bool> {
    if paths.is_empty() || paths.iter().any(|path| !path.is_absolute()) {
        return Err(EngineError::bad_argument("reveal needs absolute paths"));
    }
    workspace(json!({ "op": "reveal", "paths": paths }))
}

pub fn install_app_events(urls: bool, reopen: bool) -> EngineResult<()> {
    super::ensure_bridge_host()?;
    checked(unsafe { ffi::ardia_bridge_install_app_events(urls, reopen) })
}

#[doc(hidden)]
pub fn install_bridge_host_for_test(
    event: unsafe extern "C" fn(*mut c_void, *const c_char),
) -> EngineResult<()> {
    let host = ffi::BridgeHost {
        event,
        ..bridge_host()
    };
    checked(unsafe { ffi::ardia_bridge_install(&host) })?;
    HOST_INSTALLED.store(true, Ordering::Release);
    Ok(())
}

pub fn ask_before_terminating() -> EngineResult<()> {
    super::ensure_bridge_host()?;
    checked(unsafe { ffi::ardia_bridge_ask_before_terminating() })
}

pub fn answer_terminate(quit: bool, asked: u64) -> EngineResult<()> {
    checked(unsafe { ffi::ardia_bridge_answer_terminate(quit, asked) })
}

pub fn set_terminate_check_interval(interval: std::time::Duration) -> EngineResult<()> {
    checked(unsafe { ffi::ardia_bridge_set_terminate_check_seconds(interval.as_secs_f64()) })
}

fn live_window(window: &NativeWindow) -> EngineResult<*mut std::ffi::c_void> {
    window.live_object().ok_or_else(|| {
        EngineError::bad_argument("that window must come from the engine or retain_window")
    })
}

pub(super) fn window_object(
    window: EngineWindowId,
    which: u32,
) -> EngineResult<*mut std::ffi::c_void> {
    let gone = || EngineError::UnknownWindow(window);
    let mut object = std::ptr::null_mut();
    let status = unsafe { ffi::ardia_bridge_window_object(window.get(), which, &mut object) };
    if status != ffi::OK {
        return Err(status_error(status, gone));
    }
    (!object.is_null()).then_some(object).ok_or_else(gone)
}

pub fn window_levels(window: &NativeWindow) -> EngineResult<(i64, i64)> {
    let window = live_window(window)?;
    let (mut asked, mut actual) = (0, 0);
    checked(unsafe { ffi::ardia_bridge_window_levels(window, &mut asked, &mut actual) })?;
    Ok((asked, actual))
}

pub fn set_handoff(window: &NativeWindow, page: Option<(&str, &str)>) -> EngineResult<()> {
    let window = live_window(window)?;
    let page = page
        .map(|(url, title)| {
            Ok((
                c_string(url, "the handoff URL")?,
                c_string(&title.replace('\0', " "), "the handoff title")?,
            ))
        })
        .transpose()?;
    let (url, title) = page
        .as_ref()
        .map_or((std::ptr::null(), std::ptr::null()), |(url, title)| {
            (url.as_ptr(), title.as_ptr())
        });
    checked(unsafe { ffi::ardia_bridge_set_handoff(window, url, title) })
}

impl crate::ClipboardText for super::MacEngine {
    fn read_clipboard_text(&self, _only_private: bool) -> Reply<String> {
        Reply::err(EngineError::Unsupported("read the clipboard"))
    }

    fn write_private_clipboard_text(&self, _text: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_app_links_leave_the_browser() {
        for allowed in [
            "mailto:me@ardia.dev",
            "zoommtg://join?x=1",
            "https://ardia.dev",
            "x-apple.systempreferences:com.apple",
        ] {
            assert!(external_url_allowed(allowed), "{allowed}");
        }
        for refused in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "noscheme",
            ":",
            "1abc:x",
            "mailto:",
            "a b:c",
        ] {
            assert!(!external_url_allowed(refused), "{refused}");
        }
        assert!(matches!(
            open_external_url("javascript:alert(1)").try_take(),
            Some(Err(EngineError::BadArgument(_)))
        ));
        assert!(matches!(
            open_path(Path::new("relative")).try_take(),
            Some(Err(EngineError::BadArgument(_)))
        ));
        assert!(reveal_in_finder(&[]).is_err());
        assert!(
            set_handoff(
                &NativeWindow::borrowed(crate::types::NativeWindowHandle::NULL),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn workspace_calls_off_the_main_thread_fail_cleanly() {
        if super::super::is_main_thread() {
            return;
        }
        assert_eq!(
            open_external_url("mailto:me@ardia.dev").try_take(),
            Some(Err(EngineError::WrongThread))
        );
        assert_eq!(
            open_path(Path::new("/tmp")).try_take(),
            Some(Err(EngineError::WrongThread))
        );
        assert_eq!(
            install_app_events(true, false),
            Err(EngineError::WrongThread)
        );
        assert_eq!(install_background_guard(), Err(EngineError::WrongThread));
    }
}
