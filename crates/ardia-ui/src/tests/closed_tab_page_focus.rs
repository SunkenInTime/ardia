use ardia_state::model::Orientation;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::{CommandBarState, WindowKind};
use ardia_state::{Action, TabId};
use gpui::{Focusable as _, TestAppContext};

use super::support::{
    Browser, SteppedClock, advance_frames, outlast_page_focus_wait, page_holds_focus, retry_frames,
    send_and_park, sleep_frames as frames,
};
use crate::host::UiHost as _;
use crate::sidebar::search_tabs;

fn any_page_holds_focus(browser: &Browser, cx: &mut TestAppContext) -> bool {
    browser.update(cx, |view, window, cx| view.natives.holds_focus(window, cx))
}

fn page_view_of(index: usize) -> ardia_engine::NativeViewHandle {
    ardia_engine::NativeViewHandle((0x1000 * (index + 1)) as *mut std::ffi::c_void)
}

fn pages_with_views(cx: &mut TestAppContext, count: usize) -> (Browser, Vec<TabId>) {
    pages_with_views_from(cx, 0, count)
}

fn pages_with_views_from(
    cx: &mut TestAppContext,
    first: usize,
    count: usize,
) -> (Browser, Vec<TabId>) {
    let browser = Browser::open(cx);
    let tabs: Vec<TabId> = (0..count)
        .map(|i| {
            let tab = browser.new_tab(cx, &format!("https://closed{i}.test/page"));
            browser
                .host
                .set_native_views(tab.clone(), Some(page_view_of(first + i)), None);
            tab
        })
        .collect();
    browser.redraw(cx);
    browser.settle_rows(cx);
    outlast_page_focus_wait(cx);
    frames(&browser, cx, retry_frames());
    (browser, tabs)
}

fn focused_on(browser: &Browser, cx: &mut TestAppContext, tab: &TabId) {
    browser.activate_tab(cx, tab);
    frames(browser, cx, retry_frames());
    assert!(
        page_holds_focus(browser, cx, tab),
        "the active page has keyboard focus before it is closed"
    );
}

#[gpui::test]
fn closing_the_focused_tab_hands_keyboard_focus_to_the_next_page(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 3);
    focused_on(&browser, cx, &tabs[1]);
    browser.keys(cx, "cmd-w");
    assert!(
        browser.state().tab(tabs[1].as_str()).is_none(),
        "the shortcut closed the focused tab"
    );
    let next = browser.active();
    assert_ne!(next, tabs[1]);
    frames(&browser, cx, retry_frames());
    assert!(
        page_holds_focus(&browser, cx, &next),
        "the page that became active after its focused neighbour closed takes keyboard focus"
    );
}

#[gpui::test]
fn closing_the_focused_tab_from_the_store_hands_keyboard_focus_to_the_next_page(
    cx: &mut TestAppContext,
) {
    let (browser, tabs) = pages_with_views(cx, 3);
    focused_on(&browser, cx, &tabs[2]);
    browser.close_tabs(cx, vec![tabs[2].clone()]);
    let next = browser.active();
    assert_ne!(next, tabs[2]);
    frames(&browser, cx, retry_frames());
    assert!(
        page_holds_focus(&browser, cx, &next),
        "a tab closed from elsewhere while focused leaves keyboard focus on the page that replaced it"
    );
}

#[gpui::test]
fn moving_the_focused_tab_to_another_window_hands_keyboard_focus_to_the_next_page(
    cx: &mut TestAppContext,
) {
    let (browser, tabs) = pages_with_views(cx, 3);
    let other = browser
        .host
        .open_window(WindowKind::Main, Some("https://elsewhere.test/page"))
        .expect("a second window");
    cx.update(|cx| {
        crate::open_browser_window(
            browser.host.clone(),
            crate::OpenWindowTarget {
                window_id: other.clone(),
                ..crate::OpenWindowTarget::default()
            },
            cx,
        )
    })
    .expect("the second window opens");
    cx.run_until_parked();
    browser.update(cx, |_, window, _| window.activate_window());
    focused_on(&browser, cx, &tabs[1]);
    browser.act(
        cx,
        Action::MoveTab {
            tab: tabs[1].clone(),
            window: other.clone(),
            index: 0,
        },
    );
    assert_eq!(
        browser.state().tab(tabs[1].as_str()).map(|t| &t.window_id),
        Some(&other),
        "the focused tab moved to the other window"
    );
    let next = browser.active();
    assert_ne!(next, tabs[1]);
    frames(&browser, cx, retry_frames());
    assert!(
        page_holds_focus(&browser, cx, &next),
        "the window the focused tab left hands keyboard focus to its next page"
    );
}

