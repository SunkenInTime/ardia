use std::cell::RefCell;
use std::sync::Weak;

use ardia_engine::EngineTabId;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_ROOT, GetAncestor, GetClientRect, IsWindowVisible, MSG, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};
use windows_sys::core::BOOL;

use crate::coordinator::AppCoordinator;

const HEADER_HEIGHT: f64 = 54.0;
const DRAG_DISTANCE: f64 = 3.0;

struct Press {
    token: u64,
    page: isize,
    owner: isize,
    at: (i32, i32),
    distance: f64,
    movable: bool,
}

#[derive(Default)]
struct Presses {
    app: Option<Weak<AppCoordinator>>,
    held: Option<Press>,
    last: u64,
}

impl Presses {
    fn begin(&mut self, press: Press) -> u64 {
        self.last += 1;
        self.held = Some(Press {
            token: self.last,
            ..press
        });
        self.last
    }

    fn answered(&mut self, token: u64, movable: bool) {
        match self.held.as_mut().filter(|press| press.token == token) {
            Some(press) if movable => press.movable = true,
            Some(_) => self.held = None,
            None => {}
        }
    }

    fn pointer(&mut self, page: isize, held: bool, at: (i32, i32)) -> Option<isize> {
        let press = self.held.as_ref()?;
        let same = held && page == press.page;
        let starts = same && press.movable && moved(press.at, at, press.distance);
        let owner = press.owner;
        if !same || starts {
            self.held = None;
        }
        starts.then_some(owner)
    }
}

thread_local! {
    static PRESSES: RefCell<Presses> = RefCell::new(Presses::default());
}

pub(crate) struct Spot {
    pub owner: isize,
    pub scale: f64,
    pub tab: EngineTabId,
    pub any_site: bool,
}

pub(crate) fn press_now() -> Option<f64> {
    Some(unsafe { GetTickCount64() } as f64 / 1000.0)
}

pub(crate) fn install(app: Weak<AppCoordinator>) {
    PRESSES.with_borrow_mut(|presses| presses.app = Some(app));
}

fn screen_point(event: &MSG) -> (i32, i32) {
    let mut at = POINT {
        x: i32::from(event.lParam as i16),
        y: i32::from((event.lParam >> 16) as i16),
    };
    unsafe { ClientToScreen(event.hwnd, &mut at) };
    (at.x, at.y)
}

unsafe extern "system" fn collect_page_view(window: HWND, found: LPARAM) -> BOOL {
    if crate::page_keys::is_page_view(window) && unsafe { IsWindowVisible(window) } != 0 {
        unsafe { &mut *(found as *mut Vec<HWND>) }.push(window);
    }
    1
}

fn only_page_view(root: HWND) -> Option<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        EnumChildWindows(root, Some(collect_page_view), &raw mut found as LPARAM);
    }
    match found[..] {
        [view] => Some(view),
        _ => None,
    }
}

fn header_share(point: (i32, i32), size: (i32, i32), scale: f64) -> Option<(f64, f64)> {
    let header = (HEADER_HEIGHT * scale).min(f64::from(size.1));
    let inside = point.0 >= 0 && point.0 < size.0 && point.1 >= 0 && f64::from(point.1) < header;
    inside.then(|| {
        (
            f64::from(point.0) / f64::from(size.0),
            f64::from(point.1) / f64::from(size.1),
        )
    })
}

fn moved(from: (i32, i32), to: (i32, i32), distance: f64) -> bool {
    f64::from(to.0 - from.0).hypot(f64::from(to.1 - from.1)) > distance
}

fn pressed(event: &MSG, spot: impl FnOnce(&AppCoordinator, &MSG) -> Option<Spot>) -> Option<()> {
    let app = PRESSES.with_borrow(|presses| presses.app.as_ref().and_then(Weak::upgrade))?;
    let spot = spot(&app, event)?;
    let root = unsafe { GetAncestor(event.hwnd, GA_ROOT) };
    let view = only_page_view(root)?;
    let at = screen_point(event);
    let mut client = RECT::default();
    let mut inside = POINT { x: at.0, y: at.1 };
    unsafe {
        GetClientRect(view, &mut client);
        ScreenToClient(view, &mut inside);
    }
    let size = (client.right, client.bottom);
    let (x, y) = header_share((inside.x, inside.y), size, spot.scale)?;
    let engine = app.engine()?;
    let token = PRESSES.with_borrow_mut(|presses| {
        presses.begin(Press {
            token: 0,
            page: root as isize,
            owner: spot.owner,
            at,
            distance: DRAG_DISTANCE * spot.scale,
            movable: false,
        })
    });
    let code = crate::page_window_drag::hit_test_code(x, y, spot.any_site);
    app.spawn(async move {
        let movable = engine.page_window_drag_hit(spot.tab, 0.0, &code).await == Ok(true);
        PRESSES.with_borrow_mut(|presses| presses.answered(token, movable));
    });
    Some(())
}

