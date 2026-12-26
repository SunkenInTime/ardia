use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_theme::layout::sidebar;
use gpui::{Modifiers, ScrollPhase, TestAppContext};

use super::support::{Browser, SteppedClock, row_selector, swipe_event};

fn look(doc: serde_json::Value) -> Option<ardia_theme::theme_look::ThemeLook> {
    let mut problems = Vec::new();
    let look = ardia_theme::theme_look::parse_look(
        "t.json",
        doc.as_object().expect("an object"),
        &mut problems,
    );
    assert!(problems.is_empty(), "{problems:?}");
    look
}

pub(super) struct ThreadLook;

impl Drop for ThreadLook {
    fn drop(&mut self) {
        ardia_theme::theme_look::set_thread_look(ardia_theme::theme_look::ThreadLook::Inherit);
    }
}

pub(super) fn wear(doc: serde_json::Value) -> ThreadLook {
    ardia_theme::theme_look::set_thread_look(ardia_theme::theme_look::ThreadLook::from_override(
        look(doc),
    ));
    ThreadLook
}

#[gpui::test]
fn a_themes_layout_hides_the_sidebar_parts_it_names(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.create_profile(cx, "Work", Some(ardia_theme::ProfileColor::Blue));
    browser.redraw(cx);
    assert!(browser.bounds(cx, "new-tab-row").is_some());
    assert!(browser.bounds(cx, "profile-indicator").is_some());
    let _look = wear(serde_json::json!({"layout": {"hide": ["newTab", "profile"]}}));
    browser.redraw(cx);
    assert!(
        browser.bounds(cx, "new-tab-row").is_none(),
        "the New Tab row stayed"
    );
    assert!(
        browser.bounds(cx, "profile-indicator").is_none(),
        "the profile name stayed"
    );
}

#[gpui::test]
fn a_themes_layout_moves_the_sidebar_field_to_the_bottom_or_hides_it(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.patch(cx, SettingsPatch::new().set("addressBar", "sidebar"));
    browser.redraw(cx);
    let top = browser.drawn(cx, "arc-address");
    {
        let _look = wear(serde_json::json!({"layout": {"addressField": "bottom"}}));
        browser.redraw(cx);
        let bottom = browser.drawn(cx, "arc-address");
        let sidebar = browser.drawn(cx, "sidebar");
        assert!(
            bottom.top() > top.top() + gpui::px(200.0)
                && bottom.bottom() <= sidebar.bottom() + gpui::px(0.5),
            "{bottom:?} isn't at the bottom of {sidebar:?} (it was at {top:?})"
        );
    }
    let _look = wear(serde_json::json!({"layout": {"hide": ["addressField"]}}));
    browser.redraw(cx);
    assert!(
        browser.bounds(cx, "arc-address").is_none(),
        "the hidden field still shows"
    );
}

#[gpui::test]
fn a_theme_spaces_the_top_apps_and_the_list_under_them(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tabs = ["a", "b", "row"].map(|name| browser.new_tab(cx, &format!("https://{name}.test/")));
    for tab in &tabs[..2] {
        browser.set_pin(cx, tab, Some(TabPin::TILE));
    }
    browser.set_pin(cx, &tabs[2], Some(TabPin::Row));
    browser.settle_rows(cx);
    let gaps = |cx: &mut TestAppContext| {
        let tile = |cx: &mut TestAppContext, tab: &ardia_state::TabId| {
            browser.drawn(cx, format!("tile:{tab}").leak())
        };
        let (first, second) = (tile(cx, &tabs[0]), tile(cx, &tabs[1]));
        let row = browser.drawn(cx, row_selector(&tabs[2]));
        (second.left() - first.right(), row.top() - first.bottom())
    };
    let stock = gaps(cx);
    let _look = wear(serde_json::json!({"metrics": {"pinnedGap": 10, "pinnedToList": 28}}));
    assert!(
        cx.update(|cx| crate::scale::sync(&browser.state(), cx)),
        "the theme's gaps count as a change of metrics"
    );
    browser.redraw(cx);
    browser.settle_rows(cx);
    let themed = gaps(cx);
    assert_eq!(stock.0, gpui::px(sidebar::PINNED_TILE_GAP));
    assert_eq!(themed.0, gpui::px(10.0));
    assert_eq!(themed.1 - stock.1, gpui::px(28.0 - sidebar::PINNED_TO_LIST));
}

