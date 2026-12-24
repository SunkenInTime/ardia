use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, EnumWindows, GW_OWNER, GetClassNameW, GetClientRect, GetWindow,
    GetWindowRect, HC_ACTION, HHOOK, IsIconic, IsWindowVisible, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_CALLWNDPROCRET, WM_NCDESTROY, WM_WINDOWPOSCHANGED,
};

use crate::covered_pages;

const CHROMIUM_PAGE_CLASS_PREFIX: &str = "Chrome_WidgetWin_";

type Edges = [i32; 4];

struct Mirror {
    owner: isize,
    thumbnail: isize,
    placed: Edges,
}

#[derive(Default)]
struct Mirrors {
    owners: HashSet<isize>,
    pages: HashMap<isize, Mirror>,
    hook: isize,
    dropped: Vec<isize>,
}

thread_local! {
    static MIRRORS: RefCell<Mirrors> = RefCell::default();
}

fn edges(rect: RECT) -> Edges {
    [rect.left, rect.top, rect.right, rect.bottom]
}

fn overlaps(a: Edges, b: Edges) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn class_of(window: HWND) -> String {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn shows_a_page(window: HWND) -> bool {
    let class = class_of(window);
    class.starts_with(CHROMIUM_PAGE_CLASS_PREFIX) || class == ardia_webkit::page::PAGE_WINDOW_CLASS
}

fn fills_a_screen(frame: Edges, window: HWND) -> bool {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let known = unsafe { GetMonitorInfoW(monitor, &raw mut screen) } != 0;
    known && edges(screen.rcMonitor) == frame
}

fn place_in(page: HWND, owner: HWND) -> Option<Edges> {
    if unsafe { IsWindowVisible(page) == 0 || IsWindowVisible(owner) == 0 || IsIconic(owner) != 0 }
    {
        return None;
    }
    let mut frame = RECT::default();
    let mut client = RECT::default();
    let mut origin = POINT::default();
    if unsafe {
        GetWindowRect(page, &raw mut frame) == 0
            || GetClientRect(owner, &raw mut client) == 0
            || ScreenToClient(owner, &raw mut origin) == 0
    } || fills_a_screen(edges(frame), page)
    {
        return None;
    }
    let placed = [
        frame.left + origin.x,
        frame.top + origin.y,
        frame.right + origin.x,
        frame.bottom + origin.y,
    ];
    overlaps(placed, edges(client)).then_some(placed)
}

fn show(thumbnail: isize, placed: Edges) -> bool {
    let properties = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION
            | DWM_TNP_VISIBLE
            | DWM_TNP_OPACITY
            | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT {
            left: placed[0],
            top: placed[1],
            right: placed[2],
            bottom: placed[3],
        },
        opacity: u8::MAX,
        fVisible: 1,
        fSourceClientAreaOnly: 1,
        ..DWM_THUMBNAIL_PROPERTIES::default()
    };
    unsafe { DwmUpdateThumbnailProperties(thumbnail, &raw const properties) >= 0 }
}

impl Mirrors {
    fn drop_page(&mut self, page: isize) {
        if let Some(mirror) = self.pages.remove(&page) {
            unsafe { DwmUnregisterThumbnail(mirror.thumbnail) };
            self.dropped.push(page);
        }
    }

    fn follow(&mut self, page: HWND) {
        let key = page as isize;
        let owner = unsafe { GetWindow(page, GW_OWNER) };
        let placed = (self.owners.contains(&(owner as isize)) && shows_a_page(page))
            .then(|| place_in(page, owner))
            .flatten();
        let Some(placed) = placed else {
            self.drop_page(key);
            return;
        };
        if self
            .pages
            .get(&key)
            .is_some_and(|mirror| mirror.owner != owner as isize)
        {
            self.drop_page(key);
        }
        if let Some(mirror) = self.pages.get_mut(&key) {
            if mirror.placed != placed {
                mirror.placed = placed;
                show(mirror.thumbnail, placed);
            }
            return;
        }
        let mut thumbnail = 0;
        if unsafe { DwmRegisterThumbnail(owner, page, &raw mut thumbnail) } < 0 {
            log::debug!("a page can't be copied into its window for screen sharing");
            return;
        }
        if !show(thumbnail, placed) {
            unsafe { DwmUnregisterThumbnail(thumbnail) };
            return;
        }
        self.pages.insert(
            key,
            Mirror {
                owner: owner as isize,
                thumbnail,
                placed,
            },
        );
        covered_pages::page_shown();
    }

    fn follow_all_of(&mut self, owner: isize) {
        for page in pages_owned_by(owner) {
            self.follow(page as HWND);
        }
    }

    fn copied_into(&self, owner: isize) -> Vec<isize> {
        self.pages
            .iter()
            .filter(|(_, mirror)| mirror.owner == owner)
            .map(|(page, _)| *page)
            .collect()
    }

    fn forget(&mut self, owner: isize) {
        if !self.owners.remove(&owner) {
            return;
        }
        for page in self.copied_into(owner) {
            self.drop_page(page);
        }
        self.sync_hook();
    }

    fn sync_hook(&mut self) {
        if self.owners.is_empty() {
            if self.hook != 0 {
                unsafe { UnhookWindowsHookEx(self.hook as HHOOK) };
                self.hook = 0;
            }
        } else if self.hook == 0 {
            self.hook = unsafe {
                SetWindowsHookExW(
                    WH_CALLWNDPROCRET,
                    Some(window_moved),
                    std::ptr::null_mut(),
                    GetCurrentThreadId(),
                )
            } as isize;
            if self.hook == 0 {
                log::warn!("programs that share one window can't see its pages: the hook failed");
            }
        }
    }
}

struct Owned {
    owner: HWND,
    found: Vec<isize>,
}