#[gpui::test]
fn closing_a_tab_behind_an_open_command_bar_keeps_the_bar_focused(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 3);
    focused_on(&browser, cx, &tabs[1]);
    browser.keys(cx, "cmd-l");
    frames(&browser, cx, 2);
    let bar_focused = |browser: &Browser, cx: &mut TestAppContext| {
        browser.update(cx, |view, window, cx| {
            view.panel.is_open() && view.panel.input.focus_handle(cx).is_focused(window)
        })
    };
    assert!(
        bar_focused(&browser, cx),
        "the command bar holds focus before the tab closes"
    );
    browser.close_tabs(cx, vec![tabs[0].clone()]);
    frames(&browser, cx, retry_frames());
    assert_eq!(browser.active(), tabs[1]);
    assert!(
        bar_focused(&browser, cx),
        "the command bar the person is typing in keeps focus when a tab closes behind it"
    );
    assert!(
        !any_page_holds_focus(&browser, cx),
        "no page steals focus from the open command bar"
    );
}

fn split_with_focus_on_the_inactive_pane(
    cx: &mut TestAppContext,
    before_focus: impl FnOnce(&Browser, &mut TestAppContext),
) -> (Browser, TabId, TabId) {
    let (browser, tabs) = pages_with_views(cx, 3);
    focused_on(&browser, cx, &tabs[1]);
    browser.split_tabs(
        cx,
        vec![tabs[0].clone(), tabs[1].clone()],
        Orientation::Horizontal,
    );
    frames(&browser, cx, retry_frames());
    let active = browser.active();
    let other = if active == tabs[0] {
        tabs[1].clone()
    } else {
        tabs[0].clone()
    };
    before_focus(&browser, cx);
    browser.update(cx, |view, window, cx| {
        assert!(
            view.natives.focus(&other, window, cx),
            "the inactive pane's view takes keyboard focus"
        );
        browser.host.dispatch(Action::CloseTabs {
            tabs: vec![other.clone()],
            last_closes_window: false,
        });
    });
    cx.run_until_parked();
    assert!(
        browser.state().tab(other.as_str()).is_none(),
        "the page that held focus closed"
    );
    assert_eq!(
        browser.active(),
        active,
        "the active tab stays the same while the focused page closes"
    );
    (browser, active, other)
}

#[gpui::test]
fn a_page_view_at_a_freed_views_address_still_activates_its_pane_on_focus(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 3);
    focused_on(&browser, cx, &tabs[1]);
    browser.split_tabs(
        cx,
        vec![tabs[0].clone(), tabs[1].clone()],
        Orientation::Horizontal,
    );
    frames(&browser, cx, retry_frames());
    let active = browser.active();
    let (other_index, other) = tabs
        .iter()
        .enumerate()
        .take(2)
        .find(|(_, tab)| **tab != active)
        .map(|(index, tab)| (index, tab.clone()))
        .expect("the split has an inactive pane");
    let freed_address = page_view_of(other_index);
    browser.host.set_native_views(other.clone(), None, None);
    browser.redraw(cx);
    browser
        .host
        .set_native_views(other.clone(), Some(freed_address), None);
    browser.redraw(cx);
    browser.update(cx, |view, window, cx| {
        assert!(
            view.natives.focus(&other, window, cx),
            "the pane's new page view takes keyboard focus"
        );
    });
    frames(&browser, cx, retry_frames());
    assert_eq!(
        browser.active(),
        other,
        "focusing the pane's new page view activates its tab"
    );
}

