use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px, size};

use super::support::{Browser, tab_selector, top_strip};

const CARRIED: &str = "carried-tab";

fn with_room(browser: &Browser, cx: &mut TestAppContext) {
    browser
        .handle
        .update(cx, |_, window, _| {
            window.simulate_popup_room(Some(Bounds::new(
                point(px(-2000.), px(-2000.)),
                size(px(6000.), px(6000.)),
            )));
        })
        .expect("the window is open");
}

fn carry(
    browser: &Browser,
    cx: &mut TestAppContext,
    from: Bounds<Pixels>,
    stops: [Point<Pixels>; 2],
) {
    let step = |cx: &mut TestAppContext, at: Point<Pixels>| {
        let mut visual = browser.visual(cx);
        visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        browser.redraw(cx);
    };
    let start = from.center();
    browser
        .visual(cx)
        .simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    step(cx, start + point(px(12.), px(0.)));
    step(cx, start + point(px(24.), px(0.)));
    assert_eq!(
        browser.bounds(cx, CARRIED),
        None,
        "inside its own window the usual ghost is enough"
    );
    let mut seen = Vec::new();
    for stop in stops {
        step(cx, stop);
        let drawn = browser.drawn(cx, CARRIED);
        assert!(
            drawn.contains(&stop),
            "the tab is under the pointer at {stop:?}, not at {drawn:?}"
        );
        seen.push(drawn.origin - stop);
    }
    assert_eq!(
        seen[0], seen[1],
        "the tab keeps its place under the pointer"
    );
    step(cx, start);
    assert_eq!(browser.bounds(cx, CARRIED), None);
    step(cx, stops[0]);
    browser.drawn(cx, CARRIED);
    browser
        .visual(cx)
        .simulate_mouse_up(stops[0], MouseButton::Left, Modifiers::none());
    browser.redraw(cx);
    assert_eq!(
        browser.bounds(cx, CARRIED),
        None,
        "a drop puts the tab away"
    );
}

fn outside(browser: &Browser, cx: &mut TestAppContext) -> [Point<Pixels>; 2] {
    let viewport = browser
        .handle
        .update(cx, |_, window, _| window.viewport_size())
        .expect("the window is open");
    [
        point(viewport.width + px(300.), px(200.)),
        point(px(-250.), viewport.height + px(150.)),
    ]
}

#[gpui::test]
fn a_sidebar_tab_stays_visible_when_it_is_dragged_out_of_its_window(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://stays.test/");
    let tab = browser.new_tab(cx, "https://carried.test/");
    browser.settle_rows(cx);
    with_room(&browser, cx);
    let row = browser.drawn(cx, tab_selector("tab-row", &tab));
    let stops = outside(&browser, cx);
    carry(&browser, cx, row, stops);
}

#[gpui::test]
fn a_strip_tab_stays_visible_when_it_is_dragged_out_of_its_window(cx: &mut TestAppContext) {
    let browser = top_strip(cx);
    browser.new_tab(cx, "https://stays.test/");
    let tab = browser.new_tab(cx, "https://carried.test/");
    browser.rest_strip(cx);
    with_room(&browser, cx);
    let chip = browser.drawn(cx, tab_selector("strip-tab", &tab));
    let stops = outside(&browser, cx);
    carry(&browser, cx, chip, stops);
}
