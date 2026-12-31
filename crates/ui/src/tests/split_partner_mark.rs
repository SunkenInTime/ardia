use gpui::{AppContext as _, Modifiers, MouseButton, TestAppContext, point, px};
use state::actions::GroupPatch;
use state::model::{Orientation, TabPin};
use state::splits::SplitSide;
use state::{Action, TabId};

use super::support::{
    Browser, FRAME, SETTLE_FRAMES, SteppedClock, float_the_sidebar, id_selector as selector,
};

fn play_out(browser: &Browser, cx: &mut TestAppContext) {
    for _ in 0..SETTLE_FRAMES {
        crate::sidebar::motion_clock::advance(FRAME);
        browser.next_frame(cx);
        cx.run_until_parked();
    }
}

fn switch_to(browser: &Browser, cx: &mut TestAppContext, tab: &TabId) {
    browser.activate_tab(cx, tab);
    play_out(browser, cx);
}

fn face(browser: &Browser, cx: &mut TestAppContext, element: &'static str) -> Vec<String> {
    let bounds = browser.drawn(cx, element);
    let (quads, scale) = cx
        .update_window(browser.handle.into(), |_, window, _| {
            (window.painted_quads(), window.scale_factor())
        })
        .expect("the window is open");
    let (left, top) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let (right, bottom) = (f32::from(bounds.right()), f32::from(bounds.bottom()));
    let mut face: Vec<String> = quads
        .into_iter()
        .filter_map(|quad| {
            let x = quad.bounds.origin.x.0 / scale;
            let y = quad.bounds.origin.y.0 / scale;
            let w = quad.bounds.size.width.0 / scale;
            let h = quad.bounds.size.height.0 / scale;
            let inside =
                x >= left - 0.5 && y >= top - 0.5 && x + w <= right + 0.5 && y + h <= bottom + 0.5;
            let filled = quad.background.as_solid().is_none_or(|fill| fill.a > 0.0);
            let ringed = quad.border_color.a > 0.0 && quad.border_widths.top.0 > 0.0;
            (inside && (filled || ringed)).then(|| {
                format!(
                    "{:.1} {:.1} {w:.1} {h:.1} {:?} {:?}",
                    x - left,
                    y - top,
                    quad.background,
                    ringed.then_some(quad.border_color),
                )
            })
        })
        .collect();
    face.sort();
    face
}

fn assert_marked(
    browser: &Browser,
    cx: &mut TestAppContext,
    element: &'static str,
    focused: &TabId,
    outside: &TabId,
    what: &str,
) {
    switch_to(browser, cx, outside);
    let idle = face(browser, cx, element);
    switch_to(browser, cx, focused);
    assert_ne!(face(browser, cx, element), idle, "{what}");
    switch_to(browser, cx, outside);
    assert_eq!(
        face(browser, cx, element),
        idle,
        "{what}, and the mark leaves with the split"
    );
}

fn row(tab: &TabId) -> &'static str {
    selector("tab-row", tab.as_str())
}

fn tile(tab: &TabId) -> &'static str {
    selector("tile", tab.as_str())
}

fn split_row(browser: &Browser, pane: &TabId) -> &'static str {
    let split = browser
        .state()
        .split_of(pane.as_str())
        .expect("a split")
        .id
        .clone();
    selector("split-row", split.as_str())
}

fn pinned(browser: &Browser, cx: &mut TestAppContext, url: &str, pin: TabPin) -> TabId {
    let tab = browser.new_tab(cx, url);
    browser.set_pin(cx, &tab, Some(pin));
    tab
}

fn add_split_view(browser: &Browser, cx: &mut TestAppContext, from: &TabId) -> TabId {
    browser.activate_tab(cx, from);
    browser.act(
        cx,
        Action::OpenSplitPane {
            window: browser.window.clone(),
            side: SplitSide::Right,
            url: Some("https://beside.test/".to_owned()),
        },
    );
    browser.settle_rows(cx);
    let beside = browser.active();
    assert_ne!(&beside, from, "the new pane takes focus");
    assert_eq!(
        browser.state().tabs[&beside].pin,
        None,
        "the tab opened beside a pinned tab is a plain tab"
    );
    beside
}

#[gpui::test]
fn a_tab_added_beside_a_pinned_tab_and_the_pinned_tab_mark_each_other(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let lead = pinned(&browser, cx, "https://pinned.test/", TabPin::Row);
    let outside = browser.new_tab(cx, "https://outside.test/");
    let beside = add_split_view(&browser, cx, &lead);

    assert_marked(
        &browser,
        cx,
        row(&lead),
        &beside,
        &outside,
        "the pinned row is marked while the tab added beside it is focused",
    );
    assert_marked(
        &browser,
        cx,
        row(&beside),
        &lead,
        &outside,
        "the added tab is marked while the pinned row is focused",
    );
}

