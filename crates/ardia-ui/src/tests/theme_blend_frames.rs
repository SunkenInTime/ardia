use std::sync::Arc;
use std::time::Duration;

use ardia_state::ProfileId;
use ardia_state::model::TabLayout;
use gpui::{Modifiers, TestAppContext};

use super::ambient_frames::step;
use super::profile_swipe_backdrop::{Shown, gradient_theme, shown, theme_profile};
use super::support::{Browser, FRAME, MacGlass, SteppedClock, swipe_event};
use crate::sidebar::{motion_clock, pager};
use crate::window::backdrop::blend_looks;

const TICK: Duration = Duration::from_millis(2);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Backdrop {
    Native,
    Painted,
}

struct Turn {
    browser: Browser,
    work: ProfileId,
    order: Vec<ProfileId>,
    backdrop: Backdrop,
}

fn open(backdrop: Backdrop, cx: &mut TestAppContext) -> Turn {
    let browser = Browser::open(cx);
    let home = browser.profile();
    browser.create_profile(cx, "Work", Some(ardia_theme::ProfileColor::Green));
    let order = browser.state().profile_order.to_vec();
    let work = order
        .iter()
        .find(|profile| **profile != home)
        .cloned()
        .expect("the work profile");
    for (profile, first, second) in [
        (&home, [0.15, 0.35, 0.95], [0.30, 0.80, 0.95]),
        (&work, [0.95, 0.45, 0.10], [0.90, 0.15, 0.40]),
    ] {
        theme_profile(
            &browser,
            cx,
            profile,
            gradient_theme(first, second, "light"),
        );
    }
    browser.new_tab(cx, "https://home.test/");
    browser.switch_profile(cx, &work);
    browser.new_tab(cx, "https://work.test/");
    browser.switch_profile(cx, &home);
    let mut visual = browser.visual(cx);
    match backdrop {
        Backdrop::Native => visual.composite_mac_glass(true),
        Backdrop::Painted => {
            visual.set_composites_liquid_glass(false);
            visual.set_composites_visual_effects(false);
        }
    }
    browser.redraw(cx);
    for _ in 0..60 {
        step(&browser, cx, FRAME);
    }
    Turn {
        browser,
        work,
        order,
        backdrop,
    }
}

fn root_renders(browser: &Browser, cx: &mut TestAppContext) -> u64 {
    browser.view(cx, |view| view.root_renders())
}

fn backdrop_renders(browser: &Browser, cx: &mut TestAppContext) -> u64 {
    browser.update(cx, |view, _, cx| view.painted_backdrop_renders(cx))
}

fn raster(browser: &Browser, cx: &mut TestAppContext) -> Option<Arc<gpui::RenderImage>> {
    browser.view(cx, |view| view.backdrop().fallback_image().cloned())
}

fn expected_raster(browser: &Browser, cx: &mut TestAppContext) -> Arc<gpui::RenderImage> {
    browser.update(cx, |view, window, _| {
        let size = window.viewport_size();
        view.backdrop()
            .fallback_backdrop(window)
            .expect("a painted backdrop")
            .image([f32::from(size.width), f32::from(size.height)])
    })
}

fn fraction(turn: &Turn) -> Option<f32> {
    pager::pager_position(turn.browser.window.as_str(), motion_clock::now())
        .and_then(|position| pager::tint_between(&turn.order, position))
        .map(|(lower, _, fraction)| {
            if lower == turn.work && fraction == 0.0 {
                1.0
            } else {
                fraction
            }
        })
}

fn blend(turn: &Turn, from: &Shown, to: &Shown, at: f32, cx: &mut TestAppContext) -> Shown {
    let (viewport, color_managed) = turn.browser.update(cx, |_, window, _| {
        let size = window.viewport_size();
        (
            [f32::from(size.width), f32::from(size.height)],
            window.composites_visual_effects(),
        )
    });
    blend_looks(
        (&from.0, &from.1),
        (&to.0, &to.1),
        at,
        viewport,
        color_managed,
    )
}

fn looks(turn: &Turn, cx: &mut TestAppContext) -> (Shown, Shown) {
    let from = shown(&turn.browser, cx);
    let home = turn.browser.profile();
    turn.browser.switch_profile(cx, &turn.work);
    for _ in 0..60 {
        step(&turn.browser, cx, FRAME);
    }
    let to = shown(&turn.browser, cx);
    turn.browser.switch_profile(cx, &home);
    for _ in 0..60 {
        step(&turn.browser, cx, FRAME);
    }
    assert_ne!(from, to, "the two profiles look different");
    assert_eq!(shown(&turn.browser, cx), from, "0% is the first profile");
    (from, to)
}

fn settle(turn: &Turn, from: &Shown, to: &Shown, cx: &mut TestAppContext) -> (Vec<f32>, Vec<u64>) {
    let browser = &turn.browser;
    let mut seen = Vec::new();
    let mut roots = Vec::new();
    let mut pictures = 0;
    while pager::settling(browser.window.as_str()) {
        assert!(seen.len() < 400, "the slide ends");
        let rendered = root_renders(browser, cx);
        let painted = backdrop_renders(browser, cx);
        let before = (shown(browser, cx), raster(browser, cx));
        step(browser, cx, TICK);
        let Some(at) = fraction(turn).filter(|_| pager::settling(browser.window.as_str())) else {
            break;
        };
        roots.push(root_renders(browser, cx) - rendered);
        let drawn = shown(browser, cx);
        assert_eq!(
            drawn,
            blend(turn, from, to, at, cx),
            "{:?}: the backdrop shows the blend at {at}",
            turn.backdrop
        );
        let image = raster(browser, cx);
        if turn.backdrop == Backdrop::Painted {
            let (last, Some(before)) = &before else {
                panic!("the painted backdrop had a picture");
            };
            let image = image.expect("the painted backdrop has a picture");
            let blend_moved = *last != drawn;
            assert_eq!(
                !Arc::ptr_eq(before, &image),
                blend_moved,
                "the picture is replaced exactly when the blend moves, at {at}"
            );
            assert!(
                !blend_moved || backdrop_renders(browser, cx) > painted,
                "a new blend is painted at {at}"
            );
            assert_eq!(
                image.as_bytes(0),
                expected_raster(browser, cx).as_bytes(0),
                "the picture holds the blend at {at}"
            );
            pictures += usize::from(blend_moved);
        } else {
            assert!(image.is_none());
        }
        seen.push(at);
    }
    assert!(
        turn.backdrop == Backdrop::Native || pictures > 20,
        "the painted backdrop follows the slide: {pictures} pictures"
    );
    (seen, roots)
}

