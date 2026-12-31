use std::time::Duration;

use gpui::{LayerMotion, LayerSlide, Modifiers, ScrollPhase, TestAppContext};
use state::Action;
use state::settings::SettingsPatch;

use super::support::{Browser, MacGlass, SteppedClock, swipe_event};
use crate::sidebar::{motion_clock, pager};

const FRAMES_RECORDING_AFTER_A_SWITCH: usize = 2;

fn two_pages_of_tiles(cx: &mut TestAppContext, layers: bool) -> Browser {
    let browser = Browser::open(cx);
    browser.visual(cx).composite_mac_glass(true);
    browser.visual(cx).set_supports_layer_motion(layers);
    crate::look::note_liquid_glass_available(true);
    let home = browser.profile();
    browser.create_profile(cx, "Work", None);
    let order = browser.state().profile_order.clone();
    for profile in order.iter().rev() {
        browser.switch_profile(cx, profile);
        for index in 0..3 {
            let tab = browser.new_tab(cx, &format!("https://{profile}{index}.example/"));
            let pin = Some(state::model::TabPin::TILE);
            browser.act(cx, Action::SetPin { tab, pin });
        }
        browser.new_tab(cx, "https://page.example/");
    }
    browser.patch(cx, SettingsPatch::new().set("glassTintAmount", 0.5));
    browser.switch_profile(cx, &home);
    browser.settle_rows(cx);
    browser.redraw(cx);
    browser
}

fn slides(browser: &Browser, cx: &mut TestAppContext) -> Vec<LayerSlide> {
    browser.update(cx, |_, window, _| {
        let layers = window.rendered_scene().composited_groups().into_iter();
        layers.filter_map(|layer| layer.slide).collect()
    })
}

fn tiles(browser: &Browser, cx: &mut TestAppContext) -> Vec<(u64, f32)> {
    browser.update(cx, |_, window, _| {
        let regions = window.rendered_scene().liquid_glass_regions.iter();
        let tiles = regions.filter_map(|tile| Some((tile.group_id?, tile.bounds.left().0)));
        tiles.collect()
    })
}

fn swipe(browser: &Browser, cx: &mut TestAppContext, dx: f32, phase: ScrollPhase) {
    let at = browser.drawn(cx, "sidebar").center();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.simulate_event(swipe_event(at, dx, phase));
    cx.run_until_parked();
    browser.redraw(cx);
}

fn position(browser: &Browser) -> f32 {
    let now = motion_clock::now();
    pager::with_pager(browser.window.as_str(), |pager| pager.position(now))
}

#[gpui::test]
fn a_swipe_moves_each_page_and_its_glass_in_a_layer_that_rests(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = two_pages_of_tiles(cx, true);
    swipe(&browser, cx, 0.0, ScrollPhase::Began);
    for _ in 0..4 {
        swipe(&browser, cx, -40.0, ScrollPhase::Changed);
    }
    let first = slides(&browser, cx);
    assert_eq!(first.len(), 2, "both pages slide in layers of their own");
    let resting = tiles(&browser, cx);
    assert!(resting.len() >= 6, "{resting:?}");
    swipe(&browser, cx, -40.0, ScrollPhase::Changed);
    let second = slides(&browser, cx);
    assert_eq!(tiles(&browser, cx), resting, "only the layers move");
    for (slot, (before, after)) in first.iter().zip(&second).enumerate() {
        assert!(after.glass.is_some());
        assert_eq!((before.page, before.clip), (after.page, after.clip));
        assert!(after.offset < before.offset);
        let expected = (slot as f32 - position(&browser)) * after.clip.size.width.0;
        assert!((after.offset.0 - expected).abs() < 0.5, "page {slot}");
    }
}

#[gpui::test]
fn pages_slide_in_layers_in_every_style_and_address_bar_place(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for style in ["glass", "classic"] {
        for address in ["sidebar", "toolbar"] {
            let browser = two_pages_of_tiles(cx, true);
            if style == "classic" {
                browser.visual(cx).composite_mac_glass(false);
                browser.visual(cx).set_composites_visual_effects(false);
            }
            let look = SettingsPatch::new().set("interfaceStyle", style);
            browser.patch(cx, look.set("addressBar", address));
            browser.settle_rows(cx);
            swipe(&browser, cx, 0.0, ScrollPhase::Began);
            for _ in 0..4 {
                swipe(&browser, cx, -40.0, ScrollPhase::Changed);
            }
            let layers = slides(&browser, cx);
            assert_eq!(layers.len(), 2, "{style}, address bar in the {address}");
            let glass = layers.iter().all(|layer| layer.glass.is_some());
            assert_eq!(
                glass,
                style == "glass",
                "{style}, address bar in the {address}"
            );
        }
    }
}