#[gpui::test]
fn a_themes_gap_under_the_top_apps_holds_when_they_scroll_and_nothing_is_pinned(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let tiles: Vec<_> = (0..24)
        .map(|i| browser.new_tab(cx, &format!("https://tile-{i}.test/")))
        .collect();
    for tab in &tiles {
        browser.set_pin(cx, tab, Some(TabPin::TILE));
    }
    let tab = browser.new_tab(cx, "https://ordinary.test/");
    let [first_tile, last_tile]: [&'static str; 2] =
        [&tiles[0], &tiles[23]].map(|tile| &*format!("tile:{tile}").leak());
    let mut stock = Vec::new();
    for themed in [false, true] {
        let _look = themed.then(|| wear(serde_json::json!({"metrics": {"pinnedToList": 28}})));
        cx.update(|cx| crate::scale::sync(&browser.state(), cx));
        for (index, height) in [1000.0, 500.0].into_iter().enumerate() {
            cx.simulate_window_resize(
                browser.handle.into(),
                gpui::size(gpui::px(1000.0), gpui::px(height)),
            );
            browser.redraw(cx);
            browser.settle_rows(cx);
            let last = browser.drawn(cx, last_tile);
            let grid = last.bottom() - browser.drawn(cx, first_tile).top();
            let share = browser.drawn(cx, "sidebar-pages").size.height * crate::sidebar::DOCK_SHARE;
            assert_eq!(grid > share, index == 1, "the grid scrolls only when short");
            let gap = browser.drawn(cx, row_selector(&tab)).top() - last.bottom();
            if themed {
                assert_eq!(gap - stock[index], gpui::px(22.0), "at {height} pt");
            } else {
                stock.push(gap);
            }
        }
    }
}

fn swipe_past_the_first_space(browser: &Browser, cx: &mut TestAppContext) {
    let at = browser.drawn(cx, "sidebar").center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.simulate_event(swipe_event(at, 0.0, ScrollPhase::Began));
    for _ in 0..12 {
        visual.simulate_event(swipe_event(at, 40.0, ScrollPhase::Changed));
    }
    visual.simulate_event(swipe_event(at, 0.0, ScrollPhase::Ended));
    visual.run_until_parked();
    browser.settle_rows(cx);
}

#[gpui::test]
fn a_theme_opens_the_library_past_the_first_space_and_leaving_shows_the_tabs(
    cx: &mut TestAppContext,
) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let first = browser.new_tab(cx, "https://first.test/");
    let second = browser.new_tab(cx, "https://second.test/");
    browser.settle_rows(cx);
    swipe_past_the_first_space(&browser, cx);
    assert!(
        browser.bounds(cx, "sidebar-library").is_none(),
        "no theme asked for the Library"
    );

    let _look = wear(serde_json::json!({"layout": {"library": "swipe"}}));
    browser.redraw(cx);
    swipe_past_the_first_space(&browser, cx);
    let sidebar = browser.drawn(cx, "sidebar");
    let library = browser.drawn(cx, "sidebar-library");
    assert_eq!(library.left(), sidebar.left());
    assert_eq!(library.size.width, sidebar.size.width);
    assert!(
        browser.bounds(cx, row_selector(&first)).is_none(),
        "the Space's tabs are gone from the window while the Library rests"
    );

    browser.click(cx, "sidebar-library-back");
    browser.settle_rows(cx);
    assert!(browser.bounds(cx, "sidebar-library").is_none());
    let row = browser.drawn(cx, row_selector(&first));
    assert!(row.left() >= sidebar.left() && row.right() <= sidebar.right());

    swipe_past_the_first_space(&browser, cx);
    assert!(browser.bounds(cx, "sidebar-library").is_some());
    browser.activate_tab(cx, &first);
    browser.settle_rows(cx);
    assert!(
        browser.bounds(cx, "sidebar-library").is_none(),
        "picking another tab goes back to the Space"
    );
    assert!(browser.bounds(cx, row_selector(&second)).is_some());
}

#[gpui::test]
fn closing_a_window_forgets_its_library_list(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let _look = wear(serde_json::json!({"layout": {"library": "swipe"}}));
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://first.test/");
    let download = serde_json::json!({
        "id": "d1", "url": "https://files.test/a.zip", "filename": "a.zip", "path": "",
        "state": "finished", "received": 1.0, "total": 1.0
    });
    browser.upsert_download(cx, serde_json::from_value(download).expect("a download"));
    swipe_past_the_first_space(&browser, cx);
    assert!(browser.bounds(cx, "download-row-d1").is_some());
    let key = format!("library-downloads:{}", browser.window);
    let kept = || crate::primitives::virtual_list::keeps_key(|kept| kept == key);
    assert!(kept());
    crate::primitives::virtual_list::forget_window(browser.window.as_str());
    assert!(!kept());
}