fn assert_a_switch_blends_beside_the_window(backdrop: Backdrop, cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let turn = open(backdrop, cx);
    let (from, to) = looks(&turn, cx);
    turn.browser.switch_profile(cx, &turn.work);
    assert!(pager::settling(turn.browser.window.as_str()));
    let (seen, roots) = settle(&turn, &from, &to, cx);
    assert!(
        seen.iter().any(|at| *at < 0.1)
            && seen.iter().any(|at| (at - 0.5).abs() < 0.05)
            && seen.iter().any(|at| *at > 0.95),
        "{backdrop:?}: the slide is sampled from end to end: {seen:?}"
    );
    assert_eq!(
        roots.iter().sum::<u64>(),
        0,
        "{backdrop:?}: no settle frame renders the browser window: {roots:?}"
    );
    for _ in 0..3 {
        step(&turn.browser, cx, FRAME);
    }
    assert_eq!(
        shown(&turn.browser, cx),
        to,
        "{backdrop:?}: 100% is the second profile"
    );
}

#[gpui::test]
fn a_profile_switch_blends_the_native_backdrop_beside_the_window(cx: &mut TestAppContext) {
    assert_a_switch_blends_beside_the_window(Backdrop::Native, cx);
}

#[gpui::test]
fn a_profile_switch_blends_the_painted_backdrop_beside_the_window(cx: &mut TestAppContext) {
    assert_a_switch_blends_beside_the_window(Backdrop::Painted, cx);
}

fn assert_a_spring_back_blends_beside_the_window(
    layout: TabLayout,
    surface: &'static str,
    cx: &mut TestAppContext,
) {
    for backdrop in [Backdrop::Native, Backdrop::Painted] {
        let _clock = SteppedClock::start();
        let turn = open(backdrop, cx);
        turn.browser.set_tab_layout(cx, layout);
        for _ in 0..60 {
            step(&turn.browser, cx, FRAME);
        }
        let (from, to) = looks(&turn, cx);
        let browser = &turn.browser;
        let at = browser.drawn(cx, surface).center();
        let travel = f32::from(browser.drawn(cx, surface).size.width) / 10.0;
        let mut visual = browser.visual(cx);
        visual.simulate_mouse_move(at, None, Modifiers::none());
        visual.simulate_event(swipe_event(at, 0.0, gpui::ScrollPhase::Began));
        for _ in 0..6 {
            motion_clock::advance(Duration::from_millis(200));
            visual.simulate_event(swipe_event(at, -travel, gpui::ScrollPhase::Changed));
        }
        motion_clock::advance(Duration::from_millis(200));
        visual.simulate_event(swipe_event(at, 0.0, gpui::ScrollPhase::Ended));
        visual.run_until_parked();
        assert_ne!(browser.profile(), turn.work, "the swipe springs back");
        let (seen, roots) = settle(&turn, &from, &to, cx);
        assert!(
            seen.first().is_some_and(|at| *at > 0.1),
            "{backdrop:?}: the spring starts part way: {seen:?}"
        );
        assert_eq!(roots.iter().sum::<u64>(), 0, "{backdrop:?}: {roots:?}");
        for _ in 0..3 {
            step(browser, cx, FRAME);
        }
        assert_eq!(shown(browser, cx), from, "{backdrop:?}");
        browser.remove_window(cx);
    }
}

#[gpui::test]
fn a_sidebar_swipe_springing_back_blends_beside_the_window(cx: &mut TestAppContext) {
    assert_a_spring_back_blends_beside_the_window(TabLayout::Sidebar, "sidebar", cx);
}

#[gpui::test]
fn a_top_strip_swipe_springing_back_blends_beside_the_window(cx: &mut TestAppContext) {
    assert_a_spring_back_blends_beside_the_window(TabLayout::Top, "tab-strip", cx);
}

#[gpui::test]
fn a_floating_sidebar_painting_the_blend_keeps_the_window_drawing(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let turn = open(Backdrop::Painted, cx);
    let (from, to) = looks(&turn, cx);
    turn.browser.toggle_sidebar(cx);
    turn.browser.update(cx, |view, _, _| view.snap_dock(0.0));
    turn.browser.redraw(cx);
    super::sidebar_peek_holds::peek_out(&turn.browser, cx);
    for _ in 0..60 {
        step(&turn.browser, cx, FRAME);
    }
    assert!(
        turn.browser.bounds(cx, "peek-sidebar").is_some(),
        "the sidebar floats"
    );
    turn.browser.switch_profile(cx, &turn.work);
    assert!(pager::settling(turn.browser.window.as_str()));
    let (seen, roots) = settle(&turn, &from, &to, cx);
    assert!(seen.len() > 20, "the slide is sampled: {seen:?}");
    assert!(
        roots.iter().all(|renders| *renders > 0),
        "the floating sidebar paints every blend: {roots:?}"
    );
}
