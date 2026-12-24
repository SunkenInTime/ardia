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
    multiple: bool,
) {
    let step = |cx: &mut TestAppContext, at: Point<Pixels>| {
        let mut visual = browser.visual(cx);
        visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        browser.redraw(cx);
    };
    let start = from.origin + point(px(34.), px(10.));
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
    let grab = browser
        .handle
        .update(cx, |_, _, cx| cx.active_drag_cursor_offset())
        .expect("the window is open")
        .expect("the tab is being dragged");
    for stop in stops {
        step(cx, stop);
        let drawn = browser.drawn(cx, CARRIED);
        assert_eq!(
            browser.bounds(cx, "drag-ghost-count").is_some(),
            multiple,
            "the preview shows a count only for multiple tabs at {stop:?}"
        );
        assert!(
            drawn.contains(&stop),
            "the tab is under the pointer at {stop:?}, not at {drawn:?}"
        );
        assert_eq!(
            stop - drawn.origin,
            grab,
            "the preview keeps its grab point"
        );
    }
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
    carry(&browser, cx, row, stops, false);
}

#[gpui::test]
fn the_selected_tab_count_follows_the_drag_over_the_page_and_outside(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.host.enable_page_slots();
    browser.new_tab(cx, "https://stays.test/");
    let first = browser.new_tab(cx, "https://first.test/");
    let second = browser.new_tab(cx, "https://second.test/");
    browser.select_tabs(cx, vec![first.clone(), second]);
    browser.settle_rows(cx);
    with_room(&browser, cx);
    let from = browser.drawn(cx, tab_selector("tab-row", &first));
    let page = browser
        .handle
        .update(cx, |_, window, _| {
            Bounds::new(Point::default(), window.viewport_size()).center()
        })
        .expect("the window is open");
    let [right, _] = outside(&browser, cx);
    carry(&browser, cx, from, [page, right], true);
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
    carry(&browser, cx, chip, stops, false);
}

#[gpui::test]
fn a_tab_dragged_over_a_page_that_covers_the_window_is_drawn_above_it(cx: &mut TestAppContext) {
    for (covers, strip) in [(true, false), (true, true), (false, false)] {
        let browser = if strip {
            top_strip(cx)
        } else {
            Browser::open(cx)
        };
        if covers {
            browser.host.enable_page_slots();
        }
        browser.new_tab(cx, "https://stays.test/");
        let tab = browser.new_tab(cx, "https://carried.test/");
        browser.settle_rows(cx);
        browser.rest_strip(cx);
        with_room(&browser, cx);
        let kind = if strip { "strip-tab" } else { "tab-row" };
        let start = browser.drawn(cx, tab_selector(kind, &tab)).center();
        let viewport = browser
            .handle
            .update(cx, |_, window, _| window.viewport_size())
            .expect("the window is open");
        let page = point(viewport.width * 0.6, viewport.height * 0.5);
        let edge = point(viewport.width - px(24.), viewport.height * 0.5);
        browser
            .visual(cx)
            .simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        let mut step = |at: Point<Pixels>| {
            browser
                .visual(cx)
                .simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            browser.redraw(cx);
            browser.bounds(cx, CARRIED).is_some_and(|b| b.contains(&at))
        };
        step(start + point(px(12.), px(0.)));
        let frame = point(viewport.width - px(2.), viewport.height * 0.5);
        for at in [page, edge, frame, edge] {
            assert_eq!(
                step(at),
                covers,
                "only a page above the window needs the tab drawn above it, here at {at:?}"
            );
        }
        step(edge);
        let hover = crate::sidebar::drag::with_drag(browser.window.as_str(), |s| s.page_hover);
        assert!(strip || hover.is_target(), "the edge offers a split");
        step(page);
        browser
            .visual(cx)
            .simulate_mouse_up(page, MouseButton::Left, Modifiers::none());
        browser.redraw(cx);
        assert_eq!(browser.bounds(cx, CARRIED), None);
    }
}
