use std::sync::Arc;

use ardia_engine::NativeViewHandle;
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::model::{Orientation, PageKind, TabPin};
use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};
use gpui::{AppContext as _, Focusable as _, TestAppContext, WindowHandle};

use super::support::{
    Browser, OpenWindow as _, advance_frames, outlast_page_focus_wait, page_holds_focus,
    retry_frames,
};
use crate::window::browser_window::BrowserWindowView;
use crate::window::native_views::NativeViews;
use crate::{OpenWindowTarget, UiHost, open_browser_window};

const KINDS: [TabPin; 2] = [TabPin::Row, TabPin::TILE];

fn own_view() -> NativeViewHandle {
    let address: *mut u8 = Box::leak(Box::new(0));
    NativeViewHandle(address.cast())
}

fn draw(cx: &mut TestAppContext, window: WindowHandle<BrowserWindowView>) {
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("the window draws");
}

struct Pinned {
    browser: Browser,
    pin: TabId,
    behind: WindowId,
    view: NativeViewHandle,
}

impl Pinned {
    fn open(cx: &mut TestAppContext, kind: TabPin) -> Pinned {
        let browser = Browser::open(cx);
        browser.new_tab(cx, "https://other.example/");
        let pin = browser.new_tab(cx, "https://home.example/");
        browser.act(
            cx,
            Action::SetPin {
                tab: pin.clone(),
                pin: Some(kind),
            },
        );
        let url = Some("https://beside.example/");
        let opened = browser.host.open_window(WindowKind::Main, url);
        let behind = opened.expect("a second window");
        cx.run_until_parked();
        Pinned {
            browser,
            pin,
            behind,
            view: own_view(),
        }
    }

    fn show_behind(&self, cx: &mut TestAppContext) -> WindowHandle<BrowserWindowView> {
        let shared: Arc<dyn UiHost> = self.browser.host.clone();
        let target = OpenWindowTarget {
            window_id: self.behind.clone(),
            background: true,
            ..OpenWindowTarget::default()
        };
        let opened = cx.update(|cx| open_browser_window(shared, target, cx));
        cx.run_until_parked();
        let shown = opened.expect("the second window opens");
        shown.downcast().expect("a browser window")
    }

    fn copy(&self, window: &WindowId) -> TabId {
        let state = self.browser.state();
        let mut tabs = state.tabs.values();
        let copy = tabs.find(|t| t.window_id == *window && t.pin_key() == self.pin.as_str());
        copy.expect("every window has the pin").id.clone()
    }

    fn go(&self, cx: &mut TestAppContext, window: &WindowId, url: &str) -> TabId {
        let tab = self.copy(window);
        self.browser.act(cx, Action::ActivateTab { tab });
        let tab = self.copy(window);
        let update = PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        };
        let opened = tab.clone();
        self.browser.act(cx, Action::UpdatePage { tab, update });
        opened
    }

    fn split_behind(&self, cx: &mut TestAppContext) -> TabId {
        let half = self.go(cx, &self.behind, "https://two.example/");
        let state = self.browser.state();
        let mut tabs = state.tabs.values();
        let beside = tabs.find(|t| t.url == "https://beside.example/");
        let beside = beside.expect("the tab beside it").id.clone();
        self.browser.act(
            cx,
            Action::SplitTabs {
                tabs: vec![half.clone(), beside],
                orientation: Orientation::Horizontal,
            },
        );
        half
    }

    fn has_a_view(&self, page: &TabId, view: NativeViewHandle) {
        let host = &self.browser.host;
        host.set_native_views(page.clone(), Some(view), None);
    }

    fn view_owner(&self, cx: &mut TestAppContext) -> Option<gpui::WindowId> {
        cx.read(|cx| NativeViews::owner_of(self.view, cx))
    }

    fn page_with_the_keyboard(&self, cx: &mut TestAppContext) -> TabId {
        let page = self.go(cx, &self.browser.window, "https://one.example/");
        self.has_a_view(&page, self.view);
        self.browser.redraw(cx);
        self.browser.settle_rows(cx);
        outlast_page_focus_wait(cx);
        let focused = self
            .browser
            .update(cx, |view, window, cx| view.natives.focus(&page, window, cx));
        assert!(focused, "the page's view is attached");
        advance_frames(&self.browser, cx, retry_frames());
        assert!(page_holds_focus(&self.browser, cx, &page));
        page
    }

    fn end_the_split(&self, cx: &mut TestAppContext, half: &TabId) {
        let window = self.behind.clone();
        self.browser.act(cx, Action::FocusWindow { window });
        let state = self.browser.state();
        let split = state.split_of(half.as_str()).expect("a split").id.clone();
        self.browser.act(cx, Action::Unsplit { split });
        advance_frames(&self.browser, cx, retry_frames());
    }

    fn only_shows_a_picture(&self) -> bool {
        let state = self.browser.state();
        let shown = state.active_tab(self.browser.window.as_str());
        shown.is_some_and(|t| matches!(t.page.kind, PageKind::Frozen { .. }))
    }

    fn assert_shortcuts_work(&self, cx: &mut TestAppContext, why: &str) {
        assert!(self.only_shows_a_picture(), "{why}");
        let own = self
            .browser
            .update(cx, |view, window, _| view.focus.is_focused(window));
        assert!(own, "{why}: the window has the keyboard");
        self.browser.keys(cx, "cmd-9");
        assert!(!self.only_shows_a_picture(), "{why}: the shortcut works");
    }
}

