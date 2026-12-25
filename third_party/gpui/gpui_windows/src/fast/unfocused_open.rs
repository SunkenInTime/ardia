use std::cell::Cell;

use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::GetActiveWindow,
        WindowsAndMessaging::{
            GA_ROOTOWNER, GWL_STYLE, GetAncestor, IsIconic, SM_CXPADDEDBORDER, SM_CXSIZEFRAME,
            SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
            SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WS_MAXIMIZE,
        },
    },
};

#[derive(Default)]
pub(crate) struct UnfocusedOpen(Cell<bool>);

impl UnfocusedOpen {
    pub(crate) fn begin(
        &self,
        hwnd: HWND,
        behind_active_window: bool,
    ) -> windows::core::Result<()> {
        self.0.set(true);
        if behind_active_window {
            place_behind_active_window(hwnd)?;
        }
        Ok(())
    }

    pub(crate) fn activated(&self) {
        self.0.set(false);
    }

    pub(crate) fn maximize(&self, hwnd: HWND) -> bool {
        self.0.take() && maximize_without_activating(hwnd).is_ok()
    }
}

fn place_behind_active_window(hwnd: HWND) -> windows::core::Result<()> {
    let front = unsafe { GetAncestor(GetActiveWindow(), GA_ROOTOWNER) };
    if front.is_invalid()
        || front == hwnd
        || unsafe { IsIconic(front) }.as_bool()
        || crate::window_frame::is_kept_on_top(front)
    {
        return Ok(());
    }
    unsafe {
        SetWindowPos(
            hwnd,
            Some(front),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    }
}

fn maximize_without_activating(hwnd: HWND) -> windows::core::Result<()> {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()?;
        let dpi = GetDpiForWindow(hwnd);
        let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let frame_x = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + padding;
        let frame_y = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + padding;
        let work = monitor.rcWork;
        let style = crate::get_window_long(hwnd, GWL_STYLE);
        crate::set_window_long(hwnd, GWL_STYLE, style | WS_MAXIMIZE.0 as isize);
        SetWindowPos(
            hwnd,
            None,
            work.left - frame_x,
            work.top - frame_y,
            work.right - work.left + 2 * frame_x,
            work.bottom - work.top + 2 * frame_y,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        )
    }
}