#[gpui::test]
fn a_closed_page_that_held_focus_without_becoming_active_returns_focus_to_the_active_page(
    cx: &mut TestAppContext,
) {
    let (browser, active, _) = split_with_focus_on_the_inactive_pane(cx, |_, _| {});
    frames(&browser, cx, retry_frames());
    assert!(
        page_holds_focus(&browser, cx, &active),
        "focus released with the closed page returns to the active page even though the active tab did not change"
    );
}

#[gpui::test]
fn a_closed_page_that_held_focus_under_a_peek_leaves_the_keyboard_on_the_browser_window(
    cx: &mut TestAppContext,
) {
    let (browser, _, _) = split_with_focus_on_the_inactive_pane(cx, |browser, cx| {
        browser.open_peek(cx, "https://peek.test/page", None);
    });
    assert!(
        browser
            .state()
            .shown_peek(browser.window.as_str())
            .is_some(),
        "the peek stays open, so no page takes focus back"
    );
    let window_holds_focus = browser.update(cx, |view, window, _| view.focus.is_focused(window));
    assert!(
        window_holds_focus,
        "the browser window keeps keyboard focus so its shortcuts still reach it after the focused page closed"
    );
    browser.keys(cx, "escape");
    assert!(
        browser
            .state()
            .shown_peek(browser.window.as_str())
            .is_none(),
        "escape still reaches the browser window and dismisses the peek"
    );
}

#[gpui::test]
fn search_tabs_releases_the_keyboard_when_the_field_disappears(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 2);
    focused_on(&browser, cx, &tabs[0]);
    let window = browser.window.as_str();
    for (query, key, expected) in [
        ("", "escape", &tabs[0]),
        ("nothingmatches", "enter", &tabs[0]),
        ("closed0", "enter", &tabs[0]),
        ("closed1", "enter", &tabs[1]),
    ] {
        browser.keys(cx, "cmd-shift-a");
        assert!(crate::sidebar::search_tabs::is_open(window));
        assert!(!any_page_holds_focus(&browser, cx));
        if !query.is_empty() {
            browser.typed(cx, query);
        }
        let asks = browser.host.page_focus_asks().len();
        browser.keys(cx, key);
        assert!(!crate::sidebar::search_tabs::is_open(window));
        assert_eq!(&browser.active(), expected);
        assert!(page_holds_focus(&browser, cx, expected), "{query} {key}");
        advance_frames(&browser, cx, 4);
        assert_eq!(
            browser.host.page_focus_asks()[asks..].last(),
            Some(expected)
        );
    }
}

#[gpui::test]
fn search_tabs_hides_the_command_bar_and_returns_focus_on_escape(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 2);
    browser.patch(cx, SettingsPatch::new().set("newTabOpens", "commandBar"));
    focused_on(&browser, cx, &tabs[0]);
    let key = browser.window.as_str();
    let bar_open = || browser.state().window(key).unwrap().chrome.command_bar.open;
    let assert_bar = |cx: &mut TestAppContext, text: &str| {
        assert!(!search_tabs::is_open(key));
        assert!(bar_open());
        assert!(browser.bounds(cx, "search-tabs").is_none());
        assert!(browser.bounds(cx, "command-panel").is_some());
        browser.update(cx, |view, window, cx| {
            assert!(view.panel.is_open() && !view.panel.is_hero());
            assert!(view.panel.input.focus_handle(cx).is_focused(window));
            assert_eq!(view.panel.input.read(cx).text(), text);
        });
    };
    for shortcut in [Some("cmd-l"), Some("cmd-t"), None] {
        browser.keys(cx, "cmd-shift-a");
        assert!(search_tabs::is_open(key));
        assert!(browser.bounds(cx, "search-tabs").is_some());
        if let Some(shortcut) = shortcut {
            browser.keys(cx, shortcut);
        } else {
            browser.act(
                cx,
                Action::SetCommandBar {
                    window: browser.window.clone(),
                    state: CommandBarState {
                        open: true,
                        ..Default::default()
                    },
                },
            );
        }
        assert!(!search_tabs::is_open(key));
        browser.typed(cx, "barquery");
        assert_bar(cx, "barquery");

        let asks = browser.host.page_focus_asks().len();
        browser.keys(cx, "cmd-shift-a");
        assert!(search_tabs::is_open(key));
        assert!(bar_open());
        assert!(browser.bounds(cx, "search-tabs").is_some());
        assert!(browser.bounds(cx, "command-panel").is_none());
        browser.typed(cx, "closed1");
        assert_eq!(search_tabs::query(key).as_deref(), Some("closed1"));
        browser.update(cx, |view, window, cx| {
            assert!(view.panel.is_open());
            assert_eq!(view.panel.input.read(cx).text(), "barquery");
            assert!(!view.panel.input.focus_handle(cx).is_focused(window));
        });
        assert_eq!(browser.host.page_focus_asks().len(), asks);
        browser.keys(cx, "escape");
        assert_bar(cx, "barquery");
        browser.typed(cx, "stilltyping");
        assert_bar(cx, "barquerystilltyping");

        browser.keys(cx, "cmd-shift-a");
        assert!(search_tabs::is_open(key));
        assert!(bar_open());
        browser.keys(cx, shortcut.unwrap_or("cmd-l"));
        assert!(!search_tabs::is_open(key));
        assert!(!bar_open());
    }
}

