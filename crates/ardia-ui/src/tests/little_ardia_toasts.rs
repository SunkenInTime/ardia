use std::sync::Arc;
use std::time::Duration;

use ardia_state::windows::{Toast, ToastKind};
use ardia_state::{Action, TabId};
use gpui::{
    AppContext as _, Focusable as _, Modifiers, TestAppContext, VisualTestContext, WindowHandle,
};

use super::little_ardia_counts::little_ardia;
use super::support::{OpenWindow, SteppedClock};
use crate::host::UiHost as _;
use crate::little_ardia::LittleArdiaWindowView;
use crate::mock::{HostCall, MockUiHost};
use crate::popovers::toast_motion::LEAVE_MS;
use crate::sidebar::motion_clock;

struct Little {
    host: Arc<MockUiHost>,
    handle: WindowHandle<LittleArdiaWindowView>,
    tab: TabId,
}

impl Little {
    fn open(cx: &mut TestAppContext, page_view: bool, toasts: &[u64]) -> Self {
        let host = MockUiHost::fresh();
        let (handle, tab) = little_ardia(cx, &host, page_view);
        let little = Self { host, handle, tab };
        for id in toasts {
            little.push(cx, *id);
        }
        little.pass(cx, 1_000);
        little
    }

    fn push(&self, cx: &mut TestAppContext, id: u64) {
        let window = self
            .handle
            .read_view(cx, |view, _| view.window_id().clone());
        let now = motion_clock::now_ms();
        self.host.dispatch(Action::PushToast {
            window,
            toast: Toast {
                id,
                kind: ToastKind::Info,
                message: format!("toast {id}"),
                action: Some(format!("busyTab:{id}")),
                icon: None,
                created_at: now,
                expires_at: Some(now + 5_000),
            },
        });
        cx.run_until_parked();
    }

    fn pass(&self, cx: &mut TestAppContext, ms: u64) {
        for _ in 0..ms.div_ceil(16) {
            let step = Duration::from_millis(16);
            motion_clock::advance(step);
            cx.executor().advance_clock(step);
            cx.update_window(self.handle.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.refresh();
            })
            .expect("the window is open");
            cx.run_until_parked();
        }
    }

    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.simulate_keystrokes(self.handle.into(), key);
        cx.run_until_parked();
    }

    fn on(&self, cx: &mut TestAppContext) -> Option<(Option<u64>, usize)> {
        self.handle
            .with_view(cx, |view, window, _| view.toast_focus.focused(window))
    }

    fn focus_chip(&self, cx: &mut TestAppContext, id: u64, chip: usize) {
        self.handle.with_view(cx, |view, window, cx| {
            let chips = view.toast_focus.chips(id).expect("the toast has stops");
            window.focus(&chips[chip], cx);
        });
        cx.run_until_parked();
        assert_eq!(self.on(cx), Some((Some(id), chip)));
    }

    fn on_root(&self, cx: &mut TestAppContext) -> bool {
        self.handle.with_view(cx, |view, window, cx| {
            view.focus_handle(cx).is_focused(window)
        })
    }

    fn on_page(&self, cx: &mut TestAppContext) -> bool {
        self.handle.with_view(cx, |view, window, cx| {
            view.page_focus_handle(&self.tab, cx)
                .is_some_and(|page| page.is_focused(window))
        })
    }

    fn left(&self, cx: &mut TestAppContext) -> Vec<u64> {
        let window = self
            .handle
            .read_view(cx, |view, _| view.window_id().clone());
        let state = self.host.store().snapshot();
        let browser = state.window(window.as_str()).expect("the window is open");
        browser.chrome.toasts.iter().map(|toast| toast.id).collect()
    }

    fn close_asked(&self) -> bool {
        self.host
            .calls()
            .iter()
            .any(|call| matches!(call, HostCall::CloseWindow(..)))
    }
}

