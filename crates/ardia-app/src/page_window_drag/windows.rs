use std::cell::RefCell;
use std::sync::Weak;

use ardia_engine::EngineTabId;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCAPTION, MSG, PostMessageW, SC_MOVE, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_SYSCOMMAND,
};

use crate::coordinator::AppCoordinator;

const HEADER_HEIGHT: f64 = 54.0;
const DRAG_DISTANCE: f64 = 3.0;

struct Press {
    token: u64,
    page: usize,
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

fn client_point(event: &MSG) -> (i32, i32) {
    (
        i32::from(event.lParam as i16),
        i32::from((event.lParam >> 16) as i16),
    )
}

fn screen_point(event: &MSG) -> (i32, i32) {
    let (x, y) = client_point(event);
    let mut at = POINT { x, y };
    unsafe { ClientToScreen(event.hwnd, &mut at) };
    (at.x, at.y)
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

fn pressed(event: &MSG, spot: impl FnOnce(&AppCoordinator, &MSG) -> Option<Spot>) {
    let Some(app) = PRESSES.with_borrow(|presses| presses.app.as_ref().and_then(Weak::upgrade))
    else {
        return;
    };
    let mut client = RECT::default();
    unsafe { GetClientRect(event.hwnd, &mut client) };
    let Some(spot) = spot(&app, event) else {
        return;
    };
    let Some((x, y)) = header_share(
        client_point(event),
        (client.right, client.bottom),
        spot.scale,
    ) else {
        return;
    };
    let Some(engine) = app.engine() else {
        return;
    };
    let token = PRESSES.with_borrow_mut(|presses| {
        presses.last += 1;
        presses.held = Some(Press {
            token: presses.last,
            page: event.hwnd as usize,
            owner: spot.owner,
            at: screen_point(event),
            distance: DRAG_DISTANCE * spot.scale,
            movable: false,
        });
        presses.last
    });
    let code = crate::page_window_drag::hit_test_code(x, y, spot.any_site);
    app.spawn(async move {
        let movable = engine
            .page_window_drag_hit(spot.tab, press_now().unwrap_or_default(), &code)
            .await
            == Ok(true);
        PRESSES.with_borrow_mut(|presses| {
            match presses.held.as_mut().filter(|press| press.token == token) {
                Some(press) if movable => press.movable = true,
                Some(_) => presses.held = None,
                None => {}
            }
        });
    });
}

pub(crate) fn consume(
    event: &MSG,
    spot: impl FnOnce(&AppCoordinator, &MSG) -> Option<Spot>,
) -> bool {
    match event.message {
        WM_LBUTTONDOWN => {
            forget();
            if event.wParam == MK_LBUTTON as usize {
                pressed(event, spot);
            }
            false
        }
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
            forget();
            false
        }
        WM_MOUSEMOVE => {
            let owner = PRESSES.with_borrow_mut(|presses| {
                let press = presses.held.as_ref()?;
                if event.wParam & MK_LBUTTON as usize == 0 || press.page != event.hwnd as usize {
                    presses.held = None;
                    return None;
                }
                let starts = press.movable && moved(press.at, screen_point(event), press.distance);
                let owner = press.owner;
                starts.then(|| {
                    presses.held = None;
                    owner
                })
            });
            let Some(owner) = owner else {
                return false;
            };
            ardia_telemetry::counts::count("window_drags_native");
            log::debug!("a drag from the top of a page moves its window");
            unsafe {
                ReleaseCapture();
                PostMessageW(owner as _, WM_SYSCOMMAND, (SC_MOVE | HTCAPTION) as usize, 0);
            }
            true
        }
        _ => false,
    }
}

fn forget() {
    PRESSES.with_borrow_mut(|presses| presses.held = None);
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