pub(crate) fn window_to_move(
    event: &MSG,
    spot: impl FnOnce(&AppCoordinator, &MSG) -> Option<Spot>,
) -> Option<isize> {
    match event.message {
        WM_LBUTTONDOWN => {
            forget();
            if event.wParam == MK_LBUTTON as usize {
                let _ = pressed(event, spot);
            }
            None
        }
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
            forget();
            None
        }
        WM_MOUSEMOVE => PRESSES.with_borrow_mut(|presses| {
            presses.held.as_ref()?;
            let page = unsafe { GetAncestor(event.hwnd, GA_ROOT) } as isize;
            let held = event.wParam & MK_LBUTTON as usize != 0;
            presses.pointer(page, held, screen_point(event))
        }),
        _ => None,
    }
}

fn forget() {
    PRESSES.with_borrow_mut(|presses| presses.held = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: isize = 7;
    const OWNER: isize = 3;

    fn press() -> Press {
        Press {
            token: 0,
            page: PAGE,
            owner: OWNER,
            at: (10, 10),
            distance: 3.0,
            movable: false,
        }
    }

    #[test]
    fn only_the_top_of_a_page_moves_the_window_at_every_scale() {
        let page = (1000, 800);
        assert_eq!(header_share((500, 40), page, 1.0), Some((0.5, 0.05)));
        assert_eq!(header_share((500, 53), page, 1.0), Some((0.5, 0.06625)));
        assert_eq!(header_share((500, 54), page, 1.0), None);
        assert!(header_share((500, 80), page, 1.5).is_some());
        assert_eq!(header_share((500, 81), page, 1.5), None);
        assert_eq!(header_share((-1, 10), page, 1.0), None);
        assert_eq!(header_share((1000, 10), page, 1.0), None);
        assert_eq!(header_share((10, 10), (0, 0), 1.0), None);
    }

    #[test]
    fn a_shaky_click_is_not_a_drag() {
        assert!(!moved((10, 10), (12, 12), 3.0));
        assert!(moved((10, 10), (14, 10), 3.0));
        assert!(!moved((10, 10), (14, 10), 6.0));
        assert!(moved((-1900, 10), (-1910, 10), 3.0));
    }

    #[test]
    fn every_order_of_answer_travel_and_release_moves_once_and_never_after_the_release() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Event {
            Yes,
            No,
            Travel,
            Jitter,
            OtherPage,
            Release,
            Again,
        }
        use Event::*;
        let all = [Yes, No, Travel, Jitter, OtherPage, Release, Again];
        let steps = all.len();
        for order in 0..steps.pow(5) {
            let events: Vec<Event> = (0..5).map(|n| all[order / steps.pow(n) % steps]).collect();
            let mut presses = Presses::default();
            let first = presses.begin(press());
            let (mut open, mut agreed, mut asked) = (true, false, first);
            for event in &events {
                let started = match event {
                    Yes | No => {
                        presses.answered(first, *event == Yes);
                        if asked == first {
                            agreed |= open && *event == Yes;
                            open &= *event == Yes;
                        }
                        None
                    }
                    Travel => presses.pointer(PAGE, true, (40, 10)),
                    Jitter => presses.pointer(PAGE, true, (11, 11)),
                    OtherPage => presses.pointer(PAGE + 1, true, (40, 10)),
                    Release => presses.pointer(PAGE, false, (40, 10)),
                    Again => {
                        asked = presses.begin(press());
                        (open, agreed) = (true, false);
                        None
                    }
                };
                let expected = *event == Travel && open && agreed;
                assert_eq!(started, expected.then_some(OWNER), "{events:?}");
                if expected || matches!(event, OtherPage | Release) {
                    open = false;
                }
            }
        }
    }
}
