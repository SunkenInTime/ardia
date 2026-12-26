use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px};

use super::capture::{
    capture_calls, capture_up, drag, offer, overlay, picture, shown_frame, visual,
};
use super::support::Browser;
use crate::host::UiHost;
use crate::mock::HostCall;
use crate::window::capture::{CaptureLookup, CapturePage, CapturePreview, CaptureRect, CaptureTo};

const AREA: CaptureRect = CaptureRect {
    x: 100.0,
    y: 120.0,
    w: 200.0,
    h: 100.0,
};

fn at(pane: Bounds<Pixels>, spot: (f32, f32)) -> Point<Pixels> {
    pane.origin + point(px(spot.0), px(spot.1))
}

fn review_up(browser: &Browser, cx: &mut TestAppContext) -> Bounds<Pixels> {
    let pane = capture_up(browser, cx);
    browser.update(cx, |view, _, _| view.capture.reviews = true);
    browser.redraw(cx);
    pane
}

fn select(browser: &Browser, cx: &mut TestAppContext, pane: Bounds<Pixels>) {
    drag(
        browser,
        cx,
        at(pane, (AREA.x, AREA.y)),
        at(pane, (AREA.x + AREA.w, AREA.y + AREA.h)),
    );
    browser.redraw(cx);
    capture_calls(browser);
}

