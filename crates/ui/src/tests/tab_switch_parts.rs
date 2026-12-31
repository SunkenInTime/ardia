use std::sync::Arc;

use gpui::TestAppContext;
use gpui::accesskit::Role;
use state::windows::WindowKind;
use state::{Action, TabId};

use super::support::Browser;
use crate::mock::MockUiHost;
use crate::sidebar::tab_row::rows_built;
use crate::window::browser_window::BrowserWindowView;
use crate::{OpenWindowTarget, UiHost, bind_global_keybindings, open_browser_window};

fn titled_tabs(browser: &Browser, cx: &mut TestAppContext, count: usize) -> Vec<TabId> {
    (0..count)
        .map(|i| {
            let tab = browser.new_tab(cx, &format!("https://site{i}.test/"));
            browser.act(
                cx,
                Action::RenameTab {
                    tab: tab.clone(),
                    title: Some(format!("Row {i}")),
                },
            );
            tab
        })
        .collect()
}

fn selected_rows(browser: &Browser, cx: &mut TestAppContext) -> Vec<String> {
    let tree = browser
        .handle
        .update(cx, |_, window, _| window.a11y_tree_for_tests())
        .expect("the window is open")
        .expect("an accessibility tree");
    let mut rows: Vec<String> = tree
        .nodes
        .iter()
        .filter(|(_, data)| data.role() == Role::Tab && data.is_selected() == Some(true))
        .filter_map(|(_, data)| data.label().map(str::to_owned))
        .filter(|label| label.starts_with("Row "))
        .collect();
    rows.sort();
    rows
}

#[gpui::test]
fn switching_tabs_rebuilds_only_the_rows_whose_selection_changed(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tabs = titled_tabs(&browser, cx, 20);
    browser
        .handle
        .update(cx, |_, window, _| window.activate_a11y_for_tests())
        .expect("the window is open");
    browser.activate_tab(cx, &tabs[2]);
    browser.redraw(cx);
    browser.settle_rows(cx);
    assert_eq!(selected_rows(&browser, cx), vec!["Row 2".to_owned()]);

    let before = rows_built();
    browser.activate_tab(cx, &tabs[5]);
    let switched = rows_built() - before;
    assert_eq!(
        selected_rows(&browser, cx),
        vec!["Row 5".to_owned()],
        "the new row is selected and the old one let go"
    );
    browser.settle_rows(cx);

    let before = rows_built();
    browser.redraw(cx);
    let everything = rows_built() - before;
    assert!(
        everything >= 10,
        "a full redraw rebuilds every shown row ({everything})"
    );
    assert!(
        (1..=2).contains(&switched),
        "a tab switch rebuilt {switched} rows instead of just the two that changed"
    );
}

#[gpui::test]
fn a_changed_page_redraws_the_card_and_address_field_and_keeps_every_row(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tabs = titled_tabs(&browser, cx, 20);
    browser.activate_tab(cx, &tabs[2]);
    browser.redraw(cx);
    browser.settle_rows(cx);
    let panes =
        |cx: &mut TestAppContext| browser.update(cx, |view, _, cx| view.pane_render_counts(cx));
    let (rows, drawn) = (rows_built(), panes(cx));
    browser.update(cx, |view, _, cx| view.redraw_page(cx));
    cx.run_until_parked();
    let redrawn = panes(cx);
    assert!(
        redrawn[1].0 > drawn[1].0,
        "the card draws the page it now shows"
    );
    assert!(
        redrawn[0].0 > drawn[0].0,
        "the sidebar draws the address field it can hold"
    );
    assert_eq!(rows_built(), rows, "no tab row changed, so none is rebuilt");
}

#[gpui::test]
fn a_changed_page_redraws_the_top_address_field(cx: &mut TestAppContext) {
    let _clock = super::support::SteppedClock::start();
    let browser = super::support::top_strip(cx);
    browser.update(cx, |_, window, _| window.activate_a11y_for_tests());
    let tab = browser.new_tab(cx, "https://story.example/");
    browser.settle_strip(cx);
    let reader_shown = |cx: &mut TestAppContext| {
        browser
            .update(cx, |_, window, _| window.a11y_tree_for_tests())
            .expect("an accessibility tree")
            .nodes
            .iter()
            .any(|(_, node)| {
                node.label()
                    .is_some_and(|label| label.starts_with("Hide Reader"))
            })
    };
    assert!(!reader_shown(cx));
    browser.host.set_reader(
        tab,
        crate::pages::reader::ReaderStatus {
            available: true,
            active: true,
        },
    );
    browser.update(cx, |view, _, cx| view.redraw_page(cx));
    cx.run_until_parked();
    assert!(reader_shown(cx));
}

