use gpui::AppContext as _;
use gpui::{TestAppContext, px};
use state::model::{Orientation, TabPin};
use state::settings::SettingsPatch;
use state::{Action, TabId};
use theme::layout::sidebar;

use super::support::{Browser, id_selector as selector};
use crate::sidebar::row_look;

fn top_apps(browser: &Browser, cx: &mut TestAppContext, urls: &[&str]) -> Vec<TabId> {
    let tiles: Vec<TabId> = urls.iter().map(|url| browser.new_tab(cx, url)).collect();
    for tab in &tiles {
        browser.set_pin(cx, tab, Some(TabPin::Tile { folder: None }));
    }
    browser.settle_rows(cx);
    tiles
}

fn split(browser: &Browser, cx: &mut TestAppContext, panes: &[&TabId]) -> &'static str {
    browser.split_tabs(
        cx,
        panes.iter().map(|tab| (*tab).clone()).collect(),
        Orientation::Horizontal,
    );
    browser.settle_rows(cx);
    let split = browser
        .state()
        .split_of(panes[0].as_str())
        .expect("a split")
        .id
        .clone();
    selector("tile-split", split.as_str())
}

fn focus(browser: &Browser, cx: &mut TestAppContext, tab: &TabId) {
    browser.activate_tab(cx, tab);
    browser.settle_rows(cx);
}

#[gpui::test]
fn two_top_apps_in_a_split_draw_as_one_card_with_the_tiles_where_they_were(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let tiles = top_apps(
        &browser,
        cx,
        &[
            "https://mail.test/",
            "https://chat-a.test/",
            "https://chat-b.test/",
        ],
    );
    let tile = |browser: &Browser, cx: &mut TestAppContext, tab: &TabId| {
        browser.drawn(cx, selector("tile", tab.as_str()))
    };
    let before: Vec<_> = tiles.iter().map(|tab| tile(&browser, cx, tab)).collect();
    let card = split(&browser, cx, &[&tiles[1], &tiles[2]]);
    let frame = browser.drawn(cx, card);
    let after: Vec<_> = tiles.iter().map(|tab| tile(&browser, cx, tab)).collect();
    assert_eq!(after, before, "joining moves no tile");
    assert_eq!(frame.left(), after[1].left());
    assert_eq!(frame.right(), after[2].right());
    assert!(after[0].right() < frame.left(), "Mail stays its own tile");
    let divider = browser.drawn(cx, "tile-split-divider");
    assert_eq!(divider.left(), after[1].right());
    assert_eq!(divider.size.width, px(sidebar::PINNED_TILE_GAP));
}

#[gpui::test]
fn the_split_card_stays_lit_whichever_pane_has_focus(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tiles = top_apps(
        &browser,
        cx,
        &[
            "https://mail.test/",
            "https://chat-a.test/",
            "https://chat-b.test/",
        ],
    );
    let card = split(&browser, cx, &[&tiles[1], &tiles[2]]);
    let frame = browser.drawn(cx, card);
    for pane in [&tiles[1], &tiles[2], &tiles[1]] {
        focus(&browser, cx, pane);
        assert_eq!(
            browser.bounds(cx, "tile-split-lit"),
            Some(frame),
            "the whole card is lit with {} focused",
            pane.as_str()
        );
    }
    focus(&browser, cx, &tiles[0]);
    assert_eq!(
        browser.bounds(cx, "tile-split-lit"),
        None,
        "the card rests once another page is shown"
    );
    assert_eq!(browser.bounds(cx, card), Some(frame), "and stays one card");
}

#[gpui::test]
fn split_top_apps_that_are_not_neighbours_stay_separate_tiles(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tiles = top_apps(
        &browser,
        cx,
        &[
            "https://chat-a.test/",
            "https://mail.test/",
            "https://chat-b.test/",
        ],
    );
    let card = split(&browser, cx, &[&tiles[0], &tiles[2]]);
    assert_eq!(browser.bounds(cx, card), None);
    assert_eq!(browser.bounds(cx, "tile-split-divider"), None);
}

#[gpui::test]
fn a_sleeping_split_with_no_closed_tiles_draws_no_divider(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.patch(cx, SettingsPatch::new().set("closedTopAppTiles", false));
    let tiles = top_apps(
        &browser,
        cx,
        &[
            "https://mail.test/",
            "https://chat-a.test/",
            "https://chat-b.test/",
        ],
    );
    split(&browser, cx, &[&tiles[1], &tiles[2]]);
    assert!(
        browser.bounds(cx, "tile-split-divider-line").is_some(),
        "a shown split draws its divider"
    );
    focus(&browser, cx, &tiles[0]);
    browser.act(
        cx,
        Action::ForgetPages {
            tabs: vec![tiles[1].clone(), tiles[2].clone()],
        },
    );
    browser.settle_rows(cx);
    let state = browser.state();
    for pane in &tiles[1..] {
        let tab = state.tab(pane.as_str()).expect("the pane");
        assert!(
            row_look::closed_top_app(&state, tab),
            "{} draws no closed tile",
            pane.as_str()
        );
    }
    assert_eq!(
        browser.bounds(cx, "tile-split-divider-line"),
        None,
        "no divider floats between closed panes"
    );
    assert!(
        browser.bounds(cx, "tile-split-divider").is_some(),
        "the gap keeps its place"
    );
}