#[gpui::test]
fn a_window_whose_page_goes_when_a_split_ends_takes_shortcuts(cx: &mut TestAppContext) {
    for kind in KINDS {
        let why = format!("{kind:?}");
        let p = Pinned::open(cx, kind);
        let half = p.split_behind(cx);
        let page = p.page_with_the_keyboard(cx);
        p.end_the_split(cx, &half);
        assert_eq!(p.browser.active(), page, "{why}: the tab stays");
        p.assert_shortcuts_work(cx, &why);
    }
}

#[gpui::test]
fn a_window_whose_page_moves_to_another_window_takes_shortcuts(cx: &mut TestAppContext) {
    for kind in KINDS {
        for torn_off in [false, true] {
            let why = format!("{kind:?}, torn off: {torn_off}");
            let p = Pinned::open(cx, kind.clone());
            let page = p.page_with_the_keyboard(cx);
            let action = if torn_off {
                Action::TearOffTabs {
                    tabs: vec![page],
                    frame: None,
                }
            } else {
                let tab = p.copy(&p.behind);
                Action::ActivateTab { tab }
            };
            p.browser.act(cx, action);
            advance_frames(&p.browser, cx, retry_frames());
            p.assert_shortcuts_work(cx, &why);
        }
    }
}

#[gpui::test]
fn a_click_on_the_picture_brings_the_page_and_its_keyboard(cx: &mut TestAppContext) {
    for kind in KINDS {
        let p = Pinned::open(cx, kind);
        let half = p.split_behind(cx);
        p.has_a_view(&half, own_view());
        let picture = p.page_with_the_keyboard(cx);
        p.end_the_split(cx, &half);
        let selector = format!("frozen-page:{picture}");
        p.browser.click(cx, Box::leak(selector.into_boxed_str()));
        advance_frames(&p.browser, cx, retry_frames());
        assert_eq!(p.browser.active(), half, "the live tab moved here");
        let state = p.browser.state();
        assert_eq!(state.tabs[&half].url, "https://two.example/");
        assert!(state.tabs[&half].page.has_page());
        assert!(page_holds_focus(&p.browser, cx, &half));
    }
}

#[gpui::test]
fn the_keyboard_follows_a_page_that_goes_back_and_forth(cx: &mut TestAppContext) {
    for kind in KINDS {
        let p = Pinned::open(cx, kind);
        let page = p.page_with_the_keyboard(cx);
        for turn in 0..10 {
            let here = turn % 2 == 1;
            let window = if here { &p.browser.window } else { &p.behind };
            let tab = p.copy(window);
            p.browser.act(cx, Action::ActivateTab { tab });
            advance_frames(&p.browser, cx, retry_frames());
            let state = p.browser.state();
            let copies = state
                .tabs
                .values()
                .filter(|t| t.pin_key() == p.pin.as_str());
            let pages: Vec<_> = copies.filter(|t| t.page.has_page()).collect();
            assert_eq!(pages.len(), 1, "turn {turn}: one page");
            assert_eq!((&pages[0].id, &pages[0].window_id), (&page, window));
            assert_eq!(page_holds_focus(&p.browser, cx, &page), here, "turn {turn}");
        }
        p.browser.act(
            cx,
            Action::ActivateTab {
                tab: p.copy(&p.behind),
            },
        );
        advance_frames(&p.browser, cx, retry_frames());
        p.assert_shortcuts_work(cx, "after ten turns");
    }
}

