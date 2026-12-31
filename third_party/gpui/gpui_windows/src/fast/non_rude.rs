use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE, HWND, SetLastError},
        UI::WindowsAndMessaging::RemovePropW,
    },
    core::w,
};

pub(crate) fn remove_prop(hwnd: HWND) -> windows::core::Result<()> {
    unsafe { SetLastError(ERROR_SUCCESS) };
    ignore_absent_property(unsafe { RemovePropW(hwnd, w!("NonRudeHWND")) })
}

fn ignore_absent_property(result: windows::core::Result<HANDLE>) -> windows::core::Result<()> {
    match result {
        Err(error) if error.code() != ERROR_SUCCESS.to_hresult() => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::{
            Foundation::{
                ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE, ERROR_SUCCESS, HANDLE, HWND,
                SetLastError,
            },
            UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetPropW, SetPropW},
        },
        core::{Error, w},
    };

    use super::{ignore_absent_property, remove_prop};

    fn window() -> HWND {
        unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("gpui_non_rude"),
                Default::default(),
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    #[test]
    fn only_an_absent_property_is_not_an_error() {
        assert!(ignore_absent_property(Ok(HANDLE(1 as _))).is_ok());
        let absent = Error::from_hresult(ERROR_SUCCESS.to_hresult());
        assert!(ignore_absent_property(Err(absent)).is_ok());
        for failure in [ERROR_INVALID_WINDOW_HANDLE, ERROR_ACCESS_DENIED] {
            let error = Error::from_hresult(failure.to_hresult());
            let kept = ignore_absent_property(Err(error)).unwrap_err();
            assert_eq!(kept.code(), failure.to_hresult());
        }
    }

    #[test]
    fn a_window_loses_the_property_once_and_an_older_error_is_not_blamed_on_it() {
        let name = w!("NonRudeHWND");
        let (kept, removed) = (window(), window());
        for hwnd in [kept, removed] {
            unsafe { SetPropW(hwnd, name, Some(HANDLE(1 as _))) }.unwrap();
        }
        remove_prop(removed).unwrap();
        assert!(unsafe { GetPropW(removed, name) }.is_invalid());
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        remove_prop(removed).unwrap();
        assert!(!unsafe { GetPropW(kept, name) }.is_invalid());
        unsafe { DestroyWindow(removed) }.unwrap();
        let error = remove_prop(removed).unwrap_err();
        assert_eq!(error.code(), ERROR_INVALID_WINDOW_HANDLE.to_hresult());
        remove_prop(kept).unwrap();
        unsafe { DestroyWindow(kept) }.unwrap();
    }
}
