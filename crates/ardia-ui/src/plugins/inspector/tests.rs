use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Entity, IntoElement, Modifiers, Pixels, TestAppContext,
    VisualTestContext, div,
};

use super::model::{
    AppReport, InspectorAction, InspectorSource, PluginReport, ProcessRow, Stream, TailLine,
    ViewTimingRow, install_source,
};
use super::view::PluginInspectorView;
use crate::chrome_slots::{self, Composition, Contribution, SlotContext, SlotHandle, SlotId};

#[derive(Default)]
struct Fake {
    actions: RefCell<Vec<InspectorAction>>,
    paused: RefCell<bool>,
}

impl InspectorSource for Fake {
    fn report(&self, _cx: &App) -> AppReport {
        AppReport {
            safe_mode: self
                .paused
                .borrow()
                .then(|| "Every plugin is paused.".to_owned()),
            plugins: vec![PluginReport {
                id: "a".into(),
                owner: "plugin:a".into(),
                name: "Alpha".into(),
                version: "1.0.0".into(),
                running: true,
                runtime: 7,
                processes: vec![ProcessRow {
                    id: 4,
                    pid: 4242,
                    argv: vec!["opencode".into(), "run".into()],
                    cpu_percent: Some(12.5),
                    rss_bytes: Some(32 * 1024 * 1024),
                    tail: vec![
                        TailLine {
                            stream: Stream::Stdout,
                            text: "ready".into(),
                        },
                        TailLine {
                            stream: Stream::Stderr,
                            text: "warned".into(),
                        },
                    ],
                }],
                console: vec![ardia_shell::ConsoleLine {
                    at_ms: 1,
                    level: ardia_shell::ConsoleLevel::Warn,
                    message: "careful".into(),
                }],
                views: vec![ViewTimingRow {
                    view: "src/panel.tsx".into(),
                    renders: 3,
                    last_ms: 0.4,
                    average_ms: 0.5,
                    peak_ms: 0.9,
                }],
                last_reload_ms: Some(12.0),
                ..PluginReport::default()
            }],
        }
    }

    fn request_safe_mode(&self, on: bool, cx: &mut App) {
        let action = if on {
            InspectorAction::EnterSafeMode
        } else {
            InspectorAction::ExitSafeMode
        };
        self.act(action, cx);
    }

    fn act(&self, action: InspectorAction, _cx: &mut App) {
        if action == InspectorAction::ExitSafeMode {
            *self.paused.borrow_mut() = false;
        }
        self.actions.borrow_mut().push(action);
    }
}

fn badge(_: &SlotContext<'_>, inner: Option<AnyElement>) -> AnyElement {
    inner.unwrap_or_else(|| div().into_any_element())
}

fn open(
    cx: &mut TestAppContext,
) -> (
    Rc<Fake>,
    Entity<PluginInspectorView>,
    VisualTestContext,
    SlotHandle,
) {
    let fake = Rc::new(Fake::default());
    let handle = cx.update(|cx| {
        install_source(fake.clone(), cx);
        chrome_slots::register(
            Contribution::new(
                "plugin:a",
                SlotId::ContentOverlay,
                Composition::Append,
                badge,
            ),
            cx,
        )
    });
    let (view, visual) = cx.add_window_view(|window, cx| {
        PluginInspectorView::new(crate::mock::MockUiHost::fresh(), window, cx)
    });
    let visual = visual.clone();
    visual.run_until_parked();
    (fake, view, visual, handle)
}

fn bounds(visual: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    visual.debug_bounds(selector).expect(selector)
}

fn click(visual: &mut VisualTestContext, selector: &str) {
    let at = bounds(visual, selector).center();
    visual.simulate_click(at, Modifiers::none());
    visual.run_until_parked();
}

#[gpui::test]
fn the_inspector_lists_processes_slots_console_and_timings_per_plugin(cx: &mut TestAppContext) {
    let (_fake, view, mut visual, handle) = open(cx);
    let id = handle.id();
    view.read_with(&visual, |view, _| {
        let section = view.snapshot().plugin("a").expect("the plugin is listed");
        assert_eq!(section.report.processes[0].pid, 4242);
        assert_eq!(section.slots.len(), 1);
        assert_eq!(section.slots[0].contribution, id);
        assert_eq!(section.slots[0].place.as_ref(), "content.overlay");
    });
    bounds(&mut visual, "inspector-kill:a:7:4");
    bounds(&mut visual, &format!("inspector-slot:{id}"));
    bounds(&mut visual, "inspector-reload:a");
    cx.update(|cx| assert!(handle.dispose(cx)));
}

