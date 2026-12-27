mod windows_trail;

pub(crate) use windows_trail::trail_report;

use std::cell::Cell;
use std::sync::{Arc, Weak};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::SystemServices::MK_RBUTTON;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    KillTimer, MSG, SM_SWAPBUTTON, SendMessageW, SetTimer, WM_MOUSEMOVE, WM_RBUTTONDBLCLK,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::coordinator::AppCoordinator;
use crate::mouse_gestures::{
    GestureAction, Point, RELEASE_WATCH_SECONDS, Release, Site, Tracker, Verdict, coordinator,
    enabled, tracker,
};
use crate::platform::pointer_hook::keys_held;
use crate::pointer::PointerKeys;

#[derive(Clone, Copy)]
struct Press {
    event: MSG,
    scale: f64,
    timer: usize,
}

thread_local! {
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
}

pub(crate) fn install() {}

pub fn driving<R>(run: impl FnOnce() -> R) -> R {
    run()
}

pub fn cancel() {
    tracker(Tracker::cancel);
    windows_trail::close();
}

pub fn shut_down() {
    tracker(Tracker::clear);
    finish();
}

fn finish() -> Option<Press> {
    windows_trail::close();
    let press = PRESS.take()?;
    unsafe {
        KillTimer(std::ptr::null_mut(), press.timer);
        if GetCapture() == press.event.hwnd {
            ReleaseCapture();
        }
    }
    Some(press)
}

fn me() -> Option<Arc<AppCoordinator>> {
    coordinator()
        .get()
        .and_then(Weak::upgrade)
        .filter(|me| !me.is_shutting_down())
}

fn page_at(event: &MSG) -> Option<(Site, f64)> {
    let me = me()?;
    let (window, tab, scale) = crate::page_keys::page_under(event)?;
    let state = me.store().snapshot();
    let tab = tab.or_else(|| Some(state.active_tab(window.as_str())?.id.clone()))?;
    if me.devtools_open(&tab) && crate::page_keys::shares_its_window(event.hwnd) {
        return None;
    }
    let page = event.hwnd as usize;
    crate::mouse_gestures::admits(&state, &window, &tab)
        .then_some((Site { window, tab, page }, scale))
}

fn run(site: &Site, action: GestureAction) -> bool {
    me().is_some_and(|me| me.run_mouse_gesture(site, action))
}

pub(crate) fn takes(event: &MSG) -> bool {
    match event.message {
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => began(event, enabled(), page_at),
        WM_MOUSEMOVE => moved(event, windows_trail::draw),
        WM_RBUTTONUP => ended(event, enabled(), page_at, run),
        _ => false,
    }
}

fn seconds(milliseconds: u32) -> f64 {
    f64::from(milliseconds) / 1000.0
}

fn point(event: &MSG, scale: f64) -> Point {
    Point::new(
        f64::from(event.lParam as i16) / scale,
        -f64::from((event.lParam >> 16) as i16) / scale,
    )
}

fn began(event: &MSG, on: bool, page_at: impl FnOnce(&MSG) -> Option<(Site, f64)>) -> bool {
    if finish().is_some() {
        tracker(Tracker::clear);
    }
    let plain = event.wParam == MK_RBUTTON as usize
        && keys_held(|key| unsafe { GetKeyState(i32::from(key)) } < 0) == PointerKeys::NONE
        && unsafe { GetCapture() }.is_null();
    let Some((site, scale)) = (on && plain).then(|| page_at(event)).flatten() else {
        return false;
    };
    let every = (RELEASE_WATCH_SECONDS * 1000.0) as u32;
    let timer = unsafe {
        SetCapture(event.hwnd);
        SetTimer(std::ptr::null_mut(), 0, every, Some(watch))
    };
    let at = point(event, scale);
    tracker(|t| t.press(seconds(event.time), Some(site), at, at, false));
    PRESS.set(Some(Press {
        event: *event,
        scale,
        timer,
    }));
    true
}

