use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, GetWindowRgn, RGN_ERROR, SetWindowRgn,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPSTRUCT, CallNextHookEx, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, GA_ROOTOWNER, GetAncestor, GetClientRect, GetForegroundWindow,
    HC_ACTION, HHOOK, IsIconic, IsWindow, IsWindowVisible, KillTimer, OBJID_WINDOW, SIZE_MINIMIZED,
    SIZE_RESTORED, SendMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROC,
    WINEVENT_OUTOFCONTEXT, WM_ACTIVATE, WM_NCACTIVATE, WM_SIZE,
};

mod capturing;
mod cover;
mod listening;
mod picture;

const LOOK_MS: u32 = 1_000;
const GLANCE_MS: u32 = 10;
const FIRST_PICTURE_MS: u64 = 100;
const DRIVEN_LATELY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rest {
    Resting,
    Waking { shown_at: u64 },
}

#[derive(Default)]
struct Covered {
    pages: HashMap<isize, (isize, Rest)>,
    pictures: HashMap<isize, picture::Picture>,
    covered_last_time: HashSet<isize>,
    looks: usize,
    glance: usize,
    reveal: usize,
    hooks: Vec<isize>,
    before_messages: isize,
    out_of_sight: HashSet<isize>,
    hidden_last_time: HashSet<isize>,
    followed: BTreeSet<u32>,
}

thread_local! {
    static COVERED: RefCell<Covered> = RefCell::default();
}

fn hide_from_the_screen(window: HWND, on: bool) -> bool {
    let value = i32::from(on);
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK as u32,
            (&raw const value).cast(),
            size_of::<i32>() as u32,
        ) >= 0
    }
}

fn keeping_its_shape(window: HWND, change: impl FnOnce()) {
    unsafe {
        let shape = CreateRectRgn(0, 0, 0, 0);
        let shaped = GetWindowRgn(window, shape) != RGN_ERROR;
        change();
        if !shaped || SetWindowRgn(window, shape, 1) == 0 {
            DeleteObject(shape);
        }
    }
}

fn tell(page: HWND, drawing: bool) {
    if ardia_webkit::page::draw_while_covered(page as isize, drawing) {
        return;
    }
    let mut client = RECT::default();
    unsafe { GetClientRect(page, &raw mut client) };
    let (state, size) = if drawing {
        let size = (client.right & 0xFFFF) | ((client.bottom & 0xFFFF) << 16);
        (SIZE_RESTORED, size as LPARAM)
    } else {
        (SIZE_MINIMIZED, 0)
    };
    keeping_its_shape(page, || unsafe {
        SendMessageW(page, WM_SIZE, state as WPARAM, size);
    });
}

fn rest(page: isize, owner: isize) {
    let window = page as HWND;
    let Some(picture) = picture::take(window, owner as HWND) else {
        return;
    };
    if !hide_from_the_screen(window, true) {
        return;
    }
    COVERED.with_borrow_mut(|covered| {
        covered.pictures.insert(page, picture);
        covered.pages.insert(page, (owner, Rest::Resting));
    });
    tell(window, false);
    log::debug!("a page rests while other windows cover it");
}

fn wake(page: isize) {
    let shown_at = unsafe { GetTickCount64() } + FIRST_PICTURE_MS;
    let slept = COVERED.with_borrow_mut(|covered| match covered.pages.get_mut(&page) {
        Some((_, rest)) if *rest == Rest::Resting => {
            *rest = Rest::Waking { shown_at };
            true
        }
        _ => false,
    });
    if slept {
        tell(page as HWND, true);
        arm(
            |covered| &mut covered.reveal,
            FIRST_PICTURE_MS as u32,
            reveal,
        );
        log::debug!("a covered page draws again");
    }
}

fn reveal_now(page: isize) {
    let window = page as HWND;
    if unsafe { IsWindow(window) } != 0 {
        hide_from_the_screen(window, false);
    }
    let picture = COVERED.with_borrow_mut(|covered| covered.pictures.remove(&page));
    drop(picture);
}

type WhenSightChanges = std::rc::Rc<dyn Fn()>;

thread_local! {
    static WHEN_SIGHT_CHANGES: RefCell<Option<WhenSightChanges>> = const { RefCell::new(None) };
}

pub(crate) fn when_sight_changes(changed: impl Fn() + 'static) {
    WHEN_SIGHT_CHANGES.with_borrow_mut(|when| *when = Some(std::rc::Rc::new(changed)));
}

fn shows_nothing(owner: isize) -> bool {
    let window = owner as HWND;
    unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 }
}

