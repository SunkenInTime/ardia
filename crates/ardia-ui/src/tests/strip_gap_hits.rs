use gpui::{Modifiers, MouseButton, TestAppContext, point, px};

use super::support::{Browser, SteppedClock, tab_selector as selector, top_strip};
use crate::scale::px as scaled;
use crate::sidebar::strip_layout::GAP;

#[gpui::test]
fn the_gap_between_strip_tabs_belongs_to_the_nearer_tab(cx: &mut TestAppContext) {
    let browser: Browser = top_strip(cx);
    let first = browser.new_tab(cx, "https://example.org/first");
    let second = browser.new_tab(cx, "https://example.net/second");
    browser.rest_strip(cx);
    let left = browser.drawn(cx, selector("strip-tab", &first));
    let right = browser.drawn(cx, selector("strip-tab", &second));
    assert_eq!(right.left() - left.right(), px(GAP));
    let near_left = point(left.right() + px(1.), left.center().y);
    let near_right = point(right.left() - px(1.), right.center().y);

    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(near_left, None, Modifiers::none());
    visual.run_until_parked();
    browser.redraw(cx);
    assert!(
        browser
            .bounds(cx, selector("strip-close", &first))
            .is_some(),
        "the left half of the gap hovers the left tab"
    );

    let mut visual = browser.visual(cx);
    visual.simulate_click(near_left, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(browser.active(), first);

    let mut visual = browser.visual(cx);
    visual.simulate_click(near_right, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(browser.active(), second);

    let mut visual = browser.visual(cx);
    visual.simulate_mouse_down(near_left, MouseButton::Middle, Modifiers::none());
    visual.simulate_mouse_up(near_left, MouseButton::Middle, Modifiers::none());
    visual.run_until_parked();
    assert!(browser.state().tab(first.as_str()).is_none());
}

#[gpui::test]
fn the_gap_between_sidebar_rows_belongs_to_the_nearer_row(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let first = browser.new_tab(cx, "https://example.org/first");
    let second = browser.new_tab(cx, "https://example.net/second");
    browser.settle_rows(cx);
    let mut rows = [first, second].map(|id| {
        let bounds = browser.drawn(cx, selector("tab-row", &id));
        (id, bounds)
    });
    rows.sort_by(|a, b| a.1.top().partial_cmp(&b.1.top()).unwrap());
    let [(upper, above), (lower, below)] = rows;
    assert_eq!(
        below.top() - above.bottom(),
        scaled(ardia_theme::layout::sidebar::row_gap())
    );

    let mut visual = browser.visual(cx);
    visual.simulate_click(
        point(above.center().x, above.bottom() + px(0.5)),
        Modifiers::none(),
    );
    visual.run_until_parked();
    assert_eq!(browser.active(), upper);

    let mut visual = browser.visual(cx);
    visual.simulate_click(
        point(below.center().x, below.top() - px(0.5)),
        Modifiers::none(),
    );
    visual.run_until_parked();
    assert_eq!(browser.active(), lower);
}