#[gpui::test]
fn a_new_window_draws_its_panes_once(cx: &mut TestAppContext) {
    cx.update(bind_global_keybindings);
    let host = MockUiHost::fresh();
    let window = host
        .open_window(WindowKind::Main, Some("https://example.com/"))
        .expect("a window");
    let state = host.store().snapshot();
    cx.update(|cx| crate::keybindings::sync(&state, cx));
    cx.run_until_parked();
    let shared: Arc<dyn UiHost> = host;
    let handle = cx
        .update(|cx| {
            open_browser_window(
                shared,
                OpenWindowTarget {
                    window_id: window,
                    ..OpenWindowTarget::default()
                },
                cx,
            )
        })
        .expect("the window opens")
        .downcast::<BrowserWindowView>()
        .expect("a browser window");
    cx.run_until_parked();
    let counts = handle
        .update(cx, |view, _, cx| view.pane_render_counts(cx))
        .expect("the window is open");
    let sidebar_renders = counts[0].0;
    let card_renders = counts[1].0;
    assert_eq!(
        (sidebar_renders, card_renders),
        (1, 1),
        "opening a window draws the sidebar and card once, not again for appearance and the first store sync"
    );
    assert!(
        handle
            .update(cx, |view, _, _| view.report_sheet.is_none())
            .expect("the window is open"),
        "the report sheet waits until a report opens"
    );
}

#[gpui::test]
fn a_profile_switch_keeps_both_pages_section_generations(cx: &mut TestAppContext) {
    use crate::sidebar::model::shared_sections_for;

    let browser = Browser::open(cx);
    titled_tabs(&browser, cx, 3);
    let home = browser.profile();
    browser.create_profile(cx, "Work", None);
    let work = browser
        .state()
        .profile_order
        .iter()
        .find(|p| **p != home)
        .cloned()
        .expect("the work profile");
    browser.switch_profile(cx, &work);
    browser.new_tab(cx, "https://work.test/");
    browser.switch_profile(cx, &home);
    browser.new_tab(cx, "https://home.test/");
    let window = browser.window.as_str().to_owned();
    let state = browser.state();
    let shown = shared_sections_for(&state, &window, None).generation;
    let beside = shared_sections_for(&state, &window, Some(&work)).generation;

    browser.switch_profile(cx, &work);
    let state = browser.state();
    assert_eq!(
        state.window(&window).map(|w| w.profile_id.clone()),
        Some(work.clone())
    );
    assert_eq!(
        shared_sections_for(&state, &window, None).generation,
        beside,
        "the incoming page keeps the sections it was swiped in with"
    );
    assert_eq!(
        shared_sections_for(&state, &window, Some(&home)).generation,
        shown,
        "the outgoing page keeps the sections it was drawn with"
    );
}

#[gpui::test]
fn favicon_arrivals_rebuild_only_the_rows_still_showing_that_icon(cx: &mut TestAppContext) {
    use crate::primitives::favicon::readers::{self, IconKey};
    let _clock = super::support::SteppedClock::start();
    let browser = Browser::open(cx);
    let tabs = titled_tabs(&browser, cx, 40);
    browser.settle_rows(cx);
    let shown: Vec<_> = tabs
        .iter()
        .filter(|tab| {
            browser
                .bounds(cx, super::support::tab_row_selector(tab))
                .is_some()
        })
        .collect();
    assert!(shown.len() >= 10);
    let tabs = [shown[2], shown[4]];
    let icon = "https://icons.test/one.png";
    let other = "https://icons.test/two.png";
    let assign = |cx: &mut TestAppContext, i: usize, url: &str| {
        browser.update_page(
            cx,
            tabs[i],
            state::actions::PageUpdate {
                favicon: Some(Some(url.into())),
                ..Default::default()
            },
        );
    };
    assign(cx, 0, icon);
    assign(cx, 1, icon);
    browser.settle_rows(cx);
    for tab in tabs {
        super::support::tab_row(&browser, cx, tab);
        assert_eq!(
            browser
                .state()
                .tab(tab.as_str())
                .unwrap()
                .favicon
                .as_deref(),
            Some(icon)
        );
    }
    let redraw = |cx: &mut TestAppContext, url: &'static str| {
        let before = rows_built();
        let key = IconKey::Remote(url.into());
        cx.update(|cx| readers::notify(&[key.clone(), key], cx));
        cx.run_until_parked();
        rows_built() - before
    };
    assert_eq!(redraw(cx, other), 0);
    assert_eq!(redraw(cx, icon), 2);
    assign(cx, 1, other);
    browser.settle_rows(cx);
    assert_eq!(redraw(cx, icon), 1);
    assert_eq!(redraw(cx, other), 1);
}