pub(crate) fn in_sight(owner: isize) -> bool {
    !shows_nothing(owner) && COVERED.with_borrow(|covered| !covered.out_of_sight.contains(&owner))
}

fn settled_out_of_sight(
    hidden: &HashSet<isize>,
    gone: impl Fn(isize) -> bool,
    before: &HashSet<isize>,
    last: &HashSet<isize>,
) -> HashSet<isize> {
    hidden
        .iter()
        .copied()
        .filter(|owner| gone(*owner) || before.contains(owner) || last.contains(owner))
        .collect()
}

fn note_sight(a_look: bool) {
    let hidden: HashSet<isize> = crate::page_mirror::owners()
        .into_iter()
        .filter(|owner| shows_nothing(*owner) || covers_of(*owner, *owner).is_some())
        .collect();
    let changed = COVERED.with_borrow_mut(|covered| {
        let now = settled_out_of_sight(
            &hidden,
            shows_nothing,
            &covered.hidden_last_time,
            &covered.out_of_sight,
        );
        if a_look {
            covered.hidden_last_time = hidden;
        } else {
            covered
                .hidden_last_time
                .retain(|owner| hidden.contains(owner));
        }
        std::mem::replace(&mut covered.out_of_sight, now.clone()) != now
    });
    if changed && let Some(told) = WHEN_SIGHT_CHANGES.with_borrow(Clone::clone) {
        told();
    }
}

type Tick = unsafe extern "system" fn(HWND, u32, usize, u32);

fn arm(slot: fn(&mut Covered) -> &mut usize, after: u32, tick: Tick) {
    COVERED.with_borrow_mut(|covered| {
        let timer = slot(covered);
        if *timer == 0 {
            *timer = unsafe { SetTimer(std::ptr::null_mut(), 0, after, Some(tick)) };
        }
    });
}

fn disarm(slot: fn(&mut Covered) -> &mut usize) {
    let timer = COVERED.with_borrow_mut(|covered| std::mem::take(slot(covered)));
    if timer != 0 {
        unsafe { KillTimer(std::ptr::null_mut(), timer) };
    }
}

unsafe extern "system" fn reveal(_: HWND, _: u32, _: usize, _: u32) {
    disarm(|covered| &mut covered.reveal);
    let now = unsafe { GetTickCount64() };
    let (due, left) = COVERED.with_borrow_mut(|covered| {
        let waking = |rest: &Rest| matches!(rest, Rest::Waking { .. });
        let due: Vec<isize> = covered
            .pages
            .iter()
            .filter(|(_, (_, rest))| matches!(rest, Rest::Waking { shown_at } if *shown_at <= now))
            .map(|(page, _)| *page)
            .collect();
        for page in &due {
            covered.pages.remove(page);
        }
        (due, covered.pages.values().any(|(_, rest)| waking(rest)))
    });
    for page in due {
        reveal_now(page);
    }
    if left {
        arm(|covered| &mut covered.reveal, GLANCE_MS, reveal);
    }
    follow_covers(None);
}

fn someone_needs_the_picture() -> bool {
    !listening::nobody()
        || crate::control_ops::devtools::live_sessions() > 0
        || !crate::control_tabs::holds_left().is_empty()
        || crate::page_calls::any_within(DRIVEN_LATELY)
}

fn covers_of(page: isize, owner: isize) -> Option<BTreeSet<u32>> {
    let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) } as isize;
    if front == owner {
        return None;
    }
    cover::over(page as HWND, owner as HWND)
}

unsafe extern "system" fn look(_: HWND, _: u32, _: usize, _: u32) {
    note_sight(true);
    let copied = crate::page_mirror::copied();
    if copied.is_empty() {
        disarm(|covered| &mut covered.looks);
    }
    let covered_now: HashMap<isize, (isize, BTreeSet<u32>)> = copied
        .into_iter()
        .filter_map(|(page, owner)| Some((page, (owner, covers_of(page, owner)?))))
        .collect();
    let (resting, last_time) = COVERED.with_borrow_mut(|covered| {
        let now = covered_now.keys().copied().collect();
        (
            covered.pages.clone(),
            std::mem::replace(&mut covered.covered_last_time, now),
        )
    });
    if !covered_now.is_empty() {
        listening::ask();
    }
    let needed = !covered_now.is_empty() && someone_needs_the_picture();
    for page in resting.keys() {
        if needed || !covered_now.contains_key(page) {
            wake(*page);
        }
    }
    if !needed {
        for (page, (owner, _)) in &covered_now {
            if !resting.contains_key(page) && last_time.contains(page) {
                rest(*page, *owner);
            }
        }
    }
    let by = covered_now
        .into_iter()
        .filter(|(page, _)| is_resting(*page))
        .flat_map(|(_, (_, by))| by)
        .collect();
    follow_covers(Some(by));
}

