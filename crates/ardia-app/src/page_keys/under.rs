use ardia_state::{TabId, WindowId};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT};
use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_ROOT, GetAncestor, IsWindowVisible, MSG,
};
use windows_sys::core::BOOL;

use super::{PAGE_CLASS, class_of, hosted_page_owner, watched_by};

unsafe extern "system" fn count_page_view(window: HWND, views: LPARAM) -> BOOL {
    if class_of(window) == PAGE_CLASS && unsafe { IsWindowVisible(window) } != 0 {
        unsafe { *(views as *mut usize) += 1 };
    }
    1
}

pub(crate) fn shares_its_window(page: HWND) -> bool {
    let mut views = 0usize;
    unsafe {
        let root = GetAncestor(page, GA_ROOT);
        EnumChildWindows(root, Some(count_page_view), &raw mut views as LPARAM);
    }
    views > 1
}

pub(crate) fn page_under(event: &MSG) -> Option<(WindowId, Option<TabId>, f64)> {
    let owner = hosted_page_owner(event.hwnd)?;
    if crate::page_inert::is_inert(owner) {
        return None;
    }
    let (handle, mut cx) = watched_by(owner)?;
    if let Some(little) = handle.downcast::<ardia_ui::little_ardia::LittleArdiaWindowView>() {
        return little
            .update(&mut cx, |view, window, _| {
                (
                    view.window_id().clone(),
                    None,
                    f64::from(window.scale_factor()),
                )
            })
            .ok();
    }
    let mut at = POINT {
        x: i32::from(event.lParam as i16),
        y: i32::from((event.lParam >> 16) as i16),
    };
    unsafe { MapWindowPoints(event.hwnd, owner as HWND, &mut at, 1) };
    handle
        .downcast::<ardia_ui::BrowserWindowView>()?
        .update(&mut cx, |view, window, _| {
            let scale = window.scale_factor();
            let [x, y] = [at.x, at.y].map(|at| gpui::px(at as f32 / scale));
            let tab = view.hosted_page_at(gpui::point(x, y), window)?;
            Some((view.window_id().clone(), Some(tab), f64::from(scale)))
        })
        .ok()?
}
