use gpui::{Modifiers, MouseButton, TestAppContext};
use state::TabId;
use state::settings::SettingsPatch;

use super::support::{
    Browser, activate, active_profile as profile, advance_frames as frames, bar_titles,
};
use crate::UiHost;
use crate::pages::bookmarks::edits;

pub(super) const BOOKMARK: &str = "bookmarks-bar-item:Alpha";
const FOLDER: &str = "bookmarks-bar-item:Work";
const EMPTY_BAR: &str = "bookmarks-bar";
pub(super) const MENU: &str = "bookmarks-bar-menu";
const FOLDER_LIST: &str = "bookmark-folder-menu:0";

#[derive(Clone, Copy, Debug)]
enum Activation {
    BeforeThePress,
    AfterThePress,
}

const ORDERS: [Activation; 2] = [Activation::BeforeThePress, Activation::AfterThePress];

pub(super) fn viewless_page_under_a_bar(cx: &mut TestAppContext) -> (Browser, TabId, TabId) {
    let browser = Browser::open_with(cx, |host| host.enable_viewless_page_slots());
    let store = browser.host.store();
    let owner = profile(&browser);
    edits::add_url_to_bar(store, &owner, "Alpha", "https://alpha.example/").unwrap();
    let folder = edits::add_folder_to_bar(store, &owner, "Work").unwrap();
    edits::add_url(
        store,
        &owner,
        &folder,
        None,
        "Inside",
        "https://inside.example/",
    )
    .unwrap();
    browser.patch(cx, SettingsPatch::new().set("bookmarksBar", "always"));
    activate(cx, browser.handle.into());
    let other = browser.new_tab(cx, "https://other.example/");
    let page = browser.new_tab(cx, "https://page.example/");
    browser.redraw(cx);
    browser.settle_rows(cx);
    frames(&browser, cx, 4);
    assert_eq!(browser.active(), page);
    (browser, page, other)
}

fn the_pages_own_window_takes_the_keyboard(browser: &Browser, cx: &mut TestAppContext) {
    browser.visual(cx).deactivate_window();
    cx.run_until_parked();
    browser.redraw(cx);
}

pub(super) fn press(
    browser: &Browser,
    cx: &mut TestAppContext,
    item: &'static str,
    button: MouseButton,
) {
    let at = browser.drawn(cx, item).center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_down(at, button, Modifiers::none());
    visual.simulate_mouse_up(at, button, Modifiers::none());
    visual.run_until_parked();
}

fn press_from_the_page(
    browser: &Browser,
    cx: &mut TestAppContext,
    item: &'static str,
    button: MouseButton,
    order: Activation,
) {
    the_pages_own_window_takes_the_keyboard(browser, cx);
    match order {
        Activation::BeforeThePress => {
            activate(cx, browser.handle.into());
            press(browser, cx, item, button);
        }
        Activation::AfterThePress => {
            press(browser, cx, item, button);
            activate(cx, browser.handle.into());
        }
    }
    browser.redraw(cx);
}

fn asks_since(browser: &Browser, before: usize) -> Vec<TabId> {
    browser.host.page_focus_asks().split_off(before)
}

fn open_and_hold(
    browser: &Browser,
    cx: &mut TestAppContext,
    item: &'static str,
    button: MouseButton,
    shown: &'static str,
    order: Activation,
) -> usize {
    let before = browser.host.page_focus_asks().len();
    press_from_the_page(browser, cx, item, button, order);
    frames(browser, cx, 6);
    let asks = asks_since(browser, before);
    assert!(
        asks.is_empty(),
        "{shown}, {order:?}: giving the page the keyboard makes the window inactive, which closes the menu: {asks:?}"
    );
    browser.drawn(cx, shown);
    before
}

fn assert_page_asked_once(
    browser: &Browser,
    cx: &mut TestAppContext,
    before: usize,
    page: &TabId,
    case: &str,
) {
    frames(browser, cx, 8);
    assert_eq!(asks_since(browser, before), vec![page.clone()], "{case}");
}