#[gpui::test]
fn a_window_takes_shortcuts_if_the_other_window_took_the_view_first(cx: &mut TestAppContext) {
    for kind in KINDS {
        let why = format!("{kind:?}");
        let p = Pinned::open(cx, kind);
        let page = p.page_with_the_keyboard(cx);
        let other = Browser::open(cx);
        let mut taken = NativeViews::default();
        other.update(cx, |_, window, cx| {
            let attached = taken.attach(&page, false, Some(p.view), gpui::black(), window, cx);
            attached.expect("the other window takes the page's view");
        });
        let tab = p.copy(&p.behind);
        p.browser.act(cx, Action::ActivateTab { tab });
        advance_frames(&p.browser, cx, retry_frames());
        p.assert_shortcuts_work(cx, &why);
    }
}

#[gpui::test]
fn only_the_window_a_page_moved_to_takes_its_view(cx: &mut TestAppContext) {
    for kind in KINDS {
        for old_window_first in [false, true] {
            let why = format!("{kind:?}, the old window draws first: {old_window_first}");
            let p = Pinned::open(cx, kind.clone());
            let page = p.page_with_the_keyboard(cx);
            let old = p.browser.handle;
            let new = p.show_behind(cx);
            assert_eq!(p.view_owner(cx), Some(old.window_id()), "{why}");

            let tab = p.copy(&p.behind);
            p.browser.host.dispatch(Action::ActivateTab { tab });
            assert_eq!(p.browser.state().tabs[&page].window_id, p.behind);
            if old_window_first {
                draw(cx, old);
                assert_eq!(p.view_owner(cx), Some(old.window_id()), "{why}: no gap");
            }
            new.with_view(cx, |view, window, cx| view.sync_store(window, cx));
            for turn in 0..5 {
                draw(cx, new);
                assert_eq!(p.view_owner(cx), Some(new.window_id()), "{why}, {turn}");
                draw(cx, old);
                assert_eq!(p.view_owner(cx), Some(new.window_id()), "{why}, {turn}");
            }
            let unaware = old.with_view(cx, |view, _, _| {
                view.state.tabs[&page].window_id == p.browser.window
            });
            assert!(unaware, "{why}: the old window hasn't heard of the move");

            cx.run_until_parked();
            advance_frames(&p.browser, cx, retry_frames());
            assert_eq!(p.view_owner(cx), Some(new.window_id()), "{why}: at rest");
            let shows = |window: WindowHandle<BrowserWindowView>, cx: &mut TestAppContext| {
                window.with_view(cx, |view, _, cx| {
                    view.natives.focus_handle(&page, cx).is_some()
                })
            };
            assert_eq!((shows(old, cx), shows(new, cx)), (false, true), "{why}");
        }
    }
}

#[gpui::test]
fn a_field_keeps_the_keyboard_when_the_page_goes(cx: &mut TestAppContext) {
    for kind in KINDS {
        let p = Pinned::open(cx, kind);
        let half = p.split_behind(cx);
        p.page_with_the_keyboard(cx);
        p.browser.keys(cx, "cmd-l");
        let typing = |cx: &mut TestAppContext| {
            p.browser.update(cx, |view, window, cx| {
                view.panel.input.focus_handle(cx).is_focused(window)
            })
        };
        assert!(typing(cx), "the command bar has the keyboard");
        p.end_the_split(cx, &half);
        assert!(p.only_shows_a_picture());
        assert!(typing(cx), "the command bar still has the keyboard");
    }
}

#[gpui::test]
fn a_frozen_copy_clips_the_picture_and_wash_beside_the_sidebar(cx: &mut TestAppContext) {
    let p = Pinned::open(cx, TabPin::Row);
    p.browser
        .host
        .set_window_corner(Some(crate::WindowCorner::same(26.0)));
    p.browser.patch(
        cx,
        ardia_state::settings::SettingsPatch::new()
            .set("pageFrame", 0)
            .set("roundedCorners", true)
            .set("addressBar", "sidebar"),
    );
    let half = p.split_behind(cx);
    let tab = p.page_with_the_keyboard(cx);
    p.end_the_split(cx, &half);
    assert!(p.only_shows_a_picture());
    p.browser.update(cx, |_, window, _| {
        let bounds = window.debug_bounds(&format!("frozen-page:{tab}")).unwrap();
        let scene = window.rendered_scene();
        let scale = window.scale_factor();
        assert!(scene.polychrome_sprites.iter().any(|sprite| {
            let corners = sprite.corner_radii;
            sprite.bounds == bounds.scale(scale)
                && corners.top_left.0 == 26.0 * scale
                && corners.bottom_left.0 == 26.0 * scale
                && corners.top_right.0 == 0.0
                && corners.bottom_right.0 == 0.0
                && gpui::rounded_clip_group(scene, sprite.tile.texture_id).is_some()
        }));
    });
}
