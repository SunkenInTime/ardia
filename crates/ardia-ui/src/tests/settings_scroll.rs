use std::sync::Arc;

use ardia_state::windows::WindowKind;
use gpui::{Modifiers, Pixels, TestAppContext, VisualTestContext, WindowHandle, point, px};

use super::support::{SteppedClock, settings_window};
use crate::UiHost;
use crate::host::PluginDetail;
use crate::mock::MockUiHost;
use crate::settings::SettingsWindowView;
use crate::settings::rows::Pane;

const FRAMES: u64 = 6;
const STEP: Pixels = px(-9.);
const PLUGINS: usize = 24;
const MOST_WHEELS: usize = 200;
const BESIDE_ROWS: f32 = 0.01;
const OVER_ROWS: f32 = 0.5;

fn open(cx: &mut TestAppContext, pane: Pane, layers: bool) -> WindowHandle<SettingsWindowView> {
    open_on(cx, MockUiHost::fresh(), pane, layers)
}

fn open_on(
    cx: &mut TestAppContext,
    host: Arc<MockUiHost>,
    pane: Pane,
    layers: bool,
) -> WindowHandle<SettingsWindowView> {
    host.open_window(WindowKind::Main, Some("https://example.com"))
        .expect("main");
    host.set_plugin_details(
        (0..PLUGINS)
            .map(|ix| PluginDetail {
                name: format!("plugin-{ix}"),
                title: format!("Plugin {ix}"),
                loads: true,
                active: true,
                ..PluginDetail::default()
            })
            .collect(),
    );
    let shared: Arc<dyn UiHost> = host;
    let handle = settings_window(cx, shared);
    handle
        .update(cx, |view, window, cx| {
            window.set_scroll_layers(layers);
            view.go_to(pane, cx);
        })
        .expect("open");
    cx.run_until_parked();
    handle
}

fn visual(cx: &TestAppContext, handle: WindowHandle<SettingsWindowView>) -> VisualTestContext {
    VisualTestContext::from_window(handle.into(), cx)
}

fn wheel(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>, across: f32) {
    let pane = handle
        .read_with(cx, |view, _| view.scroll.bounds())
        .expect("open");
    let mut visual = visual(cx, handle);
    visual.simulate_event(gpui::ScrollEvent {
        position: point(pane.left() + pane.size.width * across, pane.center().y),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), STEP)),
        ..gpui::ScrollEvent::default()
    });
    visual.run_until_parked();
}

fn drawn(cx: &TestAppContext, handle: WindowHandle<SettingsWindowView>) -> Vec<String> {
    visual(cx, handle).update(|window, _| window.painted_primitives())
}

fn offset(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>) -> Pixels {
    handle
        .read_with(cx, |view, _| view.scroll.offset().y)
        .expect("open")
}

fn drawn_whole() -> impl Iterator<Item = Pane> {
    Pane::ALL
        .into_iter()
        .filter(|pane| *pane != Pane::Shortcuts)
}

#[gpui::test]
fn a_wheel_moves_a_pane_without_building_its_rows_again(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for pane in drawn_whole() {
        let settings = open(cx, pane, true);
        for _ in 0..FRAMES {
            wheel(cx, settings, BESIDE_ROWS);
        }
        let from = offset(cx, settings);
        visual(cx, settings).update(|window, _| window.reset_layout_stats());
        for _ in 0..FRAMES {
            wheel(cx, settings, BESIDE_ROWS);
        }
        assert_eq!(
            offset(cx, settings) - from,
            STEP * FRAMES as f32,
            "{pane:?} is long enough to scroll"
        );
        let stats = visual(cx, settings).update(|window, _| window.layout_stats());
        assert!(stats.layer_frames_composited >= FRAMES, "{pane:?}");
        assert_eq!(
            (stats.layer_frames_repainted, stats.views_built),
            (0, stats.layer_frames_composited),
            "{pane:?}: a wheel moves the drawn rows and builds only the scroller"
        );
    }
}

fn scrolled(cx: &mut TestAppContext, pane: Pane, layers: bool) -> Vec<Vec<String>> {
    let settings = open(cx, pane, layers);
    (0..FRAMES)
        .map(|_| {
            wheel(cx, settings, OVER_ROWS);
            drawn(cx, settings)
        })
        .collect()
}

#[gpui::test]
fn a_scrolled_pane_draws_as_it_does_without_layers(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for pane in Pane::ALL {
        let layered = scrolled(cx, pane, true);
        let plain = scrolled(cx, pane, false);
        for (step, (layered, plain)) in layered.iter().zip(&plain).enumerate() {
            assert_eq!(layered, plain, "{pane:?} step {step}");
        }
    }
}

fn clicked_after_scrolling(cx: &mut TestAppContext, layers: bool) -> Vec<String> {
    let settings = open(cx, Pane::Advanced, layers);
    let mut visual = visual(cx, settings);
    let height = visual.update(|window, _| window.viewport_size().height);
    let at = (0..MOST_WHEELS)
        .find_map(|_| {
            wheel(cx, settings, OVER_ROWS);
            visual
                .debug_bounds("toggle:busyTabWarnings")
                .map(|bounds| bounds.center())
                .filter(|at| at.y > height * 0.25 && at.y < height * 0.75)
        })
        .expect("the switch comes into view");
    visual.simulate_click(at, Modifiers::none());
    visual.run_until_parked();
    let on = settings
        .read_with(cx, |view, _| view.state.settings.busy_tab_warnings)
        .expect("open");
    assert!(!on, "the click turned the switch off");
    drawn(cx, settings)
}

#[gpui::test]
fn a_switch_answers_a_click_after_scrolling_as_without_layers(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let layered = clicked_after_scrolling(cx, true);
    let plain = clicked_after_scrolling(cx, false);
    assert_eq!(layered, plain);
}

#[gpui::test]
fn a_pane_shows_what_the_host_says_when_its_window_draws_again(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let host = MockUiHost::fresh();
    let settings = open_on(cx, host.clone(), Pane::Advanced, true);
    for _ in 0..FRAMES {
        wheel(cx, settings, BESIDE_ROWS);
    }
    let stats = visual(cx, settings).update(|window, _| window.layout_stats());
    assert!(stats.layer_frames_composited > 0, "the rows are on a layer");
    let view = settings.entity(cx).expect("open").entity_id();
    let length = |cx: &mut TestAppContext| {
        settings
            .read_with(cx, |view, _| view.scroll.max_offset().y)
            .expect("open")
    };
    let before = length(cx);
    host.stage(|staged| staged.program_control_note = Some("Waiting for a program. ".repeat(40)));
    cx.update(|cx| cx.notify(view));
    cx.run_until_parked();
    assert!(length(cx) > before, "the row grew for its longer note");
}