fn press(browser: &Browser, cx: &mut TestAppContext, button: &'static str) {
    browser.redraw(cx);
    let center = browser.drawn(cx, button).center();
    let mut visual = visual(browser, cx);
    visual.simulate_mouse_move(center, None, Modifiers::none());
    capture_calls(browser);
    visual.simulate_mouse_down(center, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(center, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

fn show_preview(browser: &Browser, cx: &mut TestAppContext, preview: Option<CapturePreview>) {
    let mut shown = browser
        .host
        .capture_shown(&browser.window)
        .expect("a capture is up");
    shown.preview = preview;
    browser.host.set_capture_shown(Some(shown));
    browser.redraw(cx);
}

fn ready() -> CapturePreview {
    CapturePreview::Ready {
        picture: picture(),
        size: (1200, 4000),
    }
}

fn area_call(browser: &Browser, frame: u64, area: CaptureRect) -> HostCall {
    HostCall::CaptureArea {
        window: browser.window.clone(),
        frame,
        area,
    }
}

#[gpui::test]
fn a_selection_waits_for_copy(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    let frame = shown_frame(&browser);
    assert!(browser.bounds(cx, "capture-start-bar").is_some());
    select(&browser, cx, pane);
    assert!(browser.bounds(cx, "capture-start-bar").is_none());
    assert!(browser.bounds(cx, "capture-handle").is_some());
    assert_eq!(overlay(&browser, cx), Some(pane));
    press(&browser, cx, "capture-copy");
    assert_eq!(
        capture_calls(&browser),
        vec![area_call(&browser, frame, AREA)]
    );
    assert_eq!(overlay(&browser, cx), None);
}

#[gpui::test]
fn a_dragged_corner_changes_what_is_downloaded(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    let frame = shown_frame(&browser);
    select(&browser, cx, pane);
    drag(
        &browser,
        cx,
        at(pane, (300.0, 220.0)),
        at(pane, (340.0, 250.0)),
    );
    assert_eq!(capture_calls(&browser), Vec::new());
    press(&browser, cx, "capture-download");
    assert_eq!(
        capture_calls(&browser),
        vec![HostCall::SaveCaptureArea {
            window: browser.window.clone(),
            frame,
            area: CaptureRect {
                w: 240.0,
                h: 130.0,
                ..AREA
            },
        }]
    );
}

#[gpui::test]
fn a_selection_moves_from_its_middle_and_a_press_outside_starts_over(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    let frame = shown_frame(&browser);
    select(&browser, cx, pane);
    drag(
        &browser,
        cx,
        at(pane, (200.0, 170.0)),
        at(pane, (230.0, 190.0)),
    );
    browser.keys(cx, "enter");
    assert_eq!(
        capture_calls(&browser),
        vec![area_call(
            &browser,
            frame,
            CaptureRect {
                x: 130.0,
                y: 140.0,
                ..AREA
            }
        )]
    );

    let pane = review_up(&browser, cx);
    let frame = shown_frame(&browser);
    select(&browser, cx, pane);
    drag(
        &browser,
        cx,
        at(pane, (400.0, 300.0)),
        at(pane, (460.0, 350.0)),
    );
    browser.keys(cx, "enter");
    assert_eq!(
        capture_calls(&browser),
        vec![area_call(
            &browser,
            frame,
            CaptureRect {
                x: 400.0,
                y: 300.0,
                w: 60.0,
                h: 50.0,
            }
        )]
    );
}

#[gpui::test]
fn a_clicked_block_becomes_a_selection(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    let frame = shown_frame(&browser);
    let spot = (AREA.x + 20.0, AREA.y + 20.0);
    let mut visual = visual(&browser, cx);
    visual.simulate_mouse_move(at(pane, spot), None, Modifiers::none());
    visual.run_until_parked();
    let Some(HostCall::CaptureLookup { ask, point, .. }) = capture_calls(&browser).pop() else {
        panic!("hovering looks the block up");
    };
    browser.host.answer_capture_lookup(CaptureLookup {
        ask,
        point,
        blocks: vec![AREA],
        best: Some(0),
        timed_out: false,
    });
    browser.redraw(cx);
    visual.simulate_mouse_down(at(pane, spot), MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(at(pane, spot), MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(capture_calls(&browser), Vec::new());
    press(&browser, cx, "capture-copy");
    assert_eq!(
        capture_calls(&browser),
        vec![HostCall::CaptureBlock {
            window: browser.window.clone(),
            frame,
            block: AREA,
        }]
    );
}

#[gpui::test]
fn the_page_stays_put_under_a_selection_and_escape_ends_it(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    select(&browser, cx, pane);
    let mut visual = visual(&browser, cx);
    visual.simulate_event(gpui::ScrollEvent {
        position: at(pane, (200.0, 170.0)),
        delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
        touch_phase: gpui::TouchPhase::Moved,
        ..gpui::ScrollEvent::default()
    });
    visual.run_until_parked();
    assert_eq!(capture_calls(&browser), Vec::new());
    browser.keys(cx, "escape");
    assert_eq!(
        capture_calls(&browser),
        vec![HostCall::EndCapture(browser.window.clone())]
    );
}

#[gpui::test]
fn a_page_is_previewed_before_it_is_delivered(cx: &mut TestAppContext) {
    for (button, page) in [
        ("capture-whole", CapturePage::Whole),
        ("capture-visible", CapturePage::Visible),
    ] {
        let browser = Browser::open(cx);
        review_up(&browser, cx);
        press(&browser, cx, button);
        assert_eq!(
            capture_calls(&browser),
            vec![HostCall::PreviewCapture(browser.window.clone(), page)]
        );
        show_preview(&browser, cx, Some(CapturePreview::Taking));
        assert!(browser.bounds(cx, "capture-preview-wait").is_some());
        assert!(browser.bounds(cx, "capture-preview-picture").is_none());
        show_preview(&browser, cx, Some(ready()));
        assert!(browser.bounds(cx, "capture-preview-picture").is_some());
        press(&browser, cx, "capture-download");
        assert_eq!(
            capture_calls(&browser),
            vec![HostCall::DeliverCapture(
                browser.window.clone(),
                CaptureTo::File
            )]
        );
        assert_eq!(overlay(&browser, cx), None);
    }
}

#[gpui::test]
fn a_page_still_being_captured_waits_for_its_picture(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    review_up(&browser, cx);
    show_preview(&browser, cx, Some(CapturePreview::Taking));
    browser.keys(cx, "enter");
    browser.keys(cx, "cmd-c");
    assert_eq!(capture_calls(&browser), Vec::new());
    assert!(browser.bounds(cx, "capture-preview-wait").is_some());
    show_preview(&browser, cx, Some(ready()));
    browser.keys(cx, "enter");
    assert_eq!(
        capture_calls(&browser),
        vec![HostCall::DeliverCapture(
            browser.window.clone(),
            CaptureTo::Clipboard
        )]
    );
}

fn holds(browser: &Browser) -> Vec<bool> {
    let calls = browser.host.take_calls().into_iter();
    calls
        .filter_map(|call| match call {
            HostCall::HoldCapture(_, held) => Some(held),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn a_selection_dropped_by_a_resize_lets_the_next_frame_in(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    offer(&browser, (1.0, 1.0));
    browser.redraw(cx);
    holds(&browser);
    drag(
        &browser,
        cx,
        at(pane, (100.0, 120.0)),
        at(pane, (300.0, 220.0)),
    );
    browser.redraw(cx);
    assert_eq!(holds(&browser), vec![true, false]);
    assert!(browser.bounds(cx, "capture-selection-bar").is_none());
}

#[gpui::test]
fn a_late_element_never_becomes_a_selection_under_a_preview(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    let spot = (AREA.x + 20.0, AREA.y + 20.0);
    let mut visual = visual(&browser, cx);
    visual.simulate_mouse_down(at(pane, spot), MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(at(pane, spot), MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    let Some(HostCall::CaptureLookup { ask, point, .. }) = capture_calls(&browser).pop() else {
        panic!("a click looks the element up");
    };
    press(&browser, cx, "capture-whole");
    browser.host.answer_capture_lookup(CaptureLookup {
        ask,
        point,
        blocks: vec![AREA],
        best: Some(0),
        timed_out: false,
    });
    show_preview(&browser, cx, Some(ready()));
    assert_eq!(holds(&browser), Vec::<bool>::new());
}

#[gpui::test]
fn a_selection_holds_its_picture_until_it_is_dropped(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    browser.host.take_calls();
    select(&browser, cx, pane);
    drag(
        &browser,
        cx,
        at(pane, (200.0, 170.0)),
        at(pane, (230.0, 190.0)),
    );
    assert_eq!(holds(&browser), Vec::<bool>::new());
    drag(
        &browser,
        cx,
        at(pane, (500.0, 400.0)),
        at(pane, (560.0, 450.0)),
    );
    assert_eq!(holds(&browser), vec![false, true]);
}

#[gpui::test]
fn a_retake_goes_back_to_choosing(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    review_up(&browser, cx);
    show_preview(&browser, cx, Some(ready()));
    assert!(browser.bounds(cx, "capture-start-bar").is_none());
    press(&browser, cx, "capture-retake");
    assert_eq!(
        capture_calls(&browser),
        vec![HostCall::RetakeCapture(browser.window.clone())]
    );
    browser.redraw(cx);
    assert!(browser.bounds(cx, "capture-preview").is_none());
    assert!(browser.bounds(cx, "capture-start-bar").is_some());
}

#[gpui::test]
fn a_tall_preview_scrolls_inside_the_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let pane = review_up(&browser, cx);
    show_preview(&browser, cx, Some(ready()));
    let card = browser.drawn(cx, "capture-preview");
    assert!(card.top() >= pane.top() && card.bottom() <= pane.bottom());
    let picture = browser.drawn(cx, "capture-preview-picture");
    assert!(picture.size.height > px(100.0));
    assert!(picture.bottom() <= card.bottom());
}

#[gpui::test]
fn every_control_fits_the_narrowest_split_pane(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let narrowest = px(crate::content::split_view::MIN_PANE_POINTS);
    let mut pane = review_up(&browser, cx);
    for _ in 0..3 {
        let window = browser.update(cx, |_, window, _| window.viewport_size());
        visual(&browser, cx).simulate_resize(gpui::size(
            window.width - pane.size.width + narrowest,
            window.height,
        ));
        pane = review_up(&browser, cx);
    }
    assert!(
        (pane.size.width - narrowest).abs() <= px(2.0),
        "{pane:?} is as narrow as a split pane gets"
    );
    let fits = |cx: &mut TestAppContext, control: &'static str| {
        let drawn = browser.drawn(cx, control);
        assert!(
            drawn.left() >= pane.left() && drawn.right() <= pane.right(),
            "{control} at {drawn:?} is cut off by {pane:?}"
        );
    };
    for control in ["capture-start-bar", "capture-whole", "capture-visible"] {
        fits(cx, control);
    }
    drag(
        &browser,
        cx,
        at(pane, (20.0, 120.0)),
        at(pane, (200.0, 260.0)),
    );
    browser.redraw(cx);
    for control in ["capture-selection-bar", "capture-copy", "capture-download"] {
        fits(cx, control);
    }
    show_preview(&browser, cx, Some(ready()));
    for control in ["capture-retake", "capture-copy", "capture-download"] {
        fits(cx, control);
    }
}

#[gpui::test]
fn the_overlay_cuts_the_page_out_from_under_it(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| host.enable_page_slots());
    assert!(browser.host.measured_page_holes().is_empty());
    let pane = review_up(&browser, cx);
    cx.run_until_parked();
    let covered = browser.host.measured_page_holes().iter().any(|hole| {
        hole.frame.width >= f64::from(f32::from(pane.size.width))
            && hole.frame.height >= f64::from(f32::from(pane.size.height))
    });
    assert!(
        covered,
        "{:?} leaves the native page over {pane:?}",
        browser.host.measured_page_holes()
    );
}