#[gpui::test]
fn a_link_opened_in_split_view_beside_a_pinned_tab_marks_both_sides(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let lead = pinned(&browser, cx, "https://pinned.test/", TabPin::Row);
    let outside = browser.new_tab(cx, "https://outside.test/");
    let link = browser.new_tab(cx, "https://link.test/");
    browser.act(
        cx,
        Action::SplitLinkTab {
            tab: link.clone(),
            page: lead.clone(),
        },
    );
    browser.settle_rows(cx);
    assert_eq!(browser.state().tabs[&link].pin, None);

    assert_marked(
        &browser,
        cx,
        row(&lead),
        &link,
        &outside,
        "the pinned row is marked while the link beside it is focused",
    );
    assert_marked(
        &browser,
        cx,
        row(&link),
        &lead,
        &outside,
        "the link is marked while the pinned row is focused",
    );
}

#[gpui::test]
fn a_top_app_and_the_tab_added_beside_it_mark_each_other(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let app = pinned(
        &browser,
        cx,
        "https://app.test/",
        TabPin::Tile { folder: None },
    );
    let outside = browser.new_tab(cx, "https://outside.test/");
    let beside = add_split_view(&browser, cx, &app);

    assert_marked(
        &browser,
        cx,
        tile(&app),
        &beside,
        &outside,
        "the Top App is marked while the tab beside it is focused",
    );
    assert_marked(
        &browser,
        cx,
        row(&beside),
        &app,
        &outside,
        "the tab is marked while the Top App is focused",
    );
}

#[gpui::test]
fn a_pinned_tab_beside_two_tabs_marks_their_row_and_is_marked(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for pin in [TabPin::Row, TabPin::Tile { folder: None }] {
        let browser = Browser::open(cx);
        let lead = pinned(&browser, cx, "https://pinned.test/", pin.clone());
        let outside = browser.new_tab(cx, "https://outside.test/");
        let first = add_split_view(&browser, cx, &lead);
        let second = add_split_view(&browser, cx, &first);
        let shared = split_row(&browser, &first);
        let lead_face = if pin.is_tile() {
            tile(&lead)
        } else {
            row(&lead)
        };

        assert_marked(
            &browser,
            cx,
            shared,
            &lead,
            &outside,
            "the two tabs' row is marked while the pinned tab is focused",
        );
        for focused in [&first, &second] {
            assert_marked(
                &browser,
                cx,
                lead_face,
                focused,
                &outside,
                "the pinned tab is marked while a tab of the split row is focused",
            );
        }
        browser.remove_window(cx);
    }
}

fn wash(browser: &Browser, cx: &mut TestAppContext, element: &'static str) -> Vec<String> {
    let bounds = browser.drawn(cx, element);
    let whole = format!(
        "0.0 0.0 {:.1} {:.1} ",
        f32::from(bounds.size.width),
        f32::from(bounds.size.height)
    );
    face(browser, cx, element)
        .into_iter()
        .filter(|quad| quad.starts_with(&whole) && quad.ends_with("None"))
        .collect()
}

fn point_at(browser: &Browser, cx: &mut TestAppContext, element: &'static str) {
    let at = browser.drawn(cx, element).center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(at, None, gpui::Modifiers::none());
    play_out(browser, cx);
}

#[gpui::test]
fn a_marked_row_still_shows_its_hover_highlight(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let lead = pinned(&browser, cx, "https://pinned.test/", TabPin::Row);
    let outside = browser.new_tab(cx, "https://outside.test/");
    let beside = add_split_view(&browser, cx, &lead);

    switch_to(&browser, cx, &lead);
    let marked = wash(&browser, cx, row(&beside));
    point_at(&browser, cx, row(&outside));
    let hovered = wash(&browser, cx, row(&outside));
    point_at(&browser, cx, row(&beside));

    assert_ne!(marked, hovered);
    assert_eq!(
        wash(&browser, cx, row(&beside)),
        hovered,
        "a marked row under the pointer lights like any other row"
    );
}

#[gpui::test]
fn a_marked_split_row_still_shows_its_hover_highlight(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let lead = pinned(&browser, cx, "https://pinned.test/", TabPin::Row);
    let outside = browser.new_tab(cx, "https://outside.test/");
    let first = add_split_view(&browser, cx, &lead);
    add_split_view(&browser, cx, &first);
    let shared = split_row(&browser, &first);

    switch_to(&browser, cx, &lead);
    let marked = wash(&browser, cx, shared);
    point_at(&browser, cx, row(&outside));
    let hovered = wash(&browser, cx, row(&outside));
    point_at(&browser, cx, shared);

    assert_ne!(marked, hovered);
    assert_eq!(wash(&browser, cx, shared), hovered);
}