unsafe extern "system" fn glance(_: HWND, _: u32, _: usize, _: u32) {
    disarm(|covered| &mut covered.glance);
    note_sight(false);
    for (page, owner) in resting() {
        if covers_of(page, owner).is_none() {
            wake(page);
        }
    }
}

fn resting() -> Vec<(isize, isize)> {
    COVERED.with_borrow(|covered| {
        covered
            .pages
            .iter()
            .filter(|(_, (_, rest))| *rest == Rest::Resting)
            .map(|(page, (owner, _))| (*page, *owner))
            .collect()
    })
}

fn is_resting(page: isize) -> bool {
    COVERED.with_borrow(|covered| {
        covered
            .pages
            .get(&page)
            .is_some_and(|(_, rest)| *rest == Rest::Resting)
    })
}

unsafe extern "system" fn something_moved(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if !window.is_null() && object == OBJID_WINDOW && child == 0 {
        arm(|covered| &mut covered.glance, GLANCE_MS, glance);
    }
}

unsafe extern "system" fn before_a_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let sent = unsafe { std::ptr::read_unaligned(lparam as *const CWPSTRUCT) };
        if matches!(sent.message, WM_NCACTIVATE | WM_ACTIVATE) && sent.wParam & 0xFFFF != 0 {
            for (page, owner) in resting() {
                if [page, owner].contains(&(sent.hwnd as isize)) {
                    wake(page);
                }
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn watch_for_use(wanted: bool) {
    let hook = COVERED.with_borrow(|covered| covered.before_messages);
    if wanted == (hook != 0) {
        return;
    }
    let hook = unsafe {
        if wanted {
            SetWindowsHookExW(
                WH_CALLWNDPROC,
                Some(before_a_message),
                std::ptr::null_mut(),
                GetCurrentThreadId(),
            ) as isize
        } else {
            UnhookWindowsHookEx(hook as HHOOK);
            0
        }
    };
    COVERED.with_borrow_mut(|covered| covered.before_messages = hook);
}

fn follow_covers(by: Option<BTreeSet<u32>>) {
    let wanted = !resting().is_empty();
    watch_for_use(wanted);
    let stale = COVERED.with_borrow_mut(|covered| {
        let same =
            !covered.hooks.is_empty() && by.as_ref().is_none_or(|by| *by == covered.followed);
        if wanted && (same || by.is_none()) {
            return Vec::new();
        }
        std::mem::take(&mut covered.hooks)
    });
    for hook in &stale {
        unsafe { UnhookWinEvent(*hook as HWINEVENTHOOK) };
    }
    let Some(by) = by.filter(|_| wanted) else {
        return;
    };
    if COVERED.with_borrow(|covered| !covered.hooks.is_empty()) {
        return;
    }
    let anyone = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, 0),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, 0),
    ];
    let covering = by
        .iter()
        .map(|process| (EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, *process));
    let hooks = anyone
        .into_iter()
        .chain(covering)
        .map(|(from, to, process)| unsafe {
            SetWinEventHook(
                from,
                to,
                std::ptr::null_mut(),
                Some(something_moved),
                process,
                0,
                WINEVENT_OUTOFCONTEXT,
            ) as isize
        })
        .filter(|hook| *hook != 0)
        .collect();
    COVERED.with_borrow_mut(|covered| {
        covered.hooks = hooks;
        covered.followed = by;
    });
}

pub(crate) fn page_shown() {
    arm(|covered| &mut covered.glance, GLANCE_MS, glance);
    arm(|covered| &mut covered.looks, LOOK_MS, look);
}

