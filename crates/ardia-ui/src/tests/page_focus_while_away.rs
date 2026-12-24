use ardia_state::{Action, TabId};
use gpui::TestAppContext;

use super::support::{
    Browser, activate, advance_frames as frames, outlast_page_focus_wait, page_holds_focus,
};
use crate::host::UiHost as _;

const FRAMES_BEFORE_THE_ENGINE_IS_ASKED: usize = 2;

fn attach_page(browser: &Browser, cx: &mut TestAppContext, tab: &TabId, raw: usize) {
    browser.host.set_native_views(
        tab.clone(),
        Some(ardia_engine::NativeViewHandle(raw as *mut std::ffi::c_void)),
        None,
    );
    browser.redraw(cx);
    browser.settle_rows(cx);
}

fn page_with_the_keys(cx: &mut TestAppContext) -> (Browser, TabId) {
    let browser = Browser::open(cx);
    activate(cx, browser.handle.into());
    let tab = browser.new_tab(cx, "https://first.example/");
    attach_page(&browser, cx, &tab, 0x1000);
    outlast_page_focus_wait(cx);
    frames(&browser, cx, 12);
    assert!(page_holds_focus(&browser, cx, &tab));
    (browser, tab)
}

fn another_window_has_the_keys(browser: &Browser, cx: &mut TestAppContext, elsewhere: bool) {
    cx.set_keys_elsewhere(browser.handle.into(), elsewhere);
}

fn go_inactive(browser: &Browser, cx: &mut TestAppContext) {
    browser.visual(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!browser.update(cx, |_, window, _| window.is_window_active()));
}

fn leave(browser: &Browser, cx: &mut TestAppContext) {
    another_window_has_the_keys(browser, cx, true);
    go_inactive(browser, cx);
}

fn come_back(browser: &Browser, cx: &mut TestAppContext) {
    another_window_has_the_keys(browser, cx, false);
    activate(cx, browser.handle.into());
}

fn open_shown_page(browser: &Browser, cx: &mut TestAppContext) -> TabId {
    let tab = browser.new_tab(cx, "https://second.example/");
    attach_page(browser, cx, &tab, 0x2000);
    frames(browser, cx, 12);
    tab
}

fn asks_while(
    browser: &Browser,
    cx: &mut TestAppContext,
    act: impl FnOnce(&Browser, &mut TestAppContext),
) -> Vec<TabId> {
    let before = browser.host.page_focus_asks().len();
    act(browser, cx);
    frames(browser, cx, FRAMES_BEFORE_THE_ENGINE_IS_ASKED + 2);
    browser.host.page_focus_asks().split_off(before)
}

#[gpui::test]
fn a_window_that_stays_active_hands_its_page_the_keys(cx: &mut TestAppContext) {
    let (browser, tab) = page_with_the_keys(cx);
    leave(&browser, cx);
    let asks = asks_while(&browser, cx, |browser, cx| {
        come_back(browser, cx);
    });
    assert_eq!(asks, vec![tab]);
}

#[gpui::test]
fn a_dialog_that_opens_as_the_window_returns_keeps_the_keys(cx: &mut TestAppContext) {
    let (browser, tab) = page_with_the_keys(cx);
    for frames_active in 0..FRAMES_BEFORE_THE_ENGINE_IS_ASKED {
        leave(&browser, cx);
        let asks = asks_while(&browser, cx, |browser, cx| {
            come_back(browser, cx);
            frames(browser, cx, frames_active);
            leave(browser, cx);
        });
        assert!(
            asks.is_empty(),
            "left {frames_active} frames after it returned, but the page was handed the keys: {asks:?}"
        );
        assert!(page_holds_focus(&browser, cx, &tab));
        let asks = asks_while(&browser, cx, |browser, cx| {
            come_back(browser, cx);
        });
        assert_eq!(asks, vec![tab.clone()], "the page gets the keys back later");
    }
}

#[gpui::test]
fn a_tab_opened_while_away_waits_for_the_window_to_return(cx: &mut TestAppContext) {
    let (browser, _) = page_with_the_keys(cx);
    leave(&browser, cx);
    let mut opened = None;
    let asks = asks_while(&browser, cx, |browser, cx| {
        opened = Some(open_shown_page(browser, cx));
    });
    let opened = opened.expect("a second tab");
    assert!(page_holds_focus(&browser, cx, &opened));
    assert!(asks.is_empty(), "another app has the keys: {asks:?}");
    let asks = asks_while(&browser, cx, |browser, cx| {
        come_back(browser, cx);
    });
    assert_eq!(asks, vec![opened]);
}

#[gpui::test]
fn a_peek_shown_while_away_gets_the_keys_when_the_window_returns(cx: &mut TestAppContext) {
    let (browser, tab) = page_with_the_keys(cx);
    leave(&browser, cx);
    let mut opened = None;
    let asks = asks_while(&browser, cx, |browser, cx| {
        let peek = browser
            .host
            .store()
            .dispatch(Action::OpenPeek {
                window: browser.window.clone(),
                url: "https://peek.example/article".into(),
                source: Some(tab),
            })
            .expect("a peek")
            .tab
            .expect("a peek tab");
        cx.run_until_parked();
        browser.open_peek_fully(cx);
        attach_page(browser, cx, &peek, 0x3000);
        browser.update(cx, |view, window, cx| view.refocus_page(window, cx));
        assert!(page_holds_focus(browser, cx, &peek));
        opened = Some(peek);
    });
    assert!(asks.is_empty(), "another window has the keys: {asks:?}");
    let asks = asks_while(&browser, cx, |browser, cx| {
        come_back(browser, cx);
    });
    assert_eq!(asks, vec![opened.expect("a peek")]);
}

#[gpui::test]
fn an_inactive_window_gives_its_page_keys_nobody_else_has(cx: &mut TestAppContext) {
    let (browser, _) = page_with_the_keys(cx);
    go_inactive(&browser, cx);
    let mut opened = None;
    let asks = asks_while(&browser, cx, |browser, cx| {
        opened = Some(open_shown_page(browser, cx));
    });
    assert_eq!(asks.last(), opened.as_ref(), "nobody else has the keys");
}

#[gpui::test]
fn an_active_window_leaves_the_keys_another_window_has(cx: &mut TestAppContext) {
    let (browser, _) = page_with_the_keys(cx);
    another_window_has_the_keys(&browser, cx, true);
    let asks = asks_while(&browser, cx, |browser, cx| {
        open_shown_page(browser, cx);
    });
    assert!(browser.update(cx, |_, window, _| window.is_window_active()));
    assert!(asks.is_empty(), "another window has the keys: {asks:?}");
}