#[gpui::test]
fn muting_one_slot_hides_only_that_contribution_and_unmuting_brings_it_back(
    cx: &mut TestAppContext,
) {
    let (_fake, view, mut visual, handle) = open(cx);
    let id = handle.id();
    assert!(cx.read(|_| chrome_slots::contributed(SlotId::ContentOverlay)));
    click(&mut visual, &format!("inspector-mute:{id}"));
    assert!(cx.read(|cx| chrome_slots::contribution_muted(id, cx)));
    assert!(!cx.read(|_| chrome_slots::contributed(SlotId::ContentOverlay)));
    view.read_with(&visual, |view, _| {
        assert!(view.snapshot().plugin("a").unwrap().slots[0].muted);
    });
    click(&mut visual, &format!("inspector-mute:{id}"));
    assert!(!cx.read(|cx| chrome_slots::contribution_muted(id, cx)));
    assert!(cx.read(|_| chrome_slots::contributed(SlotId::ContentOverlay)));
    cx.update(|cx| assert!(handle.dispose(cx)));
    assert!(!cx.read(|cx| chrome_slots::contribution_muted(id, cx)));
}

#[gpui::test]
fn hovering_a_slot_row_highlights_its_live_chrome_and_leaving_clears_it(cx: &mut TestAppContext) {
    let (_fake, _view, mut visual, handle) = open(cx);
    let id = handle.id();
    let row = bounds(&mut visual, &format!("inspector-slot:{id}"));
    visual.simulate_mouse_move(row.center(), None, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(cx.read(|_| chrome_slots::highlighted()), Some(id));
    let away = gpui::point(row.center().x, row.bottom() + gpui::px(200.0));
    visual.simulate_mouse_move(away, None, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(cx.read(|_| chrome_slots::highlighted()), None);
    cx.update(|cx| assert!(handle.dispose(cx)));
}

#[gpui::test]
fn reload_kill_and_disable_reach_the_plugin_manager(cx: &mut TestAppContext) {
    let (fake, _view, mut visual, handle) = open(cx);
    click(&mut visual, "inspector-reload:a");
    click(&mut visual, "inspector-kill:a:7:4");
    click(&mut visual, "inspector-disable:a");
    assert_eq!(
        *fake.actions.borrow(),
        vec![
            InspectorAction::Reload("a".into()),
            InspectorAction::Kill {
                plugin: "a".into(),
                runtime: 7,
                process: 4,
            },
            InspectorAction::Disable("a".into()),
        ]
    );
    cx.update(|cx| assert!(handle.dispose(cx)));
}

#[gpui::test]
fn safe_mode_from_the_inspector_latches_chrome_and_the_banner_offers_a_way_out(
    cx: &mut TestAppContext,
) {
    let (fake, view, mut visual, handle) = open(cx);
    click(&mut visual, "inspector-enter-safe-mode");
    assert!(cx.read(chrome_slots::is_latched));
    assert!(!cx.read(|_| chrome_slots::contributed(SlotId::ContentOverlay)));
    *fake.paused.borrow_mut() = true;
    view.update(&mut visual, |view, cx| view.refresh(cx));
    visual.run_until_parked();
    bounds(&mut visual, "inspector-safe-mode-banner");
    click(&mut visual, "inspector-exit-safe-mode");
    assert!(!cx.read(chrome_slots::is_latched));
    assert!(cx.read(|_| chrome_slots::contributed(SlotId::ContentOverlay)));
    assert_eq!(
        *fake.actions.borrow(),
        Vec::<InspectorAction>::new(),
        "the chrome latch hands Safe Mode to the manager through its own observer"
    );
    cx.update(|cx| assert!(handle.dispose(cx)));
}

#[gpui::test]
fn the_inspector_window_closes_without_leaving_a_highlight_behind(cx: &mut TestAppContext) {
    let handle = cx.update(|cx| {
        install_source(Rc::new(Fake::default()), cx);
        chrome_slots::register(
            Contribution::new(
                "plugin:a",
                SlotId::ContentOverlay,
                Composition::Append,
                badge,
            ),
            cx,
        )
    });
    let id = handle.id();
    let window = cx.add_window(|window, cx| {
        PluginInspectorView::new(crate::mock::MockUiHost::fresh(), window, cx)
    });
    window
        .update(cx, |view, _, cx| view.hover(Some(id), cx))
        .expect("the inspector is open");
    assert_eq!(cx.read(|_| chrome_slots::highlighted()), Some(id));
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("the inspector is open");
    cx.run_until_parked();
    assert_eq!(cx.read(|_| chrome_slots::highlighted()), None);
    cx.update(|cx| assert!(handle.dispose(cx)));
}

const INTERFACE_SCALES: [f32; 3] = [0.8, 1.0, 1.5];

fn lights_bottom() -> Pixels {
    use crate::primitives::theme_bridge::{TRAFFIC_LIGHT_BUTTON, traffic_light_origin};
    traffic_light_origin(ardia_theme::layout::lights::SETTINGS_CENTER).y
        + gpui::px(TRAFFIC_LIGHT_BUTTON)
}

fn title_layout(cx: &mut TestAppContext, scale: f32) -> (Bounds<Pixels>, Bounds<Pixels>, Pixels) {
    crate::window::caption_buttons::draw_as(Some(ardia_state::shortcuts::Platform::Mac));
    crate::scale::set(scale);
    let (_fake, _view, mut visual, handle) = open(cx);
    let title = bounds(&mut visual, "inspector-title");
    let body = bounds(&mut visual, "plugin-inspector");
    let lights = lights_bottom();
    cx.update(|cx| assert!(handle.dispose(cx)));
    crate::scale::set(1.0);
    crate::window::caption_buttons::draw_as(None);
    (title, body, lights)
}

#[gpui::test]
fn the_title_and_the_scrolling_body_start_below_the_traffic_lights(cx: &mut TestAppContext) {
    for scale in INTERFACE_SCALES {
        let (title, body, lights) = title_layout(cx, scale);
        assert!(
            title.top() >= lights,
            "at {scale}x the title starts at {:?}, lights end at {lights:?}",
            title.top()
        );
        assert!(
            body.top() >= lights,
            "at {scale}x the scrolling body starts at {:?}, lights end at {lights:?}",
            body.top()
        );
    }
}

#[gpui::test]
fn the_title_keeps_the_scaled_content_margin(cx: &mut TestAppContext) {
    use crate::primitives::tokens::space;

    for scale in INTERFACE_SCALES {
        let (title, body, _) = title_layout(cx, scale);
        let margin = gpui::px(space::XL * scale);
        assert!(
            (title.left() - margin).abs() <= gpui::px(0.5),
            "at {scale}x the title starts at {:?}, the margin is {margin:?}",
            title.left()
        );
        assert!(title.top() >= body.top(), "{scale}x");
    }
}

#[gpui::test]
fn the_traffic_lights_follow_an_interface_scale_change_in_the_open_window(cx: &mut TestAppContext) {
    use crate::primitives::theme_bridge::traffic_light_origin;
    use ardia_theme::layout::lights::SETTINGS_CENTER;

    crate::window::caption_buttons::draw_as(Some(ardia_state::shortcuts::Platform::Mac));
    crate::scale::set(1.0);
    let (_fake, view, mut visual, handle) = open(cx);
    let at_one = traffic_light_origin(SETTINGS_CENTER);
    assert_eq!(visual.read(|cx| view.read(cx).lights()), Some(at_one));

    crate::scale::set(1.5);
    let at_one_and_a_half = traffic_light_origin(SETTINGS_CENTER);
    let lights = lights_bottom();
    visual.update(|window, _| window.refresh());
    visual.run_until_parked();
    let placed = visual.read(|cx| view.read(cx).lights());
    let body = bounds(&mut visual, "plugin-inspector");
    crate::scale::set(1.0);
    cx.update(|cx| assert!(handle.dispose(cx)));
    crate::window::caption_buttons::draw_as(None);

    assert_ne!(at_one, at_one_and_a_half);
    assert_eq!(placed, Some(at_one_and_a_half));
    assert!(
        body.top() >= lights,
        "body at {:?}, lights end at {lights:?}",
        body.top()
    );
}

const CLIENT: gpui::Decorations = gpui::Decorations::Client {
    tiling: gpui::Tiling {
        top: false,
        left: false,
        right: false,
        bottom: false,
    },
};

fn desktop_titles(cx: &mut TestAppContext, titled: bool) {
    use ardia_state::settings::WindowButtons;
    let style = if titled {
        WindowButtons::Hidden
    } else {
        WindowButtons::Native
    };
    cx.update(|cx| crate::window::client_frame::sync_style(style, cx));
}

fn strip_on(
    cx: &mut TestAppContext,
    platform: ardia_state::shortcuts::Platform,
    decorations: gpui::Decorations,
    titled: bool,
) -> (Option<Bounds<Pixels>>, Bounds<Pixels>) {
    crate::window::caption_buttons::draw_as(Some(platform));
    desktop_titles(cx, titled);
    let (_fake, _view, mut visual, handle) = open(cx);
    cx.simulate_window_decorations_change(
        visual.update(|window, _| window.window_handle()),
        decorations,
    );
    visual.update(|window, _| window.refresh());
    visual.run_until_parked();
    let strip = visual.debug_bounds("window-drag-strip");
    let title = bounds(&mut visual, "inspector-title");
    cx.update(|cx| assert!(handle.dispose(cx)));
    desktop_titles(cx, false);
    crate::window::caption_buttons::draw_as(None);
    (strip, title)
}

#[gpui::test]
fn under_a_linux_title_bar_from_the_desktop_no_drag_strip_sits_above_the_title(
    cx: &mut TestAppContext,
) {
    use crate::primitives::tokens::space;

    let (strip, title) = strip_on(
        cx,
        ardia_state::shortcuts::Platform::Linux,
        gpui::Decorations::Server,
        true,
    );
    assert_eq!(strip, None);
    assert!(
        title.top() < gpui::px(crate::primitives::sheets::WINDOW_DRAG_HEIGHT),
        "the title starts at {:?}, below an empty band",
        title.top()
    );
    assert!(
        title.top() >= gpui::px(space::XL),
        "the title starts at {:?}, closer to the title bar than the content margin",
        title.top()
    );
}

#[gpui::test]
fn a_window_without_a_title_bar_of_its_own_keeps_the_drag_strip(cx: &mut TestAppContext) {
    use ardia_state::shortcuts::Platform;

    for (platform, decorations, titled) in [
        (Platform::Linux, CLIENT, false),
        (Platform::Linux, gpui::Decorations::Server, false),
        (Platform::Windows, gpui::Decorations::Server, true),
        (Platform::Mac, gpui::Decorations::Server, true),
    ] {
        let (strip, title) = strip_on(cx, platform, decorations, titled);
        let case = format!("{platform:?} {decorations:?} titled by the desktop: {titled}");
        let strip = strip.unwrap_or_else(|| panic!("{case}: no strip"));
        assert!(title.top() >= strip.bottom(), "{case}");
    }
}

#[gpui::test]
fn the_drag_strip_follows_a_decorations_change_in_the_open_window(cx: &mut TestAppContext) {
    crate::window::caption_buttons::draw_as(Some(ardia_state::shortcuts::Platform::Linux));
    desktop_titles(cx, true);
    let (_fake, _view, mut visual, handle) = open(cx);
    let window = visual.update(|window, _| window.window_handle());
    let mut strip_after = |cx: &mut TestAppContext, decorations| {
        cx.simulate_window_decorations_change(window, decorations);
        visual.update(|window, _| window.refresh());
        visual.run_until_parked();
        visual.debug_bounds("window-drag-strip").is_some()
    };
    let shown = [
        strip_after(cx, CLIENT),
        strip_after(cx, gpui::Decorations::Server),
        strip_after(cx, CLIENT),
    ];
    cx.update(|cx| assert!(handle.dispose(cx)));
    desktop_titles(cx, false);
    crate::window::caption_buttons::draw_as(None);
    assert_eq!(shown, [true, false, true]);
}