#[gpui::test]
fn a_released_swipe_plays_the_pagers_own_curve_and_ends_without_layers(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = two_pages_of_tiles(cx, true);
    swipe(&browser, cx, 0.0, ScrollPhase::Began);
    for _ in 0..6 {
        swipe(&browser, cx, -50.0, ScrollPhase::Changed);
    }
    swipe(&browser, cx, 0.0, ScrollPhase::Ended);
    let id = browser.window.as_str();
    assert!(pager::settling(id));
    assert_eq!(
        slides(&browser, cx).len(),
        2,
        "recorded anew, still in layers"
    );
    let order = browser.state().profile_order.clone();
    let page = pager::layers::layer(id, &order[1], 1, 300.0);
    assert!(matches!(page.motion, LayerMotion::Animating(_)));
    for _ in 0..40 {
        let now = motion_clock::now();
        let drift = page.motion.offset(now) - (1.0 - position(&browser)) * 300.0;
        assert!(drift.abs() < 0.2, "{drift} pt off the pager");
        motion_clock::advance(Duration::from_micros(8_333));
    }
    browser.settle_rows(cx);
    browser.redraw(cx);
    assert!(
        slides(&browser, cx).is_empty(),
        "a page at rest is plain paint"
    );
}

#[gpui::test]
fn a_window_without_layer_motion_still_slides_its_pages(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = two_pages_of_tiles(cx, false);
    swipe(&browser, cx, 0.0, ScrollPhase::Began);
    for _ in 0..4 {
        swipe(&browser, cx, -40.0, ScrollPhase::Changed);
    }
    assert!(slides(&browser, cx).is_empty());
    let before = tiles(&browser, cx);
    swipe(&browser, cx, -40.0, ScrollPhase::Changed);
    assert_ne!(
        tiles(&browser, cx),
        before,
        "the tiles are painted where they are"
    );
}

#[gpui::test]
fn a_settle_played_by_the_compositor_redraws_only_the_dots(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let tick = Duration::from_micros(8_333);
    for layers in [true, false] {
        let browser = two_pages_of_tiles(cx, layers);
        swipe(&browser, cx, 0.0, ScrollPhase::Began);
        for _ in 0..6 {
            swipe(&browser, cx, -50.0, ScrollPhase::Changed);
        }
        swipe(&browser, cx, 0.0, ScrollPhase::Ended);
        browser.redraw(cx);
        let id = browser.window.as_str();
        let counts = |cx: &mut TestAppContext| {
            browser.update(cx, |view, _, cx| view.pane_render_counts(cx)[0])
        };
        let (mut panes, mut dots, mut frames) = (Vec::new(), 0, 0);
        let mut last = counts(cx);
        for _ in 0..16 {
            motion_clock::advance(tick);
            cx.executor().advance_clock(tick);
            cx.simulate_display_frame(browser.handle.into());
            cx.run_until_parked();
            let now = counts(cx);
            if pager::shown_position(id).is_some_and(|at| (at - 1.0).abs() > 0.001) {
                frames += 1;
                panes.push(now.0 - last.0);
                dots += now.1 - last.1;
            }
            last = now;
        }
        assert!(frames >= 8, "{frames} frames of settling");
        if layers {
            let steady = &panes[FRAMES_RECORDING_AFTER_A_SWITCH..];
            assert!(
                steady.iter().all(|&drawn| drawn == 0),
                "sidebar redraws per frame: {panes:?}"
            );
            assert!(dots >= frames - 1, "{dots} dot redraws in {frames} frames");
        } else {
            let drawn = panes.iter().filter(|&&drawn| drawn > 0).count() as u64;
            assert!(drawn >= frames - 1, "sidebar redraws per frame: {panes:?}");
        }
        for _ in 0..40 {
            motion_clock::advance(tick);
            cx.executor().advance_clock(tick);
            cx.simulate_display_frame(browser.handle.into());
            cx.run_until_parked();
        }
        assert!(!pager::active(id), "the slide ends by itself");
        assert_eq!(position(&browser), 1.0);
        assert!(
            slides(&browser, cx).is_empty(),
            "and leaves no layer behind"
        );
    }
}

fn frame(browser: &Browser, cx: &mut TestAppContext) -> u64 {
    let tick = Duration::from_micros(8_333);
    let drawn = |cx: &mut TestAppContext| {
        browser.update(cx, |view, _, cx| view.pane_render_counts(cx)[0].0)
    };
    let before = drawn(cx);
    motion_clock::advance(tick);
    cx.executor().advance_clock(tick);
    cx.simulate_display_frame(browser.handle.into());
    cx.run_until_parked();
    drawn(cx) - before
}

#[gpui::test]
fn a_layer_withdrawn_during_a_settle_gives_the_slide_back_to_the_sidebar(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = two_pages_of_tiles(cx, true);
    swipe(&browser, cx, 0.0, ScrollPhase::Began);
    for _ in 0..6 {
        swipe(&browser, cx, -50.0, ScrollPhase::Changed);
    }
    swipe(&browser, cx, 0.0, ScrollPhase::Ended);
    let id = browser.window.as_str();
    let played: Vec<u64> = (0..5).map(|_| frame(&browser, cx)).collect();
    assert_eq!(played[FRAMES_RECORDING_AFTER_A_SWITCH..], [0, 0, 0]);
    browser.visual(cx).withhold_layer_drawables();
    let resumed: Vec<u64> = (0..8).map(|_| frame(&browser, cx)).collect();
    assert!(pager::settling(id), "the slide outlasts these frames");
    assert!(resumed[3..].iter().all(|&drawn| drawn > 0), "{resumed:?}");
    for _ in 0..40 {
        frame(&browser, cx);
    }
    assert!(!pager::active(id));
    assert!(slides(&browser, cx).is_empty());
}