fn moved(event: &MSG, draw: impl FnOnce(HWND, f64, &[Point], Option<&'static str>)) -> bool {
    let Some(press) = PRESS.get() else {
        return false;
    };
    if event.wParam & MK_RBUTTON as usize == 0 {
        shut_down();
        return false;
    }
    if unsafe { GetCapture() } != press.event.hwnd {
        cancel();
    }
    if let Verdict::Draw { points, title } = tracker(|t| t.drag(point(event, press.scale))) {
        draw(press.event.hwnd, press.scale, &points, title);
    }
    true
}

fn ended(
    event: &MSG,
    on: bool,
    page_at: impl FnOnce(&MSG) -> Option<(Site, f64)>,
    run: impl FnOnce(&Site, GestureAction) -> bool,
) -> bool {
    if PRESS
        .get()
        .is_some_and(|press| unsafe { GetCapture() } != press.event.hwnd)
    {
        cancel();
    }
    let Some(press) = finish() else {
        return false;
    };
    let now = page_at(&press.event).map(|(site, _)| site);
    let at = point(event, press.scale);
    match tracker(|t| {
        t.release(seconds(event.time), at, on, |site, _| {
            now.as_ref() == Some(site)
        })
    }) {
        Release::Pass => false,
        Release::Cancelled | Release::PageGone | Release::Unrecognized => true,
        Release::Replay => {
            tracker(Tracker::clear);
            let MSG {
                hwnd,
                message,
                wParam,
                lParam,
                ..
            } = press.event;
            unsafe { SendMessageW(hwnd, message, wParam, lParam) };
            false
        }
        Release::Run { site, action } => {
            let ran = run(&site, action);
            tracker(|t| t.ran(action, ran));
            true
        }
    }
}

fn right_button_down() -> bool {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let button = if swapped { VK_LBUTTON } else { VK_RBUTTON };
    unsafe { GetAsyncKeyState(i32::from(button)) < 0 }
}

fn another_app_in_front() -> bool {
    let front = unsafe { GetForegroundWindow() };
    !front.is_null()
        && unsafe { GetWindowThreadProcessId(front, std::ptr::null_mut()) != GetCurrentThreadId() }
}

fn watched(page: HWND, now: u32, held: bool, lost: bool) {
    let over = tracker(|t| t.watch(seconds(now), held) || !t.is_tracking());
    if over || unsafe { IsWindow(page) } == 0 {
        shut_down();
    } else if lost || unsafe { GetCapture() != page || IsWindowVisible(page) == 0 } {
        cancel();
    }
}

unsafe extern "system" fn watch(_: HWND, _: u32, timer: usize, now: u32) {
    match PRESS.get().filter(|press| press.timer == timer) {
        Some(press) => {
            let lost = !enabled() || another_app_in_front();
            watched(press.event.hwnd, now, right_button_down(), lost);
        }
        None => {
            unsafe { KillTimer(std::ptr::null_mut(), timer) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_scope::ControlScope;
    use crate::mouse_gestures::Outcome;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_SHOWNOACTIVATE,
        ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
    };

    const HELD: usize = MK_RBUTTON as usize;

    thread_local! {
        static MENUS: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "system" fn page_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_RBUTTONDOWN {
            MENUS.set(MENUS.get() + 1);
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    struct Page(HWND);

    impl Page {
        fn open() -> Page {
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let name = windows_sys::w!("ArdiaGestureTestPage");
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(page_proc),
                    hInstance: instance,
                    lpszClassName: name,
                    ..Default::default()
                });
                let none = std::ptr::null_mut();
                let (style, extra) = (WS_POPUP, WS_EX_NOACTIVATE);
                let window = CreateWindowExW(
                    extra,
                    name,
                    name,
                    style,
                    -9000,
                    -9000,
                    200,
                    200,
                    none,
                    none,
                    instance,
                    std::ptr::null(),
                );
                ShowWindow(window, SW_SHOWNOACTIVATE);
                Page(window)
            }
        }

        fn event(&self, message: u32, held: usize, x: i16) -> MSG {
            MSG {
                hwnd: self.0,
                message,
                wParam: held,
                lParam: (100 << 16) | x as u16 as isize,
                ..Default::default()
            }
        }

        fn site(&self) -> Option<(Site, f64)> {
            let site = Site {
                window: "window".into(),
                tab: "tab".into(),
                page: self.0 as usize,
            };
            Some((site, 1.0))
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Press,
        Shake,
        Stroke,
        Release,
        ReleaseOverAnotherPage,
        LoseTheMouse,
        MoveWithTheButtonUp,
        TurnOff,
        LeaveTheApp,
        MissTheRelease,
    }

    const STEPS: [Step; 10] = [
        Step::Press,
        Step::Shake,
        Step::Stroke,
        Step::Release,
        Step::ReleaseOverAnotherPage,
        Step::LoseTheMouse,
        Step::MoveWithTheButtonUp,
        Step::TurnOff,
        Step::LeaveTheApp,
        Step::MissTheRelease,
    ];

    #[derive(Default)]
    struct Expected {
        held: bool,
        drawn: bool,
        spoiled: bool,
        menus: usize,
        runs: usize,
    }

    fn check(page: &Page, steps: &[Step]) {
        let mut now = Expected::default();
        let (mut x, mut runs) = (100, 0);
        MENUS.set(0);
        for step in steps {
            let mut release = |there: bool| {
                let event = page.event(WM_RBUTTONUP, 0, x);
                let site = |_: &MSG| page.site().filter(|_| there);
                ended(&event, true, site, |_, action| {
                    assert_eq!(action.command, "back");
                    runs += 1;
                    true
                })
            };
            match step {
                Step::Press => {
                    assert!(began(&page.event(WM_RBUTTONDOWN, HELD, x), true, |_| page.site()));
                    now = Expected {
                        held: true,
                        drawn: false,
                        spoiled: false,
                        ..now
                    };
                }
                Step::Shake | Step::Stroke => {
                    x -= if *step == Step::Stroke { 60 } else { 1 };
                    assert_eq!(
                        moved(&page.event(WM_MOUSEMOVE, HELD, x), |_, _, _, _| {}),
                        now.held
                    );
                    now.drawn |= now.held && *step == Step::Stroke;
                }
                Step::Release | Step::ReleaseOverAnotherPage => {
                    let there = *step == Step::Release;
                    let runs = now.held && now.drawn && !now.spoiled && there;
                    let menu = now.held && !now.drawn && !now.spoiled && there;
                    assert_eq!(release(there), now.held && !menu, "{steps:?}");
                    now.runs += usize::from(runs);
                    now.menus += usize::from(menu);
                    now.held = false;
                }
                Step::LoseTheMouse => {
                    unsafe { ReleaseCapture() };
                    watched(page.0, 0, true, false);
                    now.spoiled = true;
                }
                Step::MoveWithTheButtonUp => {
                    assert!(!moved(&page.event(WM_MOUSEMOVE, 0, x), |_, _, _, _| {}));
                    now.held = false;
                }
                Step::TurnOff => {
                    cancel();
                    now.spoiled = true;
                }
                Step::LeaveTheApp => {
                    watched(page.0, 0, true, true);
                    now.spoiled = true;
                }
                Step::MissTheRelease => {
                    watched(page.0, 1_000, false, false);
                    watched(page.0, 2_000, false, false);
                    now.held = false;
                }
            }
            assert_eq!(PRESS.get().is_some(), now.held, "{steps:?}");
            assert_eq!(tracker(|t| t.is_tracking()), now.held, "{steps:?}");
            assert!(now.held || unsafe { GetCapture() }.is_null(), "{steps:?}");
            assert_eq!((MENUS.get(), runs), (now.menus, now.runs), "{steps:?}");
        }
        shut_down();
    }

    #[test]
    fn every_event_in_every_state_leaves_no_press_or_captured_mouse_behind() {
        let states: [&[Step]; 5] = [
            &[],
            &[Step::Stroke],
            &[Step::LoseTheMouse],
            &[Step::Stroke, Step::LoseTheMouse],
            &[Step::Release],
        ];
        let endings: [&[Step]; 2] = [
            &[Step::Release],
            &[Step::Press, Step::Stroke, Step::Release],
        ];
        ControlScope::fresh().run(|| {
            let page = Page::open();
            for state in states {
                for step in STEPS {
                    for ending in endings {
                        check(&page, &[&[Step::Press], state, &[step], ending].concat());
                    }
                }
            }
        });
    }

    type Ending = (&'static str, fn(&Page));

    #[test]
    fn the_line_shows_while_drawing_and_goes_whatever_ends_the_gesture() {
        ControlScope::fresh().run(|| {
            let page = Page::open();
            let endings: [Ending; 6] = [
                ("let go", |page| {
                    let site = |_: &MSG| page.site();
                    ended(&page.event(WM_RBUTTONUP, 0, 20), true, site, |_, _| true);
                }),
                ("the button came up unseen", |page| {
                    takes(&page.event(WM_MOUSEMOVE, 0, 20));
                }),
                ("another drag took the mouse", |page| {
                    unsafe { ReleaseCapture() };
                    watched(page.0, 0, true, false);
                }),
                ("another app came to the front", |page| {
                    watched(page.0, 0, true, true);
                }),
                ("the setting went off", |_| cancel()),
                ("Ardia quits", |_| shut_down()),
            ];
            for (ending, end) in endings {
                began(&page.event(WM_RBUTTONDOWN, HELD, 100), true, |_| {
                    page.site()
                });
                assert!(trail_report().is_null(), "{ending}: nothing is drawn yet");
                takes(&page.event(WM_MOUSEMOVE, HELD, 20));
                assert_eq!(trail_report()["title"], "Back", "{ending}");
                end(&page);
                assert!(trail_report().is_null(), "{ending}");
                shut_down();
            }
        });
    }

    #[test]
    fn a_press_that_is_not_a_plain_right_press_on_a_page_stays_the_pages() {
        ControlScope::fresh().run(|| {
            let page = Page::open();
            let press = page.event(WM_RBUTTONDOWN, HELD, 100);
            let with_shift = page.event(WM_RBUTTONDOWN, HELD | 4, 100);
            assert!(!began(&press, false, |_| page.site()), "the setting is off");
            assert!(!began(&with_shift, true, |_| page.site()));
            assert!(!began(&press, true, |_| None), "not over a page");
            unsafe { SetCapture(page.0) };
            assert!(!began(&press, true, |_| page.site()), "another drag runs");
            unsafe { ReleaseCapture() };
            assert!(PRESS.get().is_none());
            assert_eq!(tracker(|t| t.outcome().clone()), Outcome::None);
        });
    }

    #[test]
    fn right_then_up_opens_a_tab_at_every_scale_even_outside_the_page() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let at = |x: i16, y: i16| {
                let event = MSG {
                    lParam: (isize::from(y) << 16) | x as u16 as isize,
                    ..Default::default()
                };
                point(&event, scale)
            };
            let mut strokes = crate::mouse_gestures::Strokes::new(at(-10, 20));
            strokes.add(at(0, 20));
            assert!(!strokes.is_gesture());
            strokes.add(at(100, 20));
            strokes.add(at(100, -90));
            assert_eq!(strokes.action().unwrap().command, "newTab");
        }
    }
}
