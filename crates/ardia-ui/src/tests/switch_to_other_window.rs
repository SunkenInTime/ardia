use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_state::splits::SplitSide;
use ardia_state::windows::{CommandBarPlacementState, CommandBarState, NewTabTarget, WindowKind};
use ardia_state::{Action, TabId, WindowId};
use gpui::TestAppContext;

use super::support::{Browser, active_profile};
use crate::mock::HostCall;

fn other_window_with(browser: &Browser, cx: &mut TestAppContext, url: &str) -> (WindowId, TabId) {
    let other = browser
        .host
        .open_window(WindowKind::Main, Some(url))
        .expect("a second window");
    browser.act(
        cx,
        Action::FocusWindow {
            window: browser.window.clone(),
        },
    );
    let state = browser.state();
    let tab = state
        .active_tab(other.as_str())
        .map(|t| t.id.clone())
        .expect("the second window shows its tab");
    (other, tab)
}

fn bar_into_blank(browser: &Browser, cx: &mut TestAppContext) -> TabId {
    let blank = browser.new_tab(cx, "");
    browser.act(
        cx,
        Action::SetCommandBar {
            window: browser.window.clone(),
            state: CommandBarState {
                open: true,
                initial_text: String::new(),
                new_tab: Some(NewTabTarget::Into(blank.clone())),
                placement: CommandBarPlacementState::Centred,
            },
        },
    );
    assert!(browser.view(cx, |view| view.panel().is_open()));
    blank
}

