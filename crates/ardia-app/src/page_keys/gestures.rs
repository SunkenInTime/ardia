use std::cell::Cell;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MSG, SendMessageW, WM_KEYDOWN, WM_MOUSEMOVE, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use super::{gesture_trail, hosted_page_owner, with_hosted_page};
use crate::mouse_gestures::{self, Point, Release, Site, Tracker, Verdict, tracker};

thread_local! {
    static PRESS: Cell<Option<(MSG, f64)>> = const { Cell::new(None) };
}

fn point(event: &MSG, scale: f64) -> Point {
    Point::new(
        f64::from(event.lParam as i16) / scale,
        -f64::from((event.lParam >> 16) as i16) / scale,
    )
}

fn target(event: &MSG) -> Option<(Site, f64)> {
    let owner = hosted_page_owner(event.hwnd)?;
    if crate::page_inert::is_inert(owner) {
        return None;
    }
    with_hosted_page(event, owner, |view, position, window, _| {
        let tab = view.hosted_page_at(position, window)?;
        let id = view.window_id();
        crate::mouse_gestures::admits(view.state(), id, &tab).then(|| {
            (
                Site {
                    window: id.clone(),
                    tab,
                    page: event.hwnd as usize,
                },
                f64::from(window.scale_factor()),
            )
        })
    })?
}

fn finish_capture(press: &MSG) {
    PRESS.set(None);
    gesture_trail::close();
    if unsafe { GetCapture() } == press.hwnd {
        unsafe { ReleaseCapture() };
    }
}

pub(super) fn consume(event: &MSG) -> bool {
    let message = event.message;
    if matches!(message, WM_RBUTTONDOWN | WM_RBUTTONDBLCLK) {
        if let Some((press, _)) = PRESS.take() {
            finish_capture(&press);
            tracker(Tracker::clear);
        }
        if !mouse_gestures::enabled()
            || event.wParam != 2
            || super::MODIFIERS
                .iter()
                .any(|&key| unsafe { super::GetKeyState(i32::from(key)) < 0 })
            || !unsafe { GetCapture() }.is_null()
        {
            return false;
        }
        let Some((site, scale)) = target(event) else {
            return false;
        };
        unsafe { SetCapture(event.hwnd) };
        if unsafe { GetCapture() } != event.hwnd {
            return false;
        }
        let at = point(event, scale);
        tracker(|t| t.press(f64::from(event.time) / 1000., Some(site), at, at, false));
        PRESS.set(Some((*event, scale)));
        return true;
    }
    let Some((press, scale)) = PRESS.get() else {
        return false;
    };
    if unsafe { GetCapture() } != press.hwnd || (message == WM_MOUSEMOVE && event.wParam & 2 == 0) {
        finish_capture(&press);
        tracker(Tracker::clear);
        return false;
    }
    if message == WM_KEYDOWN && event.wParam == usize::from(super::VK_ESCAPE) {
        gesture_trail::close();
        return tracker(Tracker::cancel);
    }
    if event.hwnd != press.hwnd {
        return false;
    }
    match message {
        WM_MOUSEMOVE => {
            let verdict = tracker(|t| t.drag(point(event, scale)));
            if let Verdict::Draw { points, title } = verdict {
                gesture_trail::draw(press.hwnd, scale, &points, title);
            }
            true
        }
        WM_RBUTTONUP => {
            finish_capture(&press);
            let current = target(&press);
            let release = tracker(|t| {
                t.release(
                    f64::from(event.time) / 1000.,
                    point(event, scale),
                    mouse_gestures::enabled(),
                    |site, _| current.as_ref().is_some_and(|(now, _)| now == site),
                )
            });
            match release {
                Release::Replay => {
                    tracker(Tracker::clear);
                    unsafe { SendMessageW(press.hwnd, press.message, press.wParam, press.lParam) };
                    false
                }
                Release::Run { site, action } => {
                    let ran = mouse_gestures::coordinator()
                        .get()
                        .and_then(|weak| weak.upgrade())
                        .is_some_and(|app| app.run_mouse_gesture(&site, action));
                    tracker(|t| t.ran(action, ran));
                    true
                }
                Release::Pass => false,
                _ => true,
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouse_gestures::Strokes;

    fn position(x: i16, y: i16, scale: f64) -> Point {
        let event = MSG {
            lParam: (isize::from(y) << 16) | x as u16 as isize,
            ..MSG::default()
        };
        point(&event, scale)
    }

    #[test]
    fn right_then_up_opens_a_tab_at_each_scale_even_outside_the_page() {
        for scale in [1., 1.25, 1.5, 2., 3.] {
            let mut strokes = Strokes::new(position(-10, 20, scale));
            strokes.add(position(0, 20, scale));
            assert!(!strokes.is_gesture());
            strokes.add(position(100, 20, scale));
            strokes.add(position(100, -90, scale));
            assert_eq!(strokes.action().unwrap().command, "newTab");
        }
    }
}
