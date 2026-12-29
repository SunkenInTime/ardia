use std::time::Duration;

use ardia_state::model::TabPin;
use ardia_state::omnibox::new_tab::NEW_TAB_ADDRESS;
use ardia_state::settings::SettingsPatch;
use gpui::{ExternalItems, ExternalPaths, FileDropEvent, InputEvent as _, Pixels, Point};
use gpui::{TestAppContext, point, px};

use super::support::{Browser, InWindow, SteppedClock, active_profile, bar_titles, tab_selector};
use crate::UiHost as _;
use crate::mock::HostCall;
use crate::pages::bookmarks::edits;
use crate::sidebar::motion_clock;

const LINK: &str = "https://dropped.example/saved";

fn link() -> ExternalItems {
    ExternalItems {
        urls: vec![LINK.into()],
        text: Some(LINK.into()),
        ..Default::default()
    }
}

fn words() -> ExternalItems {
    ExternalItems {
        text: Some("three plain words".into()),
        ..Default::default()
    }
}

fn mail_link() -> ExternalItems {
    ExternalItems {
        urls: vec!["mailto:someone@dropped.example".into()],
        ..Default::default()
    }
}

fn takes(browser: &Browser, cx: &mut TestAppContext, event: FileDropEvent) -> bool {
    let result = cx.in_window(browser.handle.into(), |_, window, cx| {
        window.dispatch_event(event.to_platform_input(), cx)
    });
    browser.redraw(cx);
    !result.propagate
}

fn drop_at(
    browser: &Browser,
    cx: &mut TestAppContext,
    position: Point<Pixels>,
    enter: FileDropEvent,
) -> bool {
    takes(browser, cx, enter);
    let over = takes(browser, cx, FileDropEvent::Pending { position });
    let taken = takes(browser, cx, FileDropEvent::Submit { position });
    assert_eq!(over, taken, "the pointer said the same as the drop");
    assert!(!cx.update(|cx| cx.has_active_drag()));
    cx.run_until_parked();
    browser.redraw(cx);
    taken
}

fn outcome(browser: &Browser) -> (usize, Vec<String>, usize) {
    let went = |call: &HostCall| matches!(call, HostCall::Navigate { .. });
    (
        browser.tab_count(),
        bar_titles(browser),
        browser
            .host
            .calls()
            .iter()
            .filter(|call| went(call))
            .count(),
    )
}

fn with_a_bookmark(cx: &mut TestAppContext) -> Browser {
    let browser = Browser::open(cx);
    let profile = active_profile(&browser);
    let store = browser.host.store();
    edits::add_url_to_bar(store, &profile, "Alpha", "https://alpha.example/").unwrap();
    browser
}

fn full_sidebar(cx: &mut TestAppContext) -> Browser {
    let browser = with_a_bookmark(cx);
    let first = browser.active();
    let pinned = browser.new_tab(cx, "https://pinned.test/");
    browser.pin_tabs(cx, vec![pinned], Some(TabPin::TILE));
    let member = browser.new_tab(cx, "https://member.test/");
    browser.group_tabs(cx, vec![member], "Folder", true);
    browser.patch(cx, SettingsPatch::new().set("bookmarksBar", "always"));
    browser.activate_tab(cx, &first);
    browser.redraw(cx);
    browser.settle_rows(cx);
    browser
}

fn assert_answers(
    browser: &Browser,
    cx: &mut TestAppContext,
    place: &str,
    at: Point<Pixels>,
    takes_words: bool,
) {
    for (items, wanted) in [(words(), takes_words), (mail_link(), false), (link(), true)] {
        let before = outcome(browser);
        let enter = FileDropEvent::ItemsEntered {
            position: at,
            items: items.clone(),
        };
        let taken = drop_at(browser, cx, at, enter);
        assert_eq!(taken, wanted, "{items:?} on {place}");
        assert_eq!(
            outcome(browser) != before,
            taken,
            "{items:?} on {place} is reported as what happened to it"
        );
        browser.settle_rows(cx);
    }
}

#[gpui::test]
fn each_place_in_the_sidebar_and_the_bars_reports_a_drop_as_what_it_did(cx: &mut TestAppContext) {
    for place in [
        "sidebar-empty",
        "new-tab-row",
        "tab-row",
        "pinned-grid",
        "group-header",
        "bookmarks-bar",
    ] {
        let browser = full_sidebar(cx);
        let selector = match place {
            "tab-row" => tab_selector("tab-row", &browser.active()),
            place => place,
        };
        let at = browser.drawn(cx, selector).center();
        assert_answers(&browser, cx, place, at, false);
    }
}