#[gpui::test]
fn search_tabs_returns_typing_to_the_new_tab_field(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "");
    assert!(browser.view(cx, |view| view.panel.is_hero()));
    browser.keys(cx, "cmd-shift-a");
    assert!(crate::sidebar::search_tabs::is_open(
        browser.window.as_str()
    ));
    browser.keys(cx, "escape");
    browser.typed(cx, "typing");
    browser.update(cx, |view, _, cx| {
        assert_eq!(view.panel.input.read(cx).text(), "typing");
    });
}

#[gpui::test]
fn closing_sidebar_editors_returns_the_keyboard_to_the_page(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 2);
    focused_on(&browser, cx, &tabs[0]);
    let key = browser.window.as_str();
    send_and_park(&browser, cx, crate::msg::Msg::command("changeTabIcon"));
    assert!(crate::sidebar::icon_picker::is_open(key));
    browser.keys(cx, "escape");
    assert!(!crate::sidebar::icon_picker::is_open(key));
    assert!(page_holds_focus(&browser, cx, &tabs[0]));
    crate::sidebar::tile_letters::open(key, Some(tabs[0].clone()));
    browser.redraw(cx);
    assert!(browser.bounds(cx, "tile-letters").is_some());
    browser.keys(cx, "escape");
    assert!(crate::sidebar::tile_letters::open_tab(key).is_none());
    assert!(page_holds_focus(&browser, cx, &tabs[0]));
}

fn addresses_of_every_internal_page() -> Vec<String> {
    use crate::pages::InternalPage;
    let next = |page: &InternalPage| match page {
        InternalPage::NewTab => Some(InternalPage::History {
            query: String::new(),
        }),
        InternalPage::History { .. } => Some(InternalPage::Bookmarks {
            query: String::new(),
        }),
        InternalPage::Bookmarks { .. } => Some(InternalPage::Downloads),
        InternalPage::Downloads => InternalPage::of("ardia://design-system"),
        #[cfg(any(debug_assertions, feature = "preview"))]
        InternalPage::Components { .. } => None,
        InternalPage::Plugin { .. } => None,
    };
    std::iter::successors(Some(InternalPage::NewTab), next)
        .map(|page| page.url())
        .collect()
}

fn keyboard_is_on_screen(browser: &Browser, cx: &mut TestAppContext) -> bool {
    browser.update(cx, |view, window, cx| {
        window
            .focused(cx)
            .is_some_and(|focused| focused == view.focus || focused.is_rendered(window))
    })
}

fn leave_a_page_with_a_focused_search_field(cx: &mut TestAppContext, address: &str, closes: bool) {
    let (browser, tabs) = pages_with_views(cx, 2);
    focused_on(&browser, cx, &tabs[1]);
    let page = browser.new_tab(cx, address);
    frames(&browser, cx, retry_frames());
    browser.click(cx, "page-search");
    let kept_by_the_system = browser.update(cx, |_, window, cx| window.focused(cx));
    assert!(kept_by_the_system.is_some());
    assert_eq!(browser.active(), page);
    assert!(!any_page_holds_focus(&browser, cx));
    if closes {
        browser.keys(cx, "cmd-w");
        assert!(browser.state().tab(page.as_str()).is_none());
    } else {
        browser.activate_tab(cx, &tabs[1]);
    }
    frames(&browser, cx, retry_frames());
    let next = browser.active();
    assert!(page_holds_focus(&browser, cx, &next));
    browser.keys(cx, "cmd-shift-a");
    assert!(search_tabs::is_open(browser.window.as_str()));
}