#[gpui::test]
fn tab_reaches_the_buttons_of_every_message_in_little_ardia(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let little = Little::open(cx, false, &[1]);
    assert!(little.on_root(cx));
    for (key, chip) in [("tab", 0), ("tab", 1), ("tab", 0), ("shift-tab", 1)] {
        little.key(cx, key);
        assert_eq!(little.on(cx), Some((Some(1), chip)), "one message: {key}");
    }
    little.push(cx, 2);
    assert_eq!(
        little.on(cx),
        Some((Some(1), 1)),
        "a newer one takes nothing"
    );
    for (key, stop) in [
        ("tab", (Some(2), 0)),
        ("tab", (Some(2), 1)),
        ("tab", (Some(1), 0)),
        ("shift-tab", (Some(2), 1)),
        ("shift-tab", (Some(2), 0)),
        ("shift-tab", (Some(1), 1)),
    ] {
        little.key(cx, key);
        assert_eq!(little.on(cx), Some(stop), "two messages: {key}");
    }
    little.pass(cx, 20_000);
    assert_eq!(little.left(cx), [1], "only the one with the keyboard waits");
    little.key(cx, "escape");
    little.pass(cx, 5_000 + 2 * LEAVE_MS as u64);
    assert!(little.left(cx).is_empty(), "it leaves once focus has left");
}

#[gpui::test]
fn a_little_ardia_message_tab_reaches_stays_from_the_same_key_press_on(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let little = Little::open(cx, false, &[1, 2]);
    assert!(little.on_root(cx));
    for held in [2, 2, 1] {
        let kept = cx
            .update_window(little.handle.into(), |view, window, cx| {
                window.dispatch_keystroke(gpui::Keystroke::parse("tab").expect("a key"), cx);
                let view = view
                    .downcast::<LittleArdiaWindowView>()
                    .expect("the window");
                view.read(cx).toast_kept_by_focus()
            })
            .expect("the window is open");
        assert_eq!(kept, Some(held), "before the next frame");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_little_ardia_message_tab_reaches_as_its_fade_ends_stays(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let little = Little::open(cx, false, &[1]);
    let leaving = |cx: &mut TestAppContext| {
        little
            .handle
            .read_view(cx, |view, _| view.toast_leaving_since(1))
    };
    let fading = (0..1_000).any(|_| {
        little.pass(cx, 16);
        leaving(cx).is_some()
    });
    assert!(fading, "the message starts to fade");
    motion_clock::advance(Duration::from_millis(LEAVE_MS as u64));
    cx.update_window(little.handle.into(), |_, window, cx| {
        window.refresh();
        window.dispatch_keystroke(gpui::Keystroke::parse("tab").expect("a key"), cx);
    })
    .expect("the window is open");
    cx.run_until_parked();
    assert_eq!(little.left(cx), [1]);
    assert!(little.on(cx).is_some() && leaving(cx).is_none());
}

#[gpui::test]
fn enter_and_space_press_a_little_ardia_message_button_like_a_click(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for how in ["click", "enter", "space"] {
        let little = Little::open(cx, false, &[1]);
        if how == "click" {
            let mut visual = VisualTestContext::from_window(little.handle.into(), cx);
            let button = visual.debug_bounds("toast-action").expect("a button");
            visual.simulate_click(button.center(), Modifiers::none());
            visual.run_until_parked();
        } else {
            little.key(cx, "tab");
            little.key(cx, "tab");
            little.key(cx, how);
        }
        assert_eq!(little.host.toast_commands(), ["busyTabSleep:1"], "{how}");
        assert!(little.left(cx).is_empty() && little.on_root(cx), "{how}");
    }
    for how in ["enter", "space"] {
        for (tabs, command, left) in [
            (1, "busyTabKeep:2", 1),
            (2, "busyTabSleep:2", 1),
            (3, "busyTabKeep:1", 2),
            (4, "busyTabSleep:1", 2),
        ] {
            let little = Little::open(cx, false, &[1, 2]);
            for _ in 0..tabs {
                little.key(cx, "tab");
            }
            little.key(cx, how);
            assert_eq!(little.host.toast_commands(), [command], "{how}");
            assert_eq!(little.left(cx), [left], "{how} {command}");
            assert!(little.on_root(cx), "{how} {command}");
        }
    }
}

#[gpui::test]
fn leaving_a_little_ardia_message_hands_the_keys_back_to_the_page(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for how in ["escape", "enter"] {
        let little = Little::open(cx, true, &[1, 2]);
        little.focus_chip(cx, 1, 0);
        little.key(cx, how);
        little.pass(cx, 48);
        assert!(little.on_page(cx), "{how}");
        assert!(!little.close_asked(), "{how} keeps the window");
        let left: &[u64] = if how == "enter" { &[2] } else { &[1, 2] };
        assert_eq!(little.left(cx), left, "{how}");
        little.key(cx, "escape");
        assert!(little.close_asked(), "Escape on the page still closes");
    }
}
