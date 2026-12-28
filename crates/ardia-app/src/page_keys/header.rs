use gpui::AppContext as _;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT};
use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_ROOT, GetAncestor, IsWindowVisible, MSG, SendMessageW, WM_LBUTTONUP,
};
use windows_sys::core::BOOL;

use super::{MODIFIERS, PAGE_CLASS, class_of, hosted_page_owner, watched_by};

const OFF_THE_PAGE: LPARAM = 0xFFFF_FFFF;

unsafe extern "system" fn count_page_view(window: HWND, views: LPARAM) -> BOOL {
    if class_of(window) == PAGE_CLASS && unsafe { IsWindowVisible(window) } != 0 {
        unsafe { *(views as *mut usize) += 1 };
    }
    1
}

fn shares_its_window(page: HWND) -> bool {
    let mut views = 0usize;
    unsafe {
        let root = GetAncestor(page, GA_ROOT);
        EnumChildWindows(root, Some(count_page_view), &raw mut views as LPARAM);
    }
    views > 1
}

fn spot(
    app: &crate::coordinator::AppCoordinator,
    event: &MSG,
) -> Option<crate::page_window_drag::Spot> {
    let owner = hosted_page_owner(event.hwnd)?;
    let modified = MODIFIERS
        .iter()
        .any(|&key| unsafe { GetKeyState(i32::from(key)) < 0 });
    if modified || crate::page_inert::is_inert(owner) {
        return None;
    }
    let (window, mut cx) = watched_by(owner)?;
    let mut point = POINT {
        x: i32::from(event.lParam as i16),
        y: i32::from((event.lParam >> 16) as i16),
    };
    unsafe { MapWindowPoints(event.hwnd, owner as HWND, &mut point, 1) };
    let (tab, any_site, scale) = window
        .downcast::<ardia_ui::BrowserWindowView>()?
        .update(&mut cx, |view, window, _| {
            let scale = window.scale_factor();
            let position = gpui::point(
                gpui::px(point.x as f32 / scale),
                gpui::px(point.y as f32 / scale),
            );
            let tab = view.hosted_page_at(position, window)?;
            let state = view.state();
            let listed = state.tab(tab.as_str())?;
            let id = view.window_id().as_str();
            let web = listed.url.starts_with("https://") || listed.url.starts_with("http://");
            let any_site = state.settings.drag_window_from_any_site;
            let admitted = web
                && !window.is_fullscreen()
                && state.window(id)?.active_tab() == Some(&tab)
                && (any_site || state.page_frame_inset_in(id, false) == 0.0);
            admitted.then(|| (tab, any_site, f64::from(scale)))
        })
        .ok()??;
    if app.devtools_open(&tab) && shares_its_window(event.hwnd) {
        return None;
    }
    Some(crate::page_window_drag::Spot {
        owner,
        scale,
        tab: app.engine_tab(&tab)?,
        any_site,
    })
}

pub(super) fn window_to_move(seen: &MSG) -> Option<isize> {
    crate::page_window_drag::window_to_move(seen, spot)
}

pub(super) fn move_window(page: HWND, owner: isize) {
    let Some((window, mut cx)) = watched_by(owner) else {
        return;
    };
    unsafe { SendMessageW(page, WM_LBUTTONUP, 0, OFF_THE_PAGE) };
    let started = cx.update_window(window, |_, window, _| {
        ardia_ui::sidebar::header::move_window_natively(window);
    });
    if started.is_ok() {
        log::debug!("a drag from the top of a page moves its window");
    }
}