#[gpui::test]
fn closing_history_gives_the_keyboard_to_the_next_page(cx: &mut TestAppContext) {
    leave_a_page_with_a_focused_search_field(cx, "ardia://history", true);
}

#[gpui::test]
fn leaving_history_gives_the_keyboard_to_the_next_page(cx: &mut TestAppContext) {
    leave_a_page_with_a_focused_search_field(cx, "ardia://history", false);
}

#[gpui::test]
fn closing_bookmarks_gives_the_keyboard_to_the_next_page(cx: &mut TestAppContext) {
    leave_a_page_with_a_focused_search_field(cx, "ardia://bookmarks", true);
}

#[gpui::test]
fn leaving_bookmarks_gives_the_keyboard_to_the_next_page(cx: &mut TestAppContext) {
    leave_a_page_with_a_focused_search_field(cx, "ardia://bookmarks", false);
}

#[gpui::test]
fn a_control_that_lets_go_of_the_keyboard_while_on_screen_leaves_it_with_nothing(
    cx: &mut TestAppContext,
) {
    let (browser, _) = pages_with_views(cx, 1);
    browser.new_tab(cx, "ardia://history");
    frames(&browser, cx, retry_frames());
    browser.click(cx, "page-search");
    browser.update(cx, |_, window, cx| window.blur(cx));
    frames(&browser, cx, retry_frames());
    assert!(browser.update(cx, |_, window, cx| window.focused(cx).is_none()));
}

#[gpui::test]
fn two_windows_each_give_the_keyboard_to_their_own_page(cx: &mut TestAppContext) {
    let windows = [0, 10].map(|first| pages_with_views_from(cx, first, 1));
    for (browser, tabs) in &windows {
        focused_on(browser, cx, &tabs[0]);
        let page = browser.new_tab(cx, "ardia://history");
        frames(browser, cx, retry_frames());
        browser.click(cx, "page-search");
        browser.close_tabs(cx, vec![page]);
    }
    for _ in 0..3 {
        for (browser, _) in &windows {
            frames(browser, cx, retry_frames());
        }
    }
    for (browser, tabs) in &windows {
        assert!(page_holds_focus(browser, cx, &tabs[0]));
    }
}

#[gpui::test]
fn no_control_on_an_internal_page_takes_the_keyboard_with_it(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 1);
    let mut lost = Vec::new();
    for address in addresses_of_every_internal_page() {
        for stops in 0..12 {
            browser.update(cx, |view, window, cx| view.refocus_page(window, cx));
            frames(&browser, cx, retry_frames());
            assert!(page_holds_focus(&browser, cx, &tabs[0]));
            let page = browser.new_tab(cx, &address);
            frames(&browser, cx, retry_frames());
            for _ in 0..stops {
                browser.keys(cx, "tab");
            }
            browser.close_tabs(cx, vec![page]);
            frames(&browser, cx, retry_frames());
            if !keyboard_is_on_screen(&browser, cx) {
                lost.push(format!("{address} after {stops} presses of Tab"));
            }
        }
    }
    assert!(lost.is_empty(), "the keyboard went with the page: {lost:?}");
}

fn page_beside_a_focused_empty_pane(cx: &mut TestAppContext) -> (Browser, Vec<TabId>, TabId) {
    let (browser, tabs) = pages_with_views(cx, 2);
    focused_on(&browser, cx, &tabs[0]);
    let empty = open_empty_half(&browser, cx);
    assert_ne!(empty, tabs[0], "the empty half opened and is active");
    (browser, tabs, empty)
}

