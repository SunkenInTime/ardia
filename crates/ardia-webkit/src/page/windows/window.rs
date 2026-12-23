use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, PostMessageW, RegisterClassW,
    SW_HIDE, ShowWindow, WM_APP, WM_CLOSE, WM_ERASEBKGND, WM_NCDESTROY, WM_SETFOCUS, WM_SIZE,
    WNDCLASSW, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use super::{Live, Page};

pub const PAGE_WINDOW_CLASS: &str = "ArdiaEdgePage";
const CLASS: PCWSTR = w!("ArdiaEdgePage");
const TELL_NAVIGATION: u32 = WM_APP + 1;
const CLOSE_HELPER: u32 = WM_APP + 2;
pub(super) const FIRST_TIMER: usize = 0x10000;
pub(super) const JOB_DONE: u32 = WM_APP + 3;
const PARKED_AT: i32 = -32000;

struct Helper {
    profile: String,
    private: bool,
    live: Live,
}

type KeyRouter = fn(isize, u32, usize, isize) -> bool;

static KEY_ROUTER: OnceLock<KeyRouter> = OnceLock::new();

thread_local! {
    static WINDOWS: RefCell<HashMap<isize, Weak<Page>>> = RefCell::default();
    static HELPERS: RefCell<HashMap<isize, Helper>> = RefCell::default();
}

pub fn route_keys_with(router: KeyRouter) {
    let _ = KEY_ROUTER.set(router);
}

pub(super) fn key_taken(host: HWND, message: u32, key: usize, detail: isize) -> bool {
    KEY_ROUTER
        .get()
        .is_some_and(|route| route(host.0 as isize, message, key, detail))
}

fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }
        .map(Into::into)
        .unwrap_or_default()
}

fn register() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) != 0 }
    })
}

pub(super) fn create() -> Option<HWND> {
    if !register() {
        log::warn!("the window class for pages in Edge didn't register");
        return None;
    }
    let made = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            PARKED_AT,
            PARKED_AT,
            800,
            600,
            None,
            None,
            Some(instance()),
            None,
        )
    };
    match made {
        Ok(host) => {
            let square: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND;
            let still = BOOL(1);
            unsafe {
                let _ = DwmSetWindowAttribute(
                    host,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const square).cast(),
                    size_of_val(&square) as u32,
                );
                let _ = DwmSetWindowAttribute(
                    host,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    (&raw const still).cast(),
                    size_of_val(&still) as u32,
                );
            }
            Some(host)
        }
        Err(problem) => {
            log::warn!("a window for a page in Edge couldn't be made: {problem}");
            None
        }
    }
}

pub(super) fn remember(page: &Rc<Page>) {
    WINDOWS.with_borrow_mut(|windows| {
        windows.insert(page.host.0 as isize, Rc::downgrade(page));
    });
}

pub(super) fn retire(host: HWND, live: Option<Live>) {
    let _ = unsafe { ShowWindow(host, SW_HIDE) };
    super::jobs::after(0, move || {
        if let Some(live) = live {
            let _ = unsafe { live.controller.Close() };
        }
        destroy(host);
    });
}

pub(super) fn destroy(host: HWND) {
    let _ = unsafe { DestroyWindow(host) };
}

pub(super) fn helper_for(profile: &str, private: bool) -> Option<ICoreWebView2> {
    HELPERS.with_borrow(|helpers| {
        helpers
            .values()
            .find(|helper| helper.profile == profile && helper.private == private)
            .map(|helper| helper.live.web.clone())
    })
}

pub(super) fn close_later(host: HWND, profile: String, private: bool, live: Live) {
    HELPERS.with_borrow_mut(|helpers| {
        helpers.insert(
            host.0 as isize,
            Helper {
                profile,
                private,
                live,
            },
        );
    });
    let timer = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetTimer(
            Some(host),
            CLOSE_HELPER as usize,
            HELPER_LIFE_MS,
            None,
        )
    };
    if timer == 0 {
        close_helper(host);
    }
}

const HELPER_LIFE_MS: u32 = 10_000;

fn close_helper(host: HWND) {
    let helper = HELPERS.with_borrow_mut(|helpers| helpers.remove(&(host.0 as isize)));
    if let Some(helper) = helper {
        retire(host, Some(helper.live));
    }
}

pub(super) fn tell_navigation_soon(host: HWND) -> bool {
    unsafe { PostMessageW(Some(host), TELL_NAVIGATION, WPARAM(0), LPARAM(0)) }.is_ok()
}

pub(super) fn client_size(host: HWND) -> (i32, i32) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(host, &mut client) };
    (client.right, client.bottom)
}

fn page_in(host: HWND) -> Option<Rc<Page>> {
    WINDOWS
        .try_with(|windows| {
            windows
                .try_borrow()
                .ok()?
                .get(&(host.0 as isize))?
                .upgrade()
        })
        .ok()
        .flatten()
}

fn paint_backdrop(page: &Page, dc: HDC) -> bool {
    let Some(color) = page.backdrop.get() else {
        return false;
    };
    let channel = |value: f64| (value * 255.0).round().clamp(0.0, 255.0) as u32;
    let value = channel(color.r) | channel(color.g) << 8 | channel(color.b) << 16;
    let (right, bottom) = client_size(page.host);
    let area = RECT {
        left: 0,
        top: 0,
        right,
        bottom,
    };
    unsafe {
        let brush = CreateSolidBrush(COLORREF(value));
        FillRect(dc, &area, brush);
        let _ = DeleteObject(brush.into());
    }
    true
}

unsafe extern "system" fn procedure(
    host: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        JOB_DONE => {
            super::jobs::settle();
            return LRESULT(0);
        }
        TELL_NAVIGATION => {
            if let Some(page) = page_in(host) {
                page.tell_navigation();
            }
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 >= FIRST_TIMER => {
            super::jobs::rang(wparam.0);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == CLOSE_HELPER as usize => {
            close_helper(host);
            return LRESULT(0);
        }
        WM_SETFOCUS => {
            if let Some(page) = page_in(host) {
                page.give_focus();
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            if let Some(page) = page_in(host) {
                page.fit();
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => {
            if let Some(page) = page_in(host)
                && paint_backdrop(&page, HDC(wparam.0 as *mut _))
            {
                return LRESULT(1);
            }
        }
        WM_CLOSE => {
            if let Some(page) = page_in(host).filter(|page| super::floating::is(page)) {
                super::floating::leave(&page);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = WINDOWS.try_with(|windows| {
                if let Ok(mut windows) = windows.try_borrow_mut() {
                    windows.remove(&(host.0 as isize));
                }
            });
        }
        _ => {}
    }
    unsafe { DefWindowProcW(host, message, wparam, lparam) }
}
