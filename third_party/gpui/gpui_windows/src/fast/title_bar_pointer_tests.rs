use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    Bounds, Context, DispatchEventResult, IntoElement, Platform, PlatformInput, PlatformWindow,
    Render, Window, WindowControlArea, WindowHandle, WindowId, WindowKind, WindowParams, div,
    point, px, size,
};
use raw_window_handle::RawWindowHandle;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Controls::WM_MOUSELEAVE,
        WindowsAndMessaging::{
            DispatchMessageW, HTCAPTION, HTCLOSE, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
            WM_MOUSEMOVE, WM_NCHITTEST, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
        },
    },
};

use crate::{WindowsPlatform, util::logical_point};

const LONGEST_CROSSING: u32 = 7;

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn with_custom_title_bar(test: impl FnOnce(&dyn PlatformWindow, HWND)) {
    let platform = WindowsPlatform::new_attached(|| {}).unwrap();
    platform.run(Box::new(|| {}));
    let window = platform
        .open_window(
            WindowHandle::<Blank>::new(WindowId::from(1)).into(),
            WindowParams {
                bounds: Bounds::new(point(px(40.), px(40.)), size(px(400.), px(300.))),
                titlebar: None,
                kind: WindowKind::Normal,
                is_movable: true,
                app_owns_titlebar_drag: false,
                restore_position: false,
                is_resizable: true,
                is_minimizable: true,
                focus: false,
                show: false,
                icon: None,
                display_id: None,
                app_id: None,
                window_min_size: None,
                host_window: None,
            },
        )
        .unwrap();
    let hwnd = match window.window_handle().unwrap().as_raw() {
        RawWindowHandle::Win32(handle) => HWND(handle.hwnd.get() as *mut _),
        other => panic!("a Windows window has an HWND, not {other:?}"),
    };
    test(&*window, hwnd);
    drop(window);
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&message) };
    }
}

fn packed(x: i32, y: i32) -> LPARAM {
    LPARAM(((y as u16 as isize) << 16) | x as u16 as isize)
}

fn packed_on_screen(hwnd: HWND, x: i32, y: i32) -> LPARAM {
    let mut at = POINT { x, y };
    unsafe { ClientToScreen(hwnd, &mut at) }.unwrap();
    packed(at.x, at.y)
}

#[test]
fn every_crossing_of_the_title_bar_ends_in_one_exit() {
    with_custom_title_bar(|window, hwnd| {
        let exits = Rc::new(Cell::new(0));
        window.on_input(Box::new({
            let exits = exits.clone();
            move |input| {
                if matches!(input, PlatformInput::MouseExited(_)) {
                    exits.set(exits.get() + 1);
                }
                DispatchEventResult::default()
            }
        }));
        let hovers = Rc::new(RefCell::new(Vec::new()));
        window.on_hover_status_change(Box::new({
            let hovers = hovers.clone();
            move |hovered| hovers.borrow_mut().push(hovered)
        }));
        let send = |message, hit| unsafe {
            SendMessageW(hwnd, message, Some(WPARAM(hit)), Some(LPARAM(0)))
        };
        let enter = |in_title_bar| match in_title_bar {
            true => send(WM_NCMOUSEMOVE, HTCAPTION as usize),
            false => send(WM_MOUSEMOVE, 0),
        };
        let leave = |in_title_bar| match in_title_bar {
            true => send(WM_NCMOUSELEAVE, 0),
            false => send(WM_MOUSELEAVE, 0),
        };
        for steps in 1..=LONGEST_CROSSING {
            for path in 0..1u32 << steps {
                let areas = (0..steps)
                    .map(|step| path >> step & 1 == 1)
                    .collect::<Vec<_>>();
                enter(areas[0]);
                for crossing in areas.windows(2) {
                    enter(crossing[1]);
                    if crossing[0] != crossing[1] {
                        leave(crossing[0]);
                    }
                }
                assert_eq!(exits.take(), 0, "{areas:?}: the pointer is still inside");
                assert!(window.is_hovered(), "{areas:?}: the window stays hovered");
                leave(areas[areas.len() - 1]);
                assert_eq!(exits.take(), 1, "{areas:?}: leaving is one exit");
                assert!(!window.is_hovered(), "{areas:?}: nothing stays hovered");
                assert_eq!(hovers.take(), [true, false], "{areas:?}");
            }
        }
    });
}

#[test]
fn coming_back_from_the_title_bar_to_the_same_place_is_a_move() {
    with_custom_title_bar(|window, hwnd| {
        let positions = Rc::new(RefCell::new(Vec::new()));
        window.on_input(Box::new({
            let positions = positions.clone();
            move |input| {
                if let PlatformInput::MouseMove(event) = input {
                    positions.borrow_mut().push(event.position);
                }
                DispatchEventResult::default()
            }
        }));
        let title_bar = packed_on_screen(hwnd, 200, 12);
        let content = packed(60, 90);
        unsafe {
            SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(content));
            SendMessageW(
                hwnd,
                WM_NCMOUSEMOVE,
                Some(WPARAM(HTCAPTION as usize)),
                Some(title_bar),
            );
            SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(content));
            SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(content));
        }
        let at = |x, y| logical_point(x, y, window.scale_factor());
        assert_eq!(
            positions.take(),
            [at(60., 90.), at(200., 12.), at(60., 90.)]
        );
    });
}

#[test]
fn a_caption_hit_test_asks_about_the_point_windows_names() {
    with_custom_title_bar(|window, hwnd| {
        let asked = Rc::new(Cell::new(None));
        window.on_hit_test_window_control(Box::new({
            let asked = asked.clone();
            move |position| {
                asked.set(Some(position));
                Some(WindowControlArea::Close)
            }
        }));
        let hit = unsafe {
            SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(packed(60, 90)));
            let requested = packed_on_screen(hwnd, 64, 48);
            SendMessageW(hwnd, WM_NCHITTEST, None, Some(requested))
        };
        assert_eq!(hit.0, HTCLOSE as isize);
        assert_eq!(
            asked.get(),
            Some(logical_point(64., 48., window.scale_factor()))
        );
    });
}