unsafe extern "system" fn add_owned(window: HWND, data: LPARAM) -> i32 {
    let owned = unsafe { &mut *(data as *mut Owned) };
    if unsafe { GetWindow(window, GW_OWNER) } == owned.owner {
        owned.found.push(window as isize);
    }
    1
}

fn pages_owned_by(owner: isize) -> Vec<isize> {
    let mut owned = Owned {
        owner: owner as HWND,
        found: Vec::new(),
    };
    unsafe { EnumWindows(Some(add_owned), &raw mut owned as LPARAM) };
    owned.found
}

unsafe extern "system" fn window_moved(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let sent = unsafe { std::ptr::read_unaligned(lparam as *const CWPRETSTRUCT) };
        if matches!(sent.message, WM_WINDOWPOSCHANGED | WM_NCDESTROY) {
            let dropped = MIRRORS.try_with(|mirrors| {
                mirrors.try_borrow_mut().map_or_else(
                    |_| Vec::new(),
                    |mut mirrors| {
                        note(&mut mirrors, sent.hwnd, sent.message == WM_NCDESTROY);
                        std::mem::take(&mut mirrors.dropped)
                    },
                )
            });
            for page in dropped.unwrap_or_default() {
                covered_pages::page_gone(page);
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn note(mirrors: &mut Mirrors, window: HWND, gone: bool) {
    let key = window as isize;
    if gone {
        mirrors.drop_page(key);
        mirrors.forget(key);
    } else if mirrors.owners.contains(&key) {
        for page in mirrors.copied_into(key) {
            mirrors.follow(page as HWND);
        }
    } else {
        mirrors.follow(window);
    }
}

pub(crate) fn owners() -> Vec<isize> {
    MIRRORS.with_borrow(|mirrors| mirrors.owners.iter().copied().collect())
}

pub(crate) fn copied() -> Vec<(isize, isize)> {
    MIRRORS.with_borrow(|mirrors| {
        mirrors
            .pages
            .iter()
            .map(|(page, mirror)| (*page, mirror.owner))
            .collect()
    })
}

pub fn watch(owner: isize) {
    MIRRORS.with_borrow_mut(|mirrors| {
        if mirrors.owners.insert(owner) {
            mirrors.sync_hook();
            mirrors.follow_all_of(owner);
        }
    });
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_HIDE, SW_SHOWNA,
        SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::*;

    const FAR: i32 = -20_000;

    fn window(class: &str, at: Edges, owner: HWND) -> HWND {
        let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let registered = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..WNDCLASSW::default()
        };
        unsafe {
            RegisterClassW(&raw const registered);
            let made = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                at[0],
                at[1],
                at[2] - at[0],
                at[3] - at[1],
                owner,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            assert!(!made.is_null());
            ShowWindow(made, SW_SHOWNA);
            made
        }
    }

    fn placed(page: HWND) -> Option<Edges> {
        MIRRORS.with_borrow(|mirrors| {
            mirrors
                .pages
                .get(&(page as isize))
                .map(|mirror| mirror.placed)
        })
    }

    #[test]
    fn a_page_is_copied_into_its_window_wherever_it_goes_and_only_while_it_shows() {
        let owner = window(
            "ArdiaMirrorOwner",
            [FAR, FAR, FAR + 800, FAR + 600],
            std::ptr::null_mut(),
        );
        let page = window(
            "Chrome_WidgetWin_1",
            [FAR + 200, FAR + 50, FAR + 780, FAR + 590],
            owner,
        );
        assert_eq!(placed(page), None, "nothing is copied before the watch");
        watch(owner as isize);
        assert_eq!(placed(page), Some([200, 50, 780, 590]));

        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        unsafe {
            SetWindowPos(
                page,
                std::ptr::null_mut(),
                FAR + 100,
                FAR + 50,
                680,
                540,
                flags,
            )
        };
        assert_eq!(placed(page), Some([100, 50, 780, 590]));

        unsafe { ShowWindow(page, SW_HIDE) };
        assert_eq!(placed(page), None);
        unsafe { ShowWindow(page, SW_SHOWNA) };
        assert_eq!(placed(page), Some([100, 50, 780, 590]));

        unsafe {
            SetWindowPos(
                page,
                std::ptr::null_mut(),
                FAR - 5_000,
                FAR,
                680,
                540,
                flags,
            )
        };
        assert_eq!(placed(page), None, "a parked page isn't in the window");

        let menu = window(
            "ArdiaMirrorMenu",
            [FAR + 10, FAR + 10, FAR + 90, FAR + 90],
            owner,
        );
        assert_eq!(placed(menu), None, "only pages are copied");

        let late = window(
            "Chrome_WidgetWin_1",
            [FAR, FAR, FAR + 100, FAR + 100],
            owner,
        );
        assert_eq!(placed(late), Some([0, 0, 100, 100]));
        unsafe { DestroyWindow(late) };
        assert_eq!(placed(late), None);

        unsafe { DestroyWindow(owner) };
        MIRRORS.with_borrow(|mirrors| {
            assert!(mirrors.pages.is_empty());
            assert_eq!(mirrors.hook, 0);
        });
    }

    #[test]
    fn a_page_over_a_whole_screen_is_left_alone() {
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        let monitor = unsafe { MonitorFromWindow(std::ptr::null_mut(), MONITOR_DEFAULTTONEAREST) };
        assert_ne!(unsafe { GetMonitorInfoW(monitor, &raw mut screen) }, 0);
        let whole = edges(screen.rcMonitor);
        assert!(fills_a_screen(whole, std::ptr::null_mut()));
        assert!(!fills_a_screen(
            [whole[0], whole[1], whole[2], whole[3] - 1],
            std::ptr::null_mut()
        ));
    }
}