fn faces(
    browser: &Browser,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Vec<(f32, f32, f32, f32, gpui::Background, f32)> {
    let element = browser.bounds(cx, selector).expect("drawn");
    let (quads, scale) = cx
        .update_window(browser.handle.into(), |_, window, _| {
            (window.painted_quads(), window.scale_factor())
        })
        .expect("the window is open");
    let (left, top) = (f32::from(element.left()), f32::from(element.top()));
    let (right, bottom) = (f32::from(element.right()), f32::from(element.bottom()));
    quads
        .into_iter()
        .filter_map(|quad| {
            let x = quad.bounds.origin.x.0 / scale;
            let y = quad.bounds.origin.y.0 / scale;
            let w = quad.bounds.size.width.0 / scale;
            let h = quad.bounds.size.height.0 / scale;
            let inside =
                x >= left - 0.5 && y >= top - 0.5 && x + w <= right + 0.5 && y + h <= bottom + 0.5;
            let painted = quad.background.as_solid().is_some_and(|fill| fill.a > 0.0);
            (inside && painted).then(|| {
                (
                    x - left,
                    y - top,
                    w,
                    h,
                    quad.background,
                    quad.corner_radii.top_left.0 / scale,
                )
            })
        })
        .collect()
}

#[gpui::test]
fn a_top_app_split_with_a_tab_draws_the_other_pane_as_part_of_the_selection(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let tiles = top_apps(&browser, cx, &["https://app.test/", "https://idle.test/"]);
    let (app, idle_tile) = (&tiles[0], &tiles[1]);
    let page = browser.new_tab(cx, "https://page.test/");
    let idle_row = browser.new_tab(cx, "https://idle-row.test/");
    browser.act(
        cx,
        Action::SplitTabs {
            tabs: vec![app.clone(), page.clone()],
            orientation: Orientation::Horizontal,
        },
    );
    browser.settle_rows(cx);
    assert_eq!(
        browser.state().tabs[app].pin,
        Some(TabPin::Tile { folder: None }),
        "the Top App stays a tile"
    );

    focus(&browser, cx, &page);
    let partner = faces(&browser, cx, selector("tile", app.as_str()));
    let control = faces(&browser, cx, selector("tile", idle_tile.as_str()));
    assert_ne!(
        partner, control,
        "the Top App in the split draws apart from an idle tile"
    );

    focus(&browser, cx, app);
    let partner = faces(&browser, cx, selector("tab-row", page.as_str()));
    let control = faces(&browser, cx, selector("tab-row", idle_row.as_str()));
    assert_ne!(
        partner, control,
        "the tab in the split draws apart from an idle row"
    );
}

struct MixedSplit {
    app: TabId,
    page: TabId,
    idle_tile: TabId,
    idle_row: TabId,
    outside: TabId,
}

fn mixed_split(browser: &Browser, cx: &mut TestAppContext) -> MixedSplit {
    let tiles = top_apps(browser, cx, &["https://app.test/", "https://idle.test/"]);
    let page = browser.new_tab(cx, "https://page.test/");
    let idle_row = browser.new_tab(cx, "https://idle-row.test/");
    let outside = browser.new_tab(cx, "https://outside.test/");
    split(browser, cx, &[&tiles[0], &page]);
    MixedSplit {
        app: tiles[0].clone(),
        page,
        idle_tile: tiles[1].clone(),
        idle_row,
        outside,
    }
}

#[gpui::test]
fn switching_away_from_a_split_clears_the_mark_on_its_row(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tabs = mixed_split(&browser, cx);
    let (row, idle) = (
        selector("tab-row", tabs.page.as_str()),
        selector("tab-row", tabs.idle_row.as_str()),
    );
    focus(&browser, cx, &tabs.app);
    assert_ne!(faces(&browser, cx, row), faces(&browser, cx, idle));
    browser.activate_tab(cx, &tabs.outside);
    assert_eq!(
        faces(&browser, cx, row),
        faces(&browser, cx, idle),
        "the row draws idle once its split is off screen"
    );
}

#[gpui::test]
fn switching_away_from_a_split_clears_the_mark_on_its_tile(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tabs = mixed_split(&browser, cx);
    let (tile, idle) = (
        selector("tile", tabs.app.as_str()),
        selector("tile", tabs.idle_tile.as_str()),
    );
    let sorted = |browser: &Browser, cx: &mut TestAppContext, selector: &'static str| {
        let mut shapes: Vec<String> = faces(browser, cx, selector)
            .iter()
            .map(|face| format!("{face:?}"))
            .collect();
        shapes.sort();
        shapes
    };
    focus(&browser, cx, &tabs.page);
    assert_ne!(sorted(&browser, cx, tile), sorted(&browser, cx, idle));
    browser.activate_tab(cx, &tabs.outside);
    assert_eq!(
        sorted(&browser, cx, tile),
        sorted(&browser, cx, idle),
        "the tile draws idle once its split is off screen"
    );
}
