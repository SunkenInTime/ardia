use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HRGN, RGN_DIFF,
    SetWindowRgn,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDPREV, GWL_EXSTYLE, GWLP_HWNDPARENT, GetClientRect, GetWindow, GetWindowLongPtrW,
    HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, IsZoomed, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_NCDESTROY, WM_SHOWWINDOW, WM_WINDOWPOSCHANGED,
    WS_EX_TOPMOST,
};
use windows::core::BOOL;

use super::{PAGES, Page, PageHole, Rect, TabId, page_of};

const WINDOW_CORNER: i32 = 8;
const FOLLOW: usize = 0xED6E;

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub tab: TabId,
    pub frame: Rect,
    pub radius: f64,
    pub holes: Vec<PageHole>,
}

thread_local! {
    static OWNERS: RefCell<HashSet<isize>> = RefCell::default();
}

fn pages_of(owner: isize) -> Vec<Rc<Page>> {
    PAGES.with_borrow(|pages| {
        pages
            .values()
            .filter(|page| page.owner.get() == owner)
            .cloned()
            .collect()
    })
}

pub fn place(owner: isize, wanted: &[Placed]) {
    for page in pages_of(owner) {
        let stays = page
            .tab
            .borrow()
            .as_ref()
            .is_some_and(|tab| wanted.iter().any(|placed| placed.tab == *tab));
        if !stays {
            page.hide();
        }
    }
    for placed in wanted {
        let Some(page) = page_of(&placed.tab) else {
            continue;
        };
        if page.owner.get() == owner && page.placed.borrow().as_ref() == Some(placed) {
            continue;
        }
        *page.placed.borrow_mut() = Some(placed.clone());
        page.owner.set(owner);
        follow(owner);
        page.settle(true);
    }
}

pub fn draw_while_covered(host: isize, drawing: bool) -> bool {
    let page = PAGES.with_borrow(|pages| {
        pages
            .values()
            .find(|page| page.host.0 as isize == host)
            .cloned()
    });
    let Some(page) = page else {
        return false;
    };
    page.resting.set(!drawing);
    if let Some(live) = page.live() {
        let shown = drawing && page.placed.borrow().is_some();
        let _ = unsafe { live.controller.SetIsVisible(shown) };
    }
    true
}

pub fn shown_in_window(tab: &TabId) -> bool {
    page_of(tab).is_some_and(|page| {
        page.placed.borrow().is_some() && unsafe { IsWindowVisible(page.host) }.as_bool()
    })
}

pub fn is_in_fullscreen(tab: &TabId) -> bool {
    page_of(tab).is_some_and(|page| page.fullscreen.get())
}

fn follow(owner: isize) {
    if !OWNERS.with_borrow_mut(|owners| owners.insert(owner)) {
        return;
    }
    let watched = unsafe { SetWindowSubclass(window_of(owner), Some(owner_moved), FOLLOW, 0) };
    if !watched.as_bool() {
        OWNERS.with_borrow_mut(|owners| owners.remove(&owner));
        log::warn!("a page in Edge can't follow its window");
    }
}

fn window_of(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

unsafe extern "system" fn owner_moved(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let owner = window.0 as isize;
    if message == WM_NCDESTROY {
        for page in pages_of(owner) {
            page.hide();
            page.owner.set(0);
        }
        OWNERS.with_borrow_mut(|owners| owners.remove(&owner));
        let _ = unsafe { RemoveWindowSubclass(window, Some(owner_moved), id) };
    }
    let answer = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    if matches!(message, WM_WINDOWPOSCHANGED | WM_SHOWWINDOW) {
        for page in pages_of(owner) {
            page.settle(false);
        }
    }
    answer
}

fn cloaked(window: HWND) -> bool {
    let mut value = 0u32;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut value).cast(),
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && value & 1 != 0
}

fn cloak(window: HWND, on: bool) {
    let value = BOOL::from(on);
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    };
}

fn topmost(window: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    style & WS_EX_TOPMOST.0 as isize != 0
}

fn stack_above(host: HWND, owner: HWND) {
    let order = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let on_top = topmost(owner);
    unsafe {
        if topmost(host) != on_top {
            let band = if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(host, Some(band), 0, 0, 0, 0, order);
        }
        let above = GetWindow(owner, GW_HWNDPREV).ok();
        if above == Some(host) {
            return;
        }
        let behind = above
            .filter(|above| topmost(*above) == on_top)
            .unwrap_or(HWND_TOP);
        let _ = SetWindowPos(host, Some(behind), 0, 0, 0, 0, order);
    }
}

fn corners(owner: HWND, x: i32, y: i32, width: i32, height: i32, radius: i32) -> [i32; 4] {
    let mut client = RECT::default();
    let square = unsafe {
        let _ = GetClientRect(owner, &mut client);
        IsZoomed(owner).as_bool() || IsIconic(owner).as_bool()
    };
    let round = if square {
        0
    } else {
        WINDOW_CORNER * unsafe { GetDpiForWindow(owner) } as i32 / 96
    };
    let near = |side: i32, end: i32| (round - side.max(end).max(0)).max(0).max(radius);
    let right = client.right - (x + width);
    let below = client.bottom - (y + height);
    [
        near(x, y),
        near(right, y),
        near(right, below),
        near(x, below),
    ]
}

