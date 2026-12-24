use std::collections::BTreeSet;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    COMPLEXREGION, CreateRectRgn, DeleteObject, GetWindowRgn, NULLREGION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetForegroundWindow,
    GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, LWA_ALPHA, LWA_COLORKEY,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_CAPTION,
    WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_THICKFRAME,
};

pub(super) type Edges = [i32; 4];

fn empty(at: Edges) -> bool {
    at[0] >= at[2] || at[1] >= at[3]
}

fn shared(a: Edges, b: Edges) -> Edges {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

pub(super) fn still_seen(seen: Vec<Edges>, over: Edges) -> Vec<Edges> {
    seen.into_iter()
        .flat_map(|part| {
            let hidden = shared(part, over);
            if empty(hidden) {
                return vec![part];
            }
            [
                [part[0], part[1], part[2], hidden[1]],
                [part[0], hidden[3], part[2], part[3]],
                [part[0], hidden[1], hidden[0], hidden[3]],
                [hidden[2], hidden[1], part[2], hidden[3]],
            ]
            .into_iter()
            .filter(|left| !empty(*left))
            .collect()
        })
        .collect()
}

fn edges(rect: RECT) -> Edges {
    [rect.left, rect.top, rect.right, rect.bottom]
}

pub(super) fn cloaked(window: HWND) -> bool {
    let mut value = 0u32;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&raw mut value).cast(),
            size_of::<u32>() as u32,
        )
    };
    read >= 0 && value != 0
}

fn painted_frame(window: HWND) -> Option<Edges> {
    let mut frame = RECT::default();
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    };
    (read >= 0 || unsafe { GetWindowRect(window, &raw mut frame) } != 0).then(|| edges(frame))
}

fn see_through(window: HWND) -> bool {
    let mut alpha = 0u8;
    let mut flags = 0u32;
    let read = unsafe {
        GetLayeredWindowAttributes(window, std::ptr::null_mut(), &raw mut alpha, &raw mut flags)
    };
    read == 0 || flags & LWA_COLORKEY != 0 || (flags & LWA_ALPHA != 0 && alpha < u8::MAX)
}

fn cut_to_a_shape(window: HWND) -> bool {
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(window, region);
        DeleteObject(region);
        kind == COMPLEXREGION || kind == NULLREGION
    }
}

fn hides_what_is_behind(window: HWND) -> bool {
    if unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } || cloaked(window) {
        return false;
    }
    let extra = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    if extra & WS_EX_TRANSPARENT != 0 || (extra & WS_EX_LAYERED != 0 && see_through(window)) {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    let framed = style & WS_CAPTION == WS_CAPTION || style & WS_THICKFRAME != 0;
    (framed || window == unsafe { GetForegroundWindow() }) && !cut_to_a_shape(window)
}

fn desktop() -> Edges {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        [
            left,
            top,
            left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        ]
    }
}

struct Search {
    page: HWND,
    owner: HWND,
    seen: Vec<Edges>,
    by: BTreeSet<u32>,
}

unsafe extern "system" fn look_at(window: HWND, data: LPARAM) -> i32 {
    let search = unsafe { &mut *(data as *mut Search) };
    if window == search.page || window == search.owner {
        return 0;
    }
    if unsafe { GetAncestor(window, GA_ROOTOWNER) } == search.owner || !hides_what_is_behind(window)
    {
        return 1;
    }
    let Some(frame) = painted_frame(window) else {
        return 1;
    };
    if search.seen.iter().all(|part| empty(shared(*part, frame))) {
        return 1;
    }
    search.seen = still_seen(std::mem::take(&mut search.seen), frame);
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &raw mut process) };
    search.by.insert(process);
    i32::from(!search.seen.is_empty())
}

pub(super) fn over(page: HWND, owner: HWND) -> Option<BTreeSet<u32>> {
    if cloaked(owner) {
        return Some(BTreeSet::new());
    }
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(page, &raw mut frame) } == 0 {
        return None;
    }
    let on_screen = shared(edges(frame), desktop());
    if empty(on_screen) {
        return None;
    }
    let mut search = Search {
        page,
        owner,
        seen: vec![on_screen],
        by: BTreeSet::new(),
    };
    unsafe { EnumWindows(Some(look_at), &raw mut search as LPARAM) };
    search.seen.is_empty().then_some(search.by)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Edges = [100, 100, 500, 400];

    fn after(covers: &[Edges]) -> Vec<Edges> {
        covers
            .iter()
            .fold(vec![PAGE], |seen, over| still_seen(seen, *over))
    }

    #[test]
    fn a_page_is_covered_only_when_every_part_of_it_is() {
        assert!(after(&[PAGE]).is_empty());
        assert!(after(&[[0, 0, 900, 900]]).is_empty());
        assert!(after(&[[0, 0, 300, 900], [300, 0, 900, 900]]).is_empty());
        assert_eq!(after(&[[0, 0, 499, 900]]), vec![[499, 100, 500, 400]]);
        assert_eq!(after(&[[500, 0, 900, 900]]), vec![PAGE]);
        assert_eq!(after(&[]), vec![PAGE]);
    }

    #[test]
    fn what_is_left_matches_a_count_of_every_point() {
        let covers: Vec<Edges> = (0..5)
            .map(|at| [90 + at * 37, 80 + at * 51, 190 + at * 61, 230 + at * 23])
            .collect();
        let inside = |at: Edges, x: i32, y: i32| at[0] <= x && x < at[2] && at[1] <= y && y < at[3];
        for count in 0..=covers.len() {
            let left = after(&covers[..count]);
            for x in PAGE[0]..PAGE[2] {
                for y in PAGE[1]..PAGE[3] {
                    let seen = !covers[..count].iter().any(|over| inside(*over, x, y));
                    let parts = left.iter().filter(|part| inside(**part, x, y)).count();
                    assert_eq!(parts, usize::from(seen), "{count} covers at {x},{y}");
                }
            }
        }
    }
}