#[gpui::test]
fn a_live_folder_item_that_is_the_other_pane_is_marked(cx: &mut TestAppContext) {
    use crate::sidebar::live_folders::rows;
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let lead = pinned(&browser, cx, "https://pinned.test/", TabPin::Row);
    let outside = browser.new_tab(cx, "https://outside.test/");
    let item = browser.new_tab(cx, "https://item.test/");
    browser.act(
        cx,
        Action::SetTabLiveItem {
            tab: item.clone(),
            live_item: Some(state::model::LiveItem {
                folder_id: "lf".into(),
                item_id: "1".into(),
                completed: false,
            }),
            home: None,
        },
    );
    browser.host.set_live_folder(
        rows::fixtures::folder(rows::FolderKind::PullRequests),
        rows::FolderData {
            items: vec![rows::fixtures::pr("1", rows::Section::Authored, None)],
            status: Some(rows::Status {
                state: rows::FetchState::Idle,
                last_fetch: Some(0),
                error: None,
            }),
            ..Default::default()
        },
    );
    browser.act(
        cx,
        Action::SplitLinkTab {
            tab: item,
            page: lead.clone(),
        },
    );
    browser.settle_rows(cx);

    assert_marked(
        &browser,
        cx,
        "live-item-row",
        &lead,
        &outside,
        "the live folder item is marked while the pinned row is focused",
    );
}

#[gpui::test]
fn a_tab_added_beside_a_pinned_folder_tab_shares_its_split_row(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let lead = browser.new_tab(cx, "https://foldered.test/");
    browser.group_tabs(cx, vec![lead.clone()], "Work", true);
    let folder = browser
        .state()
        .group_of(lead.as_str())
        .expect("the pinned folder")
        .id
        .clone();
    let folded = |collapsed: bool| GroupPatch {
        collapsed: Some(collapsed),
        ..GroupPatch::default()
    };
    browser.update_group(cx, &folder, folded(false));
    let beside = add_split_view(&browser, cx, &lead);
    let shared = split_row(&browser, &lead);

    browser.drawn(cx, shared);
    assert!(browser.bounds(cx, row(&lead)).is_none());
    assert!(browser.bounds(cx, row(&beside)).is_none());

    browser.update_group(cx, &folder, folded(true));
    browser.settle_rows(cx);
    browser.drawn(cx, shared);
}

#[gpui::test]
fn a_top_apps_folder_that_holds_the_other_pane_is_marked(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let app = pinned(
        &browser,
        cx,
        "https://app.test/",
        TabPin::Tile { folder: None },
    );
    let other = pinned(
        &browser,
        cx,
        "https://other.test/",
        TabPin::Tile { folder: None },
    );
    browser.act(
        cx,
        Action::AddToTileFolder {
            tabs: vec![other.clone()],
            onto: app.clone(),
            before: None,
        },
    );
    let outside = browser.new_tab(cx, "https://outside.test/");
    let beside = add_split_view(&browser, cx, &app);

    assert_marked(
        &browser,
        cx,
        "folder-tile",
        &beside,
        &outside,
        "the closed folder that holds the other pane is marked",
    );
    assert_marked(
        &browser,
        cx,
        row(&beside),
        &app,
        &outside,
        "the tab is marked while the folder's app is focused",
    );

    switch_to(&browser, cx, &beside);
    browser.click(cx, "folder-tile");
    play_out(&browser, cx);
    assert_ne!(
        face(&browser, cx, selector("folder-member", app.as_str())),
        face(&browser, cx, selector("folder-member", other.as_str())),
        "the open folder marks the app that is the other pane"
    );
}

#[gpui::test]
fn a_lifted_tile_of_two_joined_top_apps_takes_no_partner_fill(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tile_pin = TabPin::Tile { folder: None };
    let first = pinned(&browser, cx, "https://first.test/", tile_pin.clone());
    let second = pinned(&browser, cx, "https://second.test/", tile_pin);
    let outside = browser.new_tab(cx, "https://outside.test/");
    browser.act(
        cx,
        Action::SplitTabs {
            tabs: vec![first.clone(), second.clone()],
            orientation: Orientation::Horizontal,
        },
    );
    browser.settle_rows(cx);
    float_the_sidebar(&browser, cx);

    let lifted = |focused: &TabId, cx: &mut TestAppContext| {
        switch_to(&browser, cx, focused);
        let from = browser.drawn(cx, tile(&second)).center();
        let mut visual = browser.visual(cx);
        visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for lift in [-12., -14.] {
            let at = from + point(px(0.), px(lift));
            visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            play_out(&browser, cx);
        }
        assert_eq!(&browser.active(), focused, "lifting picks no tab yet");
        let ghost = wash(&browser, cx, "drag-ghost-tile-look");
        visual.simulate_mouse_up(from, MouseButton::Left, Modifiers::none());
        play_out(&browser, cx);
        ghost
    };

    let idle = lifted(&outside, cx);
    assert_eq!(
        lifted(&first, cx),
        idle,
        "the split's frame marks a joined pair, so neither tile is filled"
    );
}