#[gpui::test]
fn a_bookmarks_bar_menu_keeps_the_keyboard_until_escape_hands_it_to_the_page(
    cx: &mut TestAppContext,
) {
    for order in ORDERS {
        let (browser, page, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, BOOKMARK, MouseButton::Right, MENU, order);
        browser.keys(cx, "escape");
        assert!(browser.bounds(cx, MENU).is_none());
        assert_page_asked_once(&browser, cx, before, &page, &format!("escape, {order:?}"));
    }
}

#[gpui::test]
fn a_click_elsewhere_closes_the_bookmarks_bar_menu_and_hands_the_page_the_keyboard(
    cx: &mut TestAppContext,
) {
    for order in ORDERS {
        let (browser, page, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, BOOKMARK, MouseButton::Right, MENU, order);
        browser.click(cx, "sidebar-empty");
        assert!(browser.bounds(cx, MENU).is_none());
        assert_page_asked_once(&browser, cx, before, &page, &format!("click, {order:?}"));
    }
}

#[gpui::test]
fn choosing_an_item_of_the_bookmarks_bar_menu_hands_the_page_the_keyboard(cx: &mut TestAppContext) {
    for order in ORDERS {
        let (browser, page, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, BOOKMARK, MouseButton::Right, MENU, order);
        browser.click(cx, "bookmark-menu:Delete");
        assert_eq!(bar_titles(&browser), ["Work"]);
        assert_page_asked_once(&browser, cx, before, &page, &format!("delete, {order:?}"));
    }
}

#[gpui::test]
fn a_bookmark_folders_list_keeps_the_keyboard_until_it_closes(cx: &mut TestAppContext) {
    for order in ORDERS {
        let (browser, page, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, FOLDER, MouseButton::Left, FOLDER_LIST, order);
        browser.keys(cx, "escape");
        assert_page_asked_once(&browser, cx, before, &page, &format!("folder, {order:?}"));
    }
}

#[gpui::test]
fn dialogs_opened_from_the_bookmarks_bar_menu_keep_the_keyboard_for_their_field(
    cx: &mut TestAppContext,
) {
    for order in ORDERS {
        let (browser, _, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, BOOKMARK, MouseButton::Right, MENU, order);
        browser.click(cx, "bookmark-menu:Edit…");
        frames(&browser, cx, 8);
        let asks = asks_since(&browser, before);
        assert!(asks.is_empty(), "Edit, {order:?}: {asks:?}");
        browser.keys(cx, "cmd-a");
        browser.typed(cx, "Renamed");
        browser.keys(cx, "enter");
        assert_eq!(bar_titles(&browser), ["Renamed", "Work"]);

        let (browser, _, _) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, EMPTY_BAR, MouseButton::Right, MENU, order);
        browser.click(cx, "bookmark-menu:New Folder…");
        frames(&browser, cx, 8);
        let asks = asks_since(&browser, before);
        assert!(asks.is_empty(), "New Folder, {order:?}: {asks:?}");
        browser.typed(cx, "Made");
        browser.keys(cx, "enter");
        assert!(bar_titles(&browser).iter().any(|title| title == "Made"));
    }
}

#[gpui::test]
fn switching_tabs_under_an_open_bookmarks_bar_menu_hands_the_new_page_the_keyboard(
    cx: &mut TestAppContext,
) {
    for order in ORDERS {
        let (browser, _, other) = viewless_page_under_a_bar(cx);
        let before = open_and_hold(&browser, cx, BOOKMARK, MouseButton::Right, MENU, order);
        browser.activate_tab(cx, &other);
        frames(&browser, cx, 8);
        assert!(browser.bounds(cx, MENU).is_none());
        assert_eq!(
            asks_since(&browser, before).last(),
            Some(&other),
            "{order:?}"
        );
    }
}