fn open_empty_half(browser: &Browser, cx: &mut TestAppContext) -> TabId {
    let clock = SteppedClock::start();
    browser.act(
        cx,
        Action::OpenSplitPane {
            window: browser.window.clone(),
            side: ardia_state::splits::SplitSide::Right,
            url: None,
        },
    );
    browser.settle_split_motion(cx);
    drop(clock);
    let empty = browser.active();
    assert!(
        empty_half_holds_focus(browser, cx, &empty),
        "the empty half's field has the keyboard as it opens"
    );
    empty
}

fn empty_half_holds_focus(browser: &Browser, cx: &mut TestAppContext, half: &TabId) -> bool {
    browser.update(cx, |view, window, cx| {
        view.split_empty
            .panes
            .get(half)
            .is_some_and(|pane| pane.panel.input.focus_handle(cx).is_focused(window))
    })
}

#[gpui::test]
fn closing_the_empty_half_with_the_shortcut_hands_the_keyboard_to_the_page_beside_it(
    cx: &mut TestAppContext,
) {
    let (browser, tabs, empty) = page_beside_a_focused_empty_pane(cx);
    browser.keys(cx, "cmd-w");
    assert!(browser.state().tab(empty.as_str()).is_none());
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    assert!(page_holds_focus(&browser, cx, &tabs[0]));
}

#[gpui::test]
fn closing_the_empty_half_from_the_store_hands_the_keyboard_to_the_page_beside_it(
    cx: &mut TestAppContext,
) {
    let (browser, tabs, empty) = page_beside_a_focused_empty_pane(cx);
    browser.close_tabs(cx, vec![empty]);
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    assert!(page_holds_focus(&browser, cx, &tabs[0]));
}

#[gpui::test]
fn leaving_the_empty_half_for_another_tab_hands_the_keyboard_to_that_page(cx: &mut TestAppContext) {
    let (browser, tabs, _) = page_beside_a_focused_empty_pane(cx);
    browser.activate_tab(cx, &tabs[1]);
    frames(&browser, cx, retry_frames());
    assert!(page_holds_focus(&browser, cx, &tabs[1]));
}

#[gpui::test]
fn shortcuts_work_right_after_the_empty_half_closed(cx: &mut TestAppContext) {
    let (browser, tabs, _) = page_beside_a_focused_empty_pane(cx);
    browser.keys(cx, "cmd-w");
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    browser.keys(cx, "cmd-shift-a");
    assert!(crate::sidebar::search_tabs::is_open(
        browser.window.as_str()
    ));
}

#[gpui::test]
fn a_field_that_has_the_keyboard_keeps_it_when_the_empty_half_closes(cx: &mut TestAppContext) {
    let (browser, tabs, empty) = page_beside_a_focused_empty_pane(cx);
    browser.keys(cx, "cmd-shift-a");
    assert!(crate::sidebar::search_tabs::is_open(
        browser.window.as_str()
    ));
    let asks = browser.host.page_focus_asks().len();
    browser.close_tabs(cx, vec![empty]);
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    assert!(!any_page_holds_focus(&browser, cx));
    assert_eq!(browser.host.page_focus_asks().len(), asks);
}

#[gpui::test]
fn an_address_typed_in_the_empty_half_gives_its_page_the_keyboard_once(cx: &mut TestAppContext) {
    let (browser, _, empty) = page_beside_a_focused_empty_pane(cx);
    browser
        .host
        .set_native_views(empty.clone(), Some(page_view_of(7)), None);
    let asks = browser.host.page_focus_asks().len();
    browser.typed(cx, "https://typed.test/page");
    browser.keys(cx, "enter");
    browser.redraw(cx);
    frames(&browser, cx, retry_frames());
    assert_eq!(browser.active(), empty);
    assert!(page_holds_focus(&browser, cx, &empty));
    assert_eq!(
        browser.host.page_focus_asks().split_off(asks),
        vec![empty],
        "the new page is asked to take the keyboard exactly once"
    );
}

#[gpui::test]
fn another_app_keeps_the_keyboard_when_the_empty_half_closes(cx: &mut TestAppContext) {
    let (browser, tabs, empty) = page_beside_a_focused_empty_pane(cx);
    cx.set_keys_elsewhere(browser.handle.into(), true);
    browser.visual(cx).deactivate_window();
    cx.run_until_parked();
    let asks = browser.host.page_focus_asks().len();
    browser.close_tabs(cx, vec![empty]);
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    assert_eq!(browser.host.page_focus_asks().len(), asks);
}

