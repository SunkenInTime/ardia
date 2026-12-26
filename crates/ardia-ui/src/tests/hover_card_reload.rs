use std::sync::Arc;
use std::time::Duration;

use ardia_state::model::TabLayout;
use ardia_state::{Action, TabId};
use gpui::{Modifiers, TestAppContext, point, px};

use super::pinned_close::{copy_here, top_apps_held_by_an_earlier_window};
use super::support::{Browser, tab_selector};
use crate::host::UiHost;

#[derive(Clone, Copy, PartialEq)]
enum OtherWindow {
    RunsThePage,
    PutItToSleep,
    WokeItAgain,
}

fn card_says_reload(
    cx: &mut TestAppContext,
    layout: TabLayout,
    [place, card]: [&'static str; 2],
    other: OtherWindow,
) -> bool {
    let (browser, [mail, _]) = top_apps_held_by_an_earlier_window(cx);
    browser.set_tab_layout(cx, layout);
    browser.settle_rows(cx);
    if other != OtherWindow::RunsThePage {
        browser.sleep_tabs(cx, vec![mail.clone()]);
        browser.redraw(cx);
    }
    if other == OtherWindow::WokeItAgain {
        browser.act(
            cx,
            Action::Navigate {
                tab: mail.clone(),
                input: "https://mail.example/".into(),
            },
        );
    }
    let copy = copy_here(&browser, &mail);
    assert!(browser.state().tabs[&copy].page.is_asleep());
    assert_eq!(
        ardia_state::pin_share::is_page_unloaded(&browser.state(), &copy),
        other == OtherWindow::PutItToSleep
    );
    browser.settle_rows(cx);
    let at = browser.drawn(cx, tab_selector(place, &copy)).center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.simulate_mouse_move(at + point(px(1.), px(0.)), None, Modifiers::none());
    let mut waited = 0;
    while visual.debug_bounds(card).is_none() {
        visual.executor().advance_clock(Duration::from_millis(10));
        visual.run_until_parked();
        waited += 10;
        assert!(waited < 2000, "{card} shows once the pointer rests");
    }
    visual.debug_bounds("hover-card-reload").is_some()
}

fn sidebar(cx: &mut TestAppContext, other: OtherWindow) -> bool {
    card_says_reload(cx, TabLayout::Sidebar, ["tile", "tab-hover-card"], other)
}

fn strip(cx: &mut TestAppContext, other: OtherWindow) -> bool {
    card_says_reload(cx, TabLayout::Top, ["strip-pin", "strip-hover-card"], other)
}

#[gpui::test]
fn the_sidebar_card_says_nothing_while_another_window_runs_the_page(cx: &mut TestAppContext) {
    assert!(!sidebar(cx, OtherWindow::RunsThePage));
}

#[gpui::test]
fn the_sidebar_card_says_it_once_the_page_sleeps_in_every_window(cx: &mut TestAppContext) {
    assert!(sidebar(cx, OtherWindow::PutItToSleep));
}

#[gpui::test]
fn the_sidebar_card_stops_saying_it_when_another_window_wakes_the_page(cx: &mut TestAppContext) {
    assert!(!sidebar(cx, OtherWindow::WokeItAgain));
}

#[gpui::test]
fn the_strip_card_says_nothing_while_another_window_runs_the_page(cx: &mut TestAppContext) {
    assert!(!strip(cx, OtherWindow::RunsThePage));
}

#[gpui::test]
fn the_strip_card_says_it_once_the_page_sleeps_in_every_window(cx: &mut TestAppContext) {
    assert!(strip(cx, OtherWindow::PutItToSleep));
}

#[gpui::test]
fn the_strip_card_stops_saying_it_when_another_window_wakes_the_page(cx: &mut TestAppContext) {
    assert!(!strip(cx, OtherWindow::WokeItAgain));
}

fn plain_tab(browser: &Browser, window: &ardia_state::WindowId, url: String) -> TabId {
    browser
        .host
        .store()
        .dispatch(Action::NewTab {
            window: window.clone(),
            tab: ardia_state::NewTab {
                url: Some(url),
                background: true,
                ..ardia_state::NewTab::default()
            },
        })
        .expect("a tab")
        .tab
        .expect("its id")
}

fn sidebar_kept_after_sleeping(cx: &mut TestAppContext, pinned: bool) -> bool {
    let (browser, [mail, _]) = top_apps_held_by_an_earlier_window(cx);
    let elsewhere = browser.state().tabs[&mail].window_id.clone();
    let plain = plain_tab(&browser, &elsewhere, "https://plain.example/".into());
    cx.run_until_parked();
    browser.redraw(cx);
    let drawn = |browser: &Browser, cx: &mut TestAppContext| {
        browser.view(cx, |view| view.sidebar_drawn().expect("a drawn sidebar"))
    };
    let before = drawn(&browser, cx);
    let tab = if pinned { mail } else { plain };
    browser.sleep_tabs(cx, vec![tab.clone()]);
    assert!(browser.state().tabs[&tab].page.is_asleep());
    browser.redraw(cx);
    Arc::ptr_eq(&before, &drawn(&browser, cx))
}

#[gpui::test]
fn only_a_page_this_window_lists_too_redraws_its_sidebar(cx: &mut TestAppContext) {
    assert!(sidebar_kept_after_sleeping(cx, false));
}

#[gpui::test]
fn a_shared_page_falling_asleep_elsewhere_redraws_this_sidebar(cx: &mut TestAppContext) {
    assert!(!sidebar_kept_after_sleeping(cx, true));
}

fn sidebar_draws(cx: &mut TestAppContext, windows: [&Browser; 2], action: Action) -> [u64; 2] {
    let drawn = |cx: &mut TestAppContext| {
        windows.map(|browser| browser.update(cx, |view, _, cx| view.pane_render_counts(cx)[0].0))
    };
    let before = drawn(cx);
    windows[0].act(cx, action);
    let after = drawn(cx);
    [after[0] - before[0], after[1] - before[1]]
}

#[gpui::test]
fn a_shared_page_costs_one_sidebar_draw_here_and_an_unrelated_one_none(cx: &mut TestAppContext) {
    const TABS: usize = 40;
    let (here, [mail, _]) = top_apps_held_by_an_earlier_window(cx);
    let elsewhere = here.state().tabs[&mail].window_id.clone();
    let there = Browser::show(cx, here.host.clone(), elsewhere.clone());
    let unrelated = plain_tab(&here, &elsewhere, "https://unrelated.example/".into());
    let mut at = 0;
    while here.state().tabs.len() < TABS {
        let window = [&here.window, &elsewhere][at % 2];
        plain_tab(&here, window, format!("https://plain{at}.example/"));
        at += 1;
    }
    cx.run_until_parked();
    for browser in [&here, &there] {
        browser.settle_rows(cx);
        browser.redraw(cx);
    }
    cx.run_until_parked();
    let sleep = |tab: &TabId| Action::SleepTabs {
        tabs: vec![tab.clone()],
    };
    let wake = |tab: &TabId, url: &str| Action::Navigate {
        tab: tab.clone(),
        input: url.into(),
    };
    let title = |tab: &TabId| Action::UpdatePage {
        tab: tab.clone(),
        update: ardia_state::actions::PageUpdate {
            title: Some("Renamed".into()),
            ..Default::default()
        },
    };
    let mut measured = Vec::new();
    for (name, action) in [
        ("shared page sleeps", sleep(&mail)),
        ("shared page wakes", wake(&mail, "https://mail.example/")),
        ("unrelated page sleeps", sleep(&unrelated)),
        (
            "unrelated page wakes",
            wake(&unrelated, "https://unrelated.example/"),
        ),
        ("unrelated title changes", title(&unrelated)),
    ] {
        let [this_window, other_window] = sidebar_draws(cx, [&here, &there], action);
        println!(
            "PERF\tshared_page_draws\t{name}\tthis_window={this_window}\tother_window={other_window}"
        );
        measured.push(this_window);
    }
    assert_eq!(here.state().tabs.len(), TABS);
    assert_eq!(measured, [1, 1, 0, 0, 0]);
}