fn cut(region: HRGN, left: i32, top: i32, right: i32, bottom: i32, radius: i32) {
    unsafe {
        let hole = if radius > 0 {
            CreateRoundRectRgn(left, top, right + 1, bottom + 1, radius * 2, radius * 2)
        } else {
            CreateRectRgn(left, top, right, bottom)
        };
        CombineRgn(Some(region), Some(region), Some(hole), RGN_DIFF);
        let _ = DeleteObject(hole.into());
    }
}

fn shaped(width: i32, height: i32, corners: [i32; 4], holes: &[(RECT, i32)]) -> Option<HRGN> {
    if corners.iter().all(|corner| *corner <= 0) && holes.is_empty() {
        return None;
    }
    unsafe {
        let region = CreateRectRgn(0, 0, width, height);
        for (at, corner) in corners.into_iter().enumerate().filter(|(_, c)| *c > 0) {
            let square = match at {
                0 => RECT {
                    left: 0,
                    top: 0,
                    right: corner,
                    bottom: corner,
                },
                1 => RECT {
                    left: width - corner,
                    top: 0,
                    right: width,
                    bottom: corner,
                },
                2 => RECT {
                    left: width - corner,
                    top: height - corner,
                    right: width,
                    bottom: height,
                },
                _ => RECT {
                    left: 0,
                    top: height - corner,
                    right: corner,
                    bottom: height,
                },
            };
            let outside = CreateRectRgn(square.left, square.top, square.right, square.bottom);
            let inside = CreateRoundRectRgn(0, 0, width + 1, height + 1, corner * 2, corner * 2);
            CombineRgn(Some(outside), Some(outside), Some(inside), RGN_DIFF);
            CombineRgn(Some(region), Some(region), Some(outside), RGN_DIFF);
            let _ = DeleteObject(outside.into());
            let _ = DeleteObject(inside.into());
        }
        for (hole, radius) in holes {
            cut(
                region,
                hole.left,
                hole.top,
                hole.right,
                hole.bottom,
                *radius,
            );
        }
        Some(region)
    }
}

impl Page {
    pub(super) fn hide(&self) {
        if self.placed.borrow_mut().take().is_none() {
            return;
        }
        let _ = unsafe { ShowWindow(self.host, SW_HIDE) };
        if let Some(live) = self.live() {
            let _ = unsafe { live.controller.SetIsVisible(false) };
        }
    }

    fn settle(&self, reshape: bool) {
        let Some(placed) = self.placed.borrow().clone() else {
            return;
        };
        let owner = window_of(self.owner.get());
        let there = unsafe { IsWindow(Some(owner)).as_bool() && IsWindowVisible(owner).as_bool() };
        if !there || unsafe { IsIconic(owner) }.as_bool() {
            let _ = unsafe { ShowWindow(self.host, SW_HIDE) };
            return;
        }
        let x = placed.frame.x.round() as i32;
        let y = placed.frame.y.round() as i32;
        let width = placed.frame.width.round() as i32;
        let height = placed.frame.height.round() as i32;
        let mut origin = POINT { x, y };
        unsafe {
            if GetWindowLongPtrW(self.host, GWLP_HWNDPARENT) != owner.0 as isize {
                SetWindowLongPtrW(self.host, GWLP_HWNDPARENT, owner.0 as isize);
            }
            let _ = ClientToScreen(owner, &mut origin);
        }
        cloak(self.host, self.resting.get() || cloaked(owner));
        if reshape {
            let radius = placed.radius.round() as i32;
            let holes: Vec<(RECT, i32)> = placed
                .holes
                .iter()
                .filter(|hole| hole.is_valid())
                .map(|hole| {
                    let left = hole.frame.x.round() as i32 - x;
                    let top = hole.frame.y.round() as i32 - y;
                    (
                        RECT {
                            left,
                            top,
                            right: left + hole.frame.width.round() as i32,
                            bottom: top + hole.frame.height.round() as i32,
                        },
                        hole.radius.round() as i32,
                    )
                })
                .collect();
            let region = shaped(
                width,
                height,
                corners(owner, x, y, width, height, radius),
                &holes,
            );
            unsafe { SetWindowRgn(self.host, region, true) };
        }
        let hidden = !unsafe { IsWindowVisible(self.host) }.as_bool();
        unsafe {
            let _ = SetWindowPos(
                self.host,
                None,
                origin.x,
                origin.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
        }
        if hidden || reshape {
            stack_above(self.host, owner);
        }
        if let Some(live) = self.live() {
            unsafe {
                if hidden {
                    let _ = live.controller.SetIsVisible(true);
                }
                let _ = live.controller.NotifyParentWindowPositionChanged();
            }
        }
    }
}