pub(crate) fn page_gone(page: isize) {
    arm(|covered| &mut covered.glance, GLANCE_MS, glance);
    let rest = COVERED.with_borrow_mut(|covered| {
        covered.covered_last_time.remove(&page);
        covered.pages.remove(&page).map(|(_, rest)| rest)
    });
    let Some(rest) = rest else {
        return;
    };
    let window = page as HWND;
    if rest == Rest::Resting && unsafe { IsWindow(window) } != 0 {
        tell(window, true);
    }
    reveal_now(page);
    follow_covers(None);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_SHOWNA, ShowWindow,
        WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::*;

    const FAR: i32 = -20_000;

    thread_local! {
        static LAST_SIZE: Cell<Option<(u32, isize)>> = const { Cell::new(None) };
    }

    unsafe extern "system" fn page_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_SIZE {
            LAST_SIZE.set(Some((wparam as u32, lparam)));
            unsafe { SetWindowRgn(window, std::ptr::null_mut(), 0) };
            return 0;
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn window(class: *const u16, owner: HWND, width: i32, height: i32) -> HWND {
        unsafe {
            let made = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class,
                std::ptr::null(),
                WS_POPUP,
                FAR,
                FAR,
                width,
                height,
                owner,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            assert!(!made.is_null());
            ShowWindow(made, SW_SHOWNA);
            made
        }
    }

    fn page_and_owner() -> (HWND, HWND) {
        let class = windows_sys::w!("ArdiaCoveredPageTest");
        let registered = WNDCLASSW {
            lpfnWndProc: Some(page_proc),
            hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
            lpszClassName: class,
            ..WNDCLASSW::default()
        };
        unsafe { RegisterClassW(&raw const registered) };
        let owner = window(class, std::ptr::null_mut(), 400, 300);
        let page = window(class, owner, 320, 200);
        unsafe { SetWindowRgn(page, CreateRectRgn(0, 0, 100, 50), 0) };
        (page, owner)
    }

    fn shape_of(window: HWND) -> [i32; 4] {
        let mut frame = RECT::default();
        unsafe {
            windows_sys::Win32::Graphics::Gdi::GetWindowRgnBox(window, &raw mut frame);
        }
        [frame.left, frame.top, frame.right, frame.bottom]
    }

    fn pictures() -> usize {
        COVERED.with_borrow(|covered| covered.pictures.len())
    }

    #[test]
    fn a_resting_page_stops_out_of_sight_and_wakes_before_its_window_is_used() {
        let (page, owner) = page_and_owner();
        rest(page as isize, owner as isize);
        assert!(is_resting(page as isize));
        assert_eq!(LAST_SIZE.get(), Some((SIZE_MINIMIZED, 0)));
        assert!(cover::cloaked(page));
        assert_eq!(pictures(), 1);
        assert_eq!(shape_of(page), [0, 0, 100, 50], "its shape is put back");

        follow_covers(Some(BTreeSet::new()));
        unsafe { SendMessageW(owner, WM_NCACTIVATE, 0, 0) };
        assert!(is_resting(page as isize), "losing focus wakes nothing");
        unsafe { SendMessageW(owner, WM_NCACTIVATE, 1, 0) };
        assert!(!is_resting(page as isize));
        assert_eq!(LAST_SIZE.get(), Some((SIZE_RESTORED, (200 << 16) | 320)));
        assert!(cover::cloaked(page), "its picture shows until it has drawn");
        assert_eq!(pictures(), 1);

        std::thread::sleep(Duration::from_millis(FIRST_PICTURE_MS + 20));
        unsafe { reveal(std::ptr::null_mut(), 0, 0, 0) };
        assert!(!cover::cloaked(page));
        assert_eq!(pictures(), 0);
        assert_eq!(shape_of(page), [0, 0, 100, 50]);
        COVERED.with_borrow(|covered| {
            assert!(covered.pages.is_empty() && covered.hooks.is_empty());
            assert_eq!(covered.before_messages, 0);
        });
        unsafe { DestroyWindow(owner) };
    }

    #[test]
    fn a_window_counts_as_hidden_after_two_looks_or_at_once_when_it_is_gone() {
        let set = |windows: &[isize]| windows.iter().copied().collect::<HashSet<isize>>();
        let none = set(&[]);
        let settle = |hidden: &[isize], before: &HashSet<isize>, last: &HashSet<isize>| {
            settled_out_of_sight(&set(hidden), |window| window == 9, before, last)
        };
        assert_eq!(settle(&[1, 9], &none, &none), set(&[9]));
        assert_eq!(settle(&[1], &set(&[1]), &none), set(&[1]));
        assert_eq!(settle(&[1], &none, &set(&[1])), set(&[1]));
        assert_eq!(settle(&[], &set(&[1]), &set(&[1])), none);
    }

    #[test]
    fn a_page_hidden_or_closed_while_it_rests_leaves_nothing_behind() {
        let (page, owner) = page_and_owner();
        rest(page as isize, owner as isize);
        page_gone(page as isize);
        assert!(!cover::cloaked(page));
        assert_eq!(LAST_SIZE.get().map(|(state, _)| state), Some(SIZE_RESTORED));
        assert_eq!(pictures(), 0);

        rest(page as isize, owner as isize);
        unsafe { DestroyWindow(owner) };
        page_gone(page as isize);
        assert_eq!(pictures(), 0);
        assert!(resting().is_empty());
    }
}