#[gpui::test]
fn closing_one_of_two_empty_halves_gives_the_other_ones_field_the_keyboard(
    cx: &mut TestAppContext,
) {
    let (browser, _, first) = page_beside_a_focused_empty_pane(cx);
    let second = open_empty_half(&browser, cx);
    assert_ne!(first, second);
    let asks = browser.host.page_focus_asks().len();
    browser.close_tabs(cx, vec![second]);
    assert_eq!(browser.active(), first);
    frames(&browser, cx, retry_frames());
    assert!(empty_half_holds_focus(&browser, cx, &first));
    assert_eq!(browser.host.page_focus_asks().len(), asks);
}

#[gpui::test]
fn closing_a_half_with_a_page_hands_the_keyboard_to_the_page_beside_it(cx: &mut TestAppContext) {
    let (browser, tabs) = pages_with_views(cx, 2);
    browser.split_tabs(cx, tabs.clone(), Orientation::Horizontal);
    browser.redraw(cx);
    focused_on(&browser, cx, &tabs[1]);
    browser.keys(cx, "cmd-w");
    assert_eq!(browser.active(), tabs[0]);
    frames(&browser, cx, retry_frames());
    assert!(page_holds_focus(&browser, cx, &tabs[0]));
}

fn new_tabs_open(browser: &Browser, cx: &mut TestAppContext, address: &str) {
    browser.act(
        cx,
        Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("newTabOpens", "page")
                .set("newTabUrl", address),
            from_sync: false,
        },
    );
}

fn new_page_after(
    browser: &Browser,
    cx: &mut TestAppContext,
    tabs: &[TabId],
    command: &'static str,
) -> TabId {
    send_and_park(browser, cx, crate::msg::Msg::command(command));
    let opened = browser.active();
    assert!(!tabs.contains(&opened), "{command} opens a tab");
    browser
        .host
        .set_native_views(opened.clone(), Some(page_view_of(7)), None);
    browser.redraw(cx);
    frames(browser, cx, retry_frames());
    opened
}

const HOME: &str = "https://home.test/";

#[gpui::test]
fn a_new_tab_at_a_custom_address_takes_the_keyboard_from_search_tabs(cx: &mut TestAppContext) {
    for command in ["newTab", "newTabInGroup"] {
        let (browser, tabs) = pages_with_views(cx, 2);
        browser.group_tabs(cx, vec![tabs[1].clone()], "Reading", false);
        new_tabs_open(&browser, cx, HOME);
        focused_on(&browser, cx, &tabs[1]);
        let key = browser.window.as_str();
        browser.keys(cx, "cmd-shift-a");
        assert!(crate::sidebar::search_tabs::is_open(key));
        let opened = new_page_after(&browser, cx, &tabs, command);
        assert!(!crate::sidebar::search_tabs::is_open(key), "{command}");
        assert!(page_holds_focus(&browser, cx, &opened), "{command}");
    }
}

#[gpui::test]
fn a_new_tab_at_a_custom_address_saves_an_unfinished_rename(cx: &mut TestAppContext) {
    for address in ["", HOME] {
        let (browser, tabs) = pages_with_views(cx, 2);
        new_tabs_open(&browser, cx, address);
        focused_on(&browser, cx, &tabs[1]);
        let target = crate::msg::RenameTarget::Tab(tabs[1].clone());
        send_and_park(&browser, cx, crate::msg::Msg::Rename(Some(target)));
        browser.typed(cx, "Renamed");
        let opened = new_page_after(&browser, cx, &tabs, "newTab");
        assert_eq!(browser.view(cx, |view| view.ui.rename.clone()), None);
        assert_eq!(
            browser.state().tabs[&tabs[1]].display_title(),
            "Renamed",
            "{address:?}"
        );
        assert_eq!(
            page_holds_focus(&browser, cx, &opened),
            !address.is_empty(),
            "{address:?}"
        );
    }
}