#[gpui::test]
fn the_tab_strip_reports_a_drop_as_what_it_did(cx: &mut TestAppContext) {
    let browser = full_sidebar(cx);
    browser.keys(cx, "shift-cmd-s");
    browser.redraw(cx);
    let tab = tab_selector("strip-tab", &browser.active());
    let at = browser.drawn(cx, tab).center();
    assert_answers(&browser, cx, "strip-tab", at, false);
}

#[gpui::test]
fn a_new_tab_page_searches_for_dropped_words(cx: &mut TestAppContext) {
    let browser = with_a_bookmark(cx);
    for (items, wanted) in [(link(), true), (words(), true), (mail_link(), false)] {
        let tab = browser.new_tab(cx, NEW_TAB_ADDRESS);
        browser.activate_tab(cx, &tab);
        browser.redraw(cx);
        let position = browser.drawn(cx, "new-tab-page").center();
        let before = outcome(&browser);
        let enter = FileDropEvent::ItemsEntered { position, items };
        assert_eq!(drop_at(&browser, cx, position, enter), wanted);
        assert_eq!(outcome(&browser) != before, wanted);
    }
}

#[gpui::test]
fn a_drag_without_files_is_not_reported_as_copied(cx: &mut TestAppContext) {
    let browser = full_sidebar(cx);
    let empty = browser.drawn(cx, "sidebar-empty").center();
    for position in [empty, point(px(4.), px(4.))] {
        let enter = FileDropEvent::Entered {
            position,
            paths: ExternalPaths(Default::default()),
        };
        assert!(!drop_at(&browser, cx, position, enter));
    }
}

#[gpui::test]
fn words_let_go_over_the_bookmarks_bar_leave_no_mark(cx: &mut TestAppContext) {
    let browser = full_sidebar(cx);
    let position = browser.drawn(cx, "bookmarks-bar").center();
    let spot = |browser: &Browser, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let ui = crate::bookmarks_bar::ui_for(&browser.window, cx);
            ui.read(cx).spot.is_some()
        })
    };
    let items = words();
    takes(
        &browser,
        cx,
        FileDropEvent::ItemsEntered { position, items },
    );
    takes(&browser, cx, FileDropEvent::Pending { position });
    assert!(spot(&browser, cx), "the bar marks where a drop would land");
    takes(&browser, cx, FileDropEvent::Submit { position });
    assert!(!spot(&browser, cx), "the mark goes away with the drag");
}

#[gpui::test]
fn the_gap_between_the_tabs_closes_when_an_outside_drag_ends(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let ends: [fn(Point<Pixels>) -> FileDropEvent; 2] = [words_let_go, |_| FileDropEvent::Exited];
    for (end, still_frames) in ends.into_iter().flat_map(|end| [(end, 0), (end, 1)]) {
        let browser = with_a_bookmark(cx);
        let first = browser.active();
        browser.new_tab(cx, "https://second.test/");
        browser.activate_tab(cx, &first);
        browser.redraw(cx);
        browser.settle_rows(cx);
        let row = tab_selector("tab-row", &first);
        let position = browser.drawn(cx, row).center();
        let rest = browser.drawn(cx, "new-tab-row");
        let send = |cx: &mut TestAppContext, event: FileDropEvent| {
            cx.in_window(browser.handle.into(), |_, window, cx| {
                window.dispatch_event(event.to_platform_input(), cx)
            });
            cx.run_until_parked();
        };
        let frame = |cx: &mut TestAppContext| {
            motion_clock::advance(Duration::from_millis(16));
            browser.next_frame(cx);
            cx.run_until_parked();
        };
        let items = words();
        send(cx, FileDropEvent::ItemsEntered { position, items });
        for _ in 0..40 {
            send(cx, FileDropEvent::Pending { position });
            frame(cx);
        }
        assert_ne!(browser.drawn(cx, "new-tab-row"), rest, "a gap opens");
        send(cx, end(position));
        for _ in 0..still_frames {
            browser.next_frame(cx);
            cx.run_until_parked();
        }
        for _ in 0..40 {
            frame(cx);
        }
        assert_eq!(browser.drawn(cx, "new-tab-row"), rest, "the gap closes");
    }
}

fn words_let_go(position: Point<Pixels>) -> FileDropEvent {
    FileDropEvent::Submit { position }
}