fn raised(browser: &Browser) -> Vec<WindowId> {
    browser
        .host
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            HostCall::RaiseWindow(window) => Some(window),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn switch_to_tab_in_another_window_brings_that_window_forward(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (other, x) = other_window_with(&browser, cx, "https://x.example/");
    let blank = bar_into_blank(&browser, cx);
    browser.typed(cx, "x.example");
    browser.keys(cx, "enter");
    let state = browser.state();
    assert_eq!(
        state.active_tab(other.as_str()).map(|t| t.id.clone()),
        Some(x),
        "the picked tab is the one its window shows"
    );
    assert_eq!(
        state.focus_order.first(),
        Some(&other),
        "the window holding the picked tab becomes the focused window, as the old app's switchToTab did"
    );
    assert_eq!(
        raised(&browser),
        vec![other],
        "the host brings it on screen"
    );
    assert_eq!(
        state
            .active_tab(browser.window.as_str())
            .map(|t| t.id.clone()),
        Some(blank),
        "the old app keeps the blank tab the bar was opened on, so the window it leaves doesn't fall back to another tab"
    );
}

#[gpui::test]
fn switch_to_tab_in_the_same_window_raises_nothing(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let here = browser.new_tab(cx, "https://here.example/");
    bar_into_blank(&browser, cx);
    browser.typed(cx, "here.example");
    browser.keys(cx, "enter");
    assert_eq!(browser.active(), here);
    assert_eq!(browser.state().focus_order.first(), Some(&browser.window));
    assert!(raised(&browser).is_empty());
}

#[gpui::test]
fn return_switches_to_a_renamed_pinned_tab_instead_of_completing_its_site(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = active_profile(&browser);
    for _ in 0..5 {
        browser.act(
            cx,
            Action::RecordVisit {
                profile: profile.clone(),
                url: "https://mail.example.com/".into(),
                title: "Example Mail".into(),
                favicon: None,
            },
        );
    }
    let pinned = browser.new_tab(cx, "https://mail.example.com/u/0/#inbox");
    browser.act(
        cx,
        Action::RenameTab {
            tab: pinned.clone(),
            title: Some("Work mail".into()),
        },
    );
    browser.set_pin(cx, &pinned, Some(TabPin::Row));
    for typed in ["mail", "work"] {
        let blank = bar_into_blank(&browser, cx);
        let tabs = browser.tab_count();
        browser.typed(cx, typed);
        browser.keys(cx, "enter");
        assert_eq!(browser.active(), pinned, "{typed}");
        assert_eq!(browser.tab_count(), tabs, "{typed}");
        let blank_url = browser
            .state()
            .tab(blank.as_str())
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        assert!(
            !blank_url.contains("mail.example.com"),
            "{typed}: {blank_url}"
        );
    }
}

#[gpui::test]
fn picking_a_tab_from_sidebar_search_in_another_window_brings_it_forward(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (other, x) = other_window_with(&browser, cx, "https://x.example/");
    browser.update(cx, |view, window, cx| {
        view.handle(crate::msg::Msg::SwitchToTab(x.clone()), window, cx)
    });
    cx.run_until_parked();
    let state = browser.state();
    assert_eq!(
        state.active_tab(other.as_str()).map(|t| t.id.clone()),
        Some(x)
    );
    assert_eq!(state.focus_order.first(), Some(&other));
    assert_eq!(raised(&browser), vec![other]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Shared,
    Row,
    TopApp,
    InFolder,
}

const KINDS: [Kind; 4] = [Kind::Shared, Kind::Row, Kind::TopApp, Kind::InFolder];

fn copy_in(browser: &Browser, window: &WindowId, key: &str) -> TabId {
    let state = browser.state();
    let mut tabs = state.tabs.values();
    let copy = tabs.find(|t| t.window_id == *window && t.pin_key() == key);
    copy.expect("every window has the tab").id.clone()
}

fn page_on_screen_in_the_other_window(
    browser: &Browser,
    cx: &mut TestAppContext,
    kind: Kind,
) -> (WindowId, String) {
    let patch = SettingsPatch::new().set("shareTabsAcrossWindows", kind == Kind::Shared);
    browser.patch(cx, patch);
    let page = browser.new_tab(cx, "https://shared.example/");
    match kind {
        Kind::Shared => {}
        Kind::Row => browser.set_pin(cx, &page, Some(TabPin::Row)),
        Kind::TopApp => browser.set_pin(cx, &page, Some(TabPin::TILE)),
        Kind::InFolder => browser.group_tabs(cx, vec![page.clone()], "Folder", true),
    }
    let key = browser.state().tabs[&page].pin_key().to_owned();
    browser.new_tab(cx, "https://front.example/");
    let (other, _) = other_window_with(browser, cx, "https://beside.example/");
    show(browser, cx, &other, &key);
    let window = browser.window.clone();
    browser.act(cx, Action::FocusWindow { window });
    (other, key)
}

fn show(browser: &Browser, cx: &mut TestAppContext, window: &WindowId, key: &str) {
    let focus = window.clone();
    browser.act(cx, Action::FocusWindow { window: focus });
    let tab = copy_in(browser, window, key);
    browser.act(cx, Action::ActivateTab { tab });
}

fn stayed_here(browser: &Browser, key: &str, why: &str) {
    let state = browser.state();
    let shown = state.active_tab(browser.window.as_str()).expect("a tab");
    assert_eq!(shown.pin_key(), key, "{why}: the page is on screen here");
    assert_eq!(state.focus_order.first(), Some(&browser.window), "{why}");
    assert!(
        raised(browser).is_empty(),
        "{why}: no other window is raised"
    );
}

#[gpui::test]
fn a_tab_every_window_has_is_switched_to_in_the_window_that_asked(cx: &mut TestAppContext) {
    for kind in KINDS {
        let browser = Browser::open(cx);
        let (_, key) = page_on_screen_in_the_other_window(&browser, cx, kind);
        bar_into_blank(&browser, cx);
        browser.typed(cx, "shared.example");
        browser.keys(cx, "enter");
        stayed_here(&browser, &key, &format!("{kind:?}"));
    }
}

#[gpui::test]
fn a_page_that_moves_away_while_the_bar_is_open_still_comes_here(cx: &mut TestAppContext) {
    for kind in KINDS {
        let browser = Browser::open(cx);
        let (other, key) = page_on_screen_in_the_other_window(&browser, cx, kind);
        let window = browser.window.clone();
        show(&browser, cx, &window, &key);
        let blank = bar_into_blank(&browser, cx);
        browser.typed(cx, "shared.example");
        let picked = copy_in(&browser, &browser.window, &key);
        let tab = copy_in(&browser, &other, &key);
        crate::UiHost::dispatch(&*browser.host, Action::ActivateTab { tab });
        assert_eq!(browser.state().tabs[&picked].window_id, other, "{kind:?}");
        browser.keys(cx, "enter");
        assert_ne!(browser.active(), blank, "{kind:?}");
        stayed_here(&browser, &key, &format!("{kind:?}"));
    }
}

#[gpui::test]
fn a_tab_picked_for_an_empty_half_fills_it_here(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (_, key) = page_on_screen_in_the_other_window(&browser, cx, Kind::Shared);
    browser.act(
        cx,
        Action::OpenSplitPane {
            window: browser.window.clone(),
            side: SplitSide::Right,
            url: None,
        },
    );
    browser.redraw(cx);
    browser.typed(cx, "shared.example");
    browser.keys(cx, "enter");
    stayed_here(&browser, &key, "an empty half");
    let split = browser.state();
    let split = split.split_of(browser.active().as_str());
    assert_eq!(split.expect("still a split").tab_ids().len(), 2);
}
