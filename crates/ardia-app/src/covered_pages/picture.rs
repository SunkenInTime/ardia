use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRectRgn, DeleteDC, DeleteObject,
    GetDC, GetWindowRgn, RGN_ERROR, ReleaseDC, SRCCOPY, ScreenToClient, SelectObject, SetWindowRgn,
};
use windows_sys::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, RegisterClassW, SW_SHOWNA,
    ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

const WITH_THE_COMPOSED_CONTENT: PRINT_WINDOW_FLAGS = 2;

pub(super) struct Picture {
    window: isize,
    thumbnail: isize,
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            if self.thumbnail != 0 {
                DwmUnregisterThumbnail(self.thumbnail);
            }
            DestroyWindow(self.window as HWND);
        }
    }
}

fn class() -> Option<*const u16> {
    static READY: OnceLock<bool> = OnceLock::new();
    let name = windows_sys::w!("ArdiaPagePicture");
    READY
        .get_or_init(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
                lpszClassName: name,
                ..WNDCLASSW::default()
            };
            unsafe { RegisterClassW(&raw const class) != 0 }
        })
        .then_some(name)
}

fn copy_page(page: HWND, to: HWND, width: i32, height: i32) -> bool {
    unsafe {
        let target = GetDC(to);
        let memory = CreateCompatibleDC(target);
        let bitmap = CreateCompatibleBitmap(target, width, height);
        let before = SelectObject(memory, bitmap);
        let copied = !bitmap.is_null()
            && PrintWindow(page, memory, WITH_THE_COMPOSED_CONTENT) != 0
            && BitBlt(target, 0, 0, width, height, memory, 0, 0, SRCCOPY) != 0;
        SelectObject(memory, before);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(to, target);
        copied
    }
}

fn cut_like(page: HWND, window: HWND) {
    unsafe {
        let shape = CreateRectRgn(0, 0, 0, 0);
        if GetWindowRgn(page, shape) == RGN_ERROR || SetWindowRgn(window, shape, 0) == 0 {
            DeleteObject(shape);
        }
    }
}

pub(super) fn take(page: HWND, owner: HWND) -> Option<Picture> {
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(page, &raw mut frame) } == 0 {
        return None;
    }
    let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class()?,
            std::ptr::null(),
            WS_POPUP,
            frame.left,
            frame.top,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return None;
    }
    let mut picture = Picture {
        window: window as isize,
        thumbnail: 0,
    };
    if !super::hide_from_the_screen(window, true) {
        return None;
    }
    cut_like(page, window);
    unsafe { ShowWindow(window, SW_SHOWNA) };
    if !copy_page(page, window, width, height) {
        return None;
    }
    let mut corner = POINT {
        x: frame.left,
        y: frame.top,
    };
    unsafe {
        ScreenToClient(owner, &raw mut corner);
        if DwmRegisterThumbnail(owner, window, &raw mut picture.thumbnail) < 0 {
            picture.thumbnail = 0;
            return None;
        }
    }
    let shown = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
        rcDestination: RECT {
            left: corner.x,
            top: corner.y,
            right: corner.x + width,
            bottom: corner.y + height,
        },
        opacity: u8::MAX,
        fVisible: 1,
        ..DWM_THUMBNAIL_PROPERTIES::default()
    };
    (unsafe { DwmUpdateThumbnailProperties(picture.thumbnail, &raw const shown) } >= 0)
        .then_some(picture)
}
