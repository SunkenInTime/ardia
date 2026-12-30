use std::sync::Arc;

use gpui::accesskit::{Action as A11yAction, ActionData, Node, NodeId, Role};
use gpui::{
    Bounds, Context, Modifiers, MouseButton, Pixels, Point, Render, TestAppContext,
    VisualTestContext, Window, point, prelude::*,
};
use state::actions::ProfilePatch;
use state::{Action, ProfileId, TabId};
use theme::profile_theme::stop_lightness;
use theme::{RgbaColor, ThemeLook};

use super::media_sessions::{
    at_level, filled, hover, open_volume, playing_in_background, press, set_sidebar_width,
    tab_muted, tab_to, voiced, volumes_sent,
};
use super::support::{Browser, settings_window};
use super::theme_pad_bursts::{hue, live_look, open_settings_pad};
use crate::UiHost;
use crate::media::mini_player::now_ms;
use crate::media::session::FrameReports;
use crate::primitives::a11y::Scale;
use crate::primitives::controls::Slider;
use crate::theme_editor::preset_starting_theme;

pub(super) fn spoken(visual: &mut VisualTestContext, label: &str) -> (NodeId, Node) {
    visual.update(|window, cx| {
        window.activate_a11y_for_tests();
        window.refresh();
        cx.refresh_windows();
    });
    visual.run_until_parked();
    visual
        .update(|window, _| window.a11y_tree_for_tests())
        .expect("an accessibility tree")
        .nodes
        .into_iter()
        .find(|(_, node)| node.role() == Role::Slider && node.label() == Some(label))
        .unwrap_or_else(|| panic!("the slider {label:?} is spoken"))
}

pub(super) fn ask(visual: &mut VisualTestContext, slider: NodeId, data: Option<ActionData>) {
    visual.update(|window, cx| {
        window.perform_a11y_action_with_data_for_tests(slider, A11yAction::SetValue, data, cx);
    });
    visual.run_until_parked();
}

fn set(visual: &mut VisualTestContext, label: &str, value: f64) {
    let (slider, node) = spoken(visual, label);
    assert!(
        node.supports_action(A11yAction::SetValue),
        "{label} offers to be set, which macOS asks before it lets a tool try"
    );
    ask(visual, slider, Some(ActionData::NumericValue(value)));
}

fn value(visual: &mut VisualTestContext, label: &str) -> f64 {
    let (_, node) = spoken(visual, label);
    node.numeric_value().expect("a numeric value")
}

#[gpui::test]
fn a_settings_slider_takes_a_value_within_its_range_and_on_its_steps(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let shared: Arc<dyn UiHost> = browser.host.clone();
    let handle = settings_window(cx, shared);
    handle
        .update(cx, |view, _, cx| {
            view.reveal("appearance.sidebarTextSize", cx)
        })
        .expect("the settings window");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let size = || browser.state().settings.sidebar_text_size;
    let label = "Sidebar text size";
    let steps = f64::from(theme::SidebarTextSize::MAX_POINTS - theme::SidebarTextSize::MIN_POINTS);

    for (asked, pt) in [(1., 20), (0., 11), (7., 20), (-3., 11), (3.4 / steps, 14)] {
        set(&mut visual, label, asked);
        assert_eq!(size().pt(), pt, "asked for {asked}");
    }
    let shown = value(&mut visual, label);
    assert!((shown - 3. / steps).abs() < 1e-6, "on a step: {shown}");

    let (slider, _) = spoken(&mut visual, label);
    ask(
        &mut visual,
        slider,
        Some(ActionData::NumericValue(f64::NAN)),
    );
    ask(&mut visual, slider, None);
    assert_eq!(
        size().pt(),
        14,
        "a request without a number changes nothing"
    );
}

struct Fixed(crate::look::Palette);

impl Render for Fixed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Slider::new("fixed", 0.5, &self.0).keyboard("Fixed", Scale::PERCENT)
    }
}

#[gpui::test]
fn a_slider_that_only_shows_a_value_never_offers_to_be_set(cx: &mut TestAppContext) {
    let state = Browser::open(cx).state();
    let p = crate::look::Look::new(&state, "missing", gpui::WindowAppearance::Light).p;
    let (_, visual) = cx.add_window_view(|_, _| Fixed(p));
    let (_, node) = spoken(visual, "Fixed");
    assert_eq!(node.numeric_value(), Some(0.5));
    assert!(!node.supports_action(A11yAction::SetValue));
}

pub(super) fn theme_pad(cx: &mut TestAppContext) -> (Browser, ProfileId, VisualTestContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let visual = open_settings_pad(&browser, cx);
    (browser, profile, visual)
}

#[gpui::test]
fn the_theme_sliders_take_a_value(cx: &mut TestAppContext) {
    let (browser, profile, mut visual) = theme_pad(cx);
    let look = || live_look(&browser, &profile);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let before = look();

    set(&mut visual, "Intensity", 42.);
    assert!(near(look().intensity, 0.42), "{}", look().intensity);
    set(&mut visual, "Intensity", 900.);
    assert!(near(look().intensity, 1.), "{}", look().intensity);

    set(&mut visual, "Grain", 33.);
    assert!(near(look().grain, 0.35), "the notch: {}", look().grain);

    set(&mut visual, "Color 1", 200.);
    let ThemeLook { stops, .. } = look();
    assert!(near(hue(&look(), 0), 200.), "{}", hue(&look(), 0));
    assert!(
        near(stop_lightness(&stops[0]), stop_lightness(&before.stops[0])),
        "the color keeps its lightness"
    );
}

#[gpui::test]
fn asking_a_theme_slider_for_the_value_it_has_writes_nothing(cx: &mut TestAppContext) {
    let (browser, profile, mut visual) = theme_pad(cx);
    let written = || {
        let state = browser.state();
        state
            .profile(profile.as_str())
            .expect("the profile")
            .theme
            .is_some()
    };
    let shown = value(&mut visual, "Intensity");
    assert!(!written(), "the preset is untouched");
    set(&mut visual, "Intensity", shown);
    assert!(!written(), "asking for the same value keeps the preset");
    set(&mut visual, "Intensity", 10.);
    assert!(written());
}

#[gpui::test]
fn asking_for_the_value_shown_never_tints_a_gray_or_moves_a_fine_grain(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let mut theme = preset_starting_theme(RgbaColor::parse_hex_rgb("#808080").expect("a color"));
    theme.look.grain = 0.0125;
    browser.act(
        cx,
        Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                theme: Some(Some(Arc::new(theme))),
                ..ProfilePatch::default()
            },
        },
    );
    let mut visual = open_settings_pad(&browser, cx);
    let before = live_look(&browser, &profile);
    assert_eq!(before.grain, 0.0125, "between two notches");

    for label in ["Color 1", "Grain", "Intensity"] {
        let shown = value(&mut visual, label);
        set(&mut visual, label, shown);
        assert_eq!(live_look(&browser, &profile), before, "{label} at {shown}");
    }
    set(&mut visual, "Color 1", 360.);
    assert_eq!(live_look(&browser, &profile), before, "360 is 0 degrees");

    set(&mut visual, "Color 1", 120.);
    let turned = hue(&live_look(&browser, &profile), 0);
    assert!((turned - 120.).abs() < 1e-6, "another hue lands: {turned}");
}

#[gpui::test]
fn the_volume_slider_takes_a_value_even_while_its_card_rests(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    browser
        .host
        .set_now_playing(&tab, Some(voiced(0.5)), now_ms());
    browser.redraw(cx);
    let mut visual = browser.visual(cx);

    set(&mut visual, "Volume", 32.4);
    assert_eq!(volumes_sent(&browser, &tab), vec![0.32]);
    set(&mut visual, "Volume", 250.);
    assert_eq!(volumes_sent(&browser, &tab), vec![0.32, 1.0]);
    set(&mut visual, "Volume", 0.);
    assert!(tab_muted(&browser, &tab), "nothing is silence");
    assert_eq!(volumes_sent(&browser, &tab), vec![0.32, 1.0]);
    set(&mut visual, "Volume", 60.);
    assert!(!tab_muted(&browser, &tab), "a level is heard again");
    assert_eq!(volumes_sent(&browser, &tab), vec![0.32, 1.0, 0.6]);
}

fn act(visual: &mut VisualTestContext, label: &str, action: A11yAction) {
    let (slider, _) = spoken(visual, label);
    visual.update(|window, cx| window.perform_a11y_action_for_tests(slider, action, cx));
    visual.run_until_parked();
}

fn drag_to(visual: &mut VisualTestContext, at: Point<Pixels>) {
    visual.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

fn let_go(visual: &mut VisualTestContext, at: Point<Pixels>) {
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

fn volume_held_at(
    cx: &mut TestAppContext,
    level: f32,
) -> (Browser, TabId, VisualTestContext, Bounds<Pixels>) {
    crate::sidebar::motion_clock::step_by_hand();
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    let mut frames = FrameReports::default();
    let main = frames.note("main", Some(voiced(0.5)), true);
    browser.host.set_now_playing(&tab, main, now_ms());
    browser.redraw(cx);
    let rest = browser.drawn(cx, "sidebar-player");
    hover(&browser, cx, rest.center());
    open_volume(&browser, cx);
    let track = browser.drawn(cx, "sidebar-player-volume-track");
    let mut visual = browser.visual(cx);
    let at = at_level(track, level);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    (browser, tab, visual, track)
}

#[gpui::test]
fn silence_asked_for_during_a_volume_drag_is_kept_when_letting_go(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.7);
    assert_eq!(volumes_sent(&browser, &tab), vec![0.7]);
    set(&mut visual, "Volume", 0.);
    assert_eq!(value(&mut visual, "Volume"), 0., "the slider shows silence");
    let_go(&mut visual, at_level(track, 0.7));
    assert!(tab_muted(&browser, &tab));
    assert_eq!(
        volumes_sent(&browser, &tab),
        vec![0.7, 0.5],
        "silence keeps the level from before the drag to come back to"
    );
    browser.redraw(cx);
    assert!(filled(&browser, cx) < 0.02);
    crate::sidebar::motion_clock::run_freely();
}

fn switch_media_frame(browser: &Browser, tab: &TabId) {
    let mut frames = FrameReports::default();
    frames.note("main", Some(voiced(0.63)), true);
    frames.note("iframe", Some(voiced(0.76)), false);
    browser
        .host
        .set_now_playing(tab, frames.note("main", None, true), now_ms());
}

fn unmuted_volume(browser: &Browser, tab: &TabId, cx: &mut TestAppContext) -> f64 {
    assert!(tab_muted(browser, tab));
    browser.act(
        cx,
        Action::SetMuted {
            tab: tab.clone(),
            muted: false,
        },
    );
    value(&mut browser.visual(cx), "Volume")
}

#[gpui::test]
fn silence_during_a_drag_restores_the_last_requested_level(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.63);
    set(&mut visual, "Volume", 20.);
    set(&mut visual, "Volume", 0.);
    let_go(&mut visual, at_level(track, 0.63));
    assert_eq!(unmuted_volume(&browser, &tab, cx), 20.);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn silence_during_a_drag_keeps_the_new_frames_volume(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.63);
    switch_media_frame(&browser, &tab);
    set(&mut visual, "Volume", 0.);
    let_go(&mut visual, at_level(track, 0.63));
    assert_eq!(unmuted_volume(&browser, &tab, cx), 76.);
    assert_eq!(volumes_sent(&browser, &tab), vec![0.63]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn silence_during_a_drag_does_not_restore_a_request_to_a_later_frame(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.63);
    set(&mut visual, "Volume", 20.);
    set(&mut visual, "Volume", 0.);
    switch_media_frame(&browser, &tab);
    let_go(&mut visual, at_level(track, 0.63));
    assert_eq!(unmuted_volume(&browser, &tab, cx), 76.);
    assert_eq!(volumes_sent(&browser, &tab), vec![0.63, 0.2]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_level_asked_for_during_a_silent_volume_drag_is_kept_when_letting_go(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.);
    assert!(tab_muted(&browser, &tab));
    set(&mut visual, "Volume", 60.);
    assert_eq!(value(&mut visual, "Volume"), 60.);
    let_go(&mut visual, at_level(track, 0.));
    assert!(!tab_muted(&browser, &tab), "it is still heard");
    assert_eq!(volumes_sent(&browser, &tab), vec![0.6]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_volume_drag_that_moves_on_after_a_request_follows_the_pointer(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.7);
    set(&mut visual, "Volume", 0.);
    drag_to(&mut visual, at_level(track, 0.3));
    assert!(!tab_muted(&browser, &tab));
    let_go(&mut visual, at_level(track, 0.3));
    assert_eq!(volumes_sent(&browser, &tab), vec![0.7, 0.3]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_sidebar_that_resizes_after_a_request_never_passes_for_a_moved_pointer(
    cx: &mut TestAppContext,
) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.7);
    set(&mut visual, "Volume", 20.);
    set_sidebar_width(&browser, cx, 330.0);
    browser.redraw(cx);
    let resized = browser.drawn(cx, "sidebar-player-volume-track");
    assert_ne!(track.size.width, resized.size.width);
    let_go(&mut browser.visual(cx), at_level(track, 0.7));
    assert_eq!(volumes_sent(&browser, &tab), vec![0.7, 0.2]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_pointer_that_moves_after_a_resize_takes_over_from_a_request(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, _) = volume_held_at(cx, 0.7);
    set(&mut visual, "Volume", 20.);
    set_sidebar_width(&browser, cx, 330.0);
    browser.redraw(cx);
    let resized = browser.drawn(cx, "sidebar-player-volume-track");
    let mut visual = browser.visual(cx);
    drag_to(&mut visual, at_level(resized, 0.7));
    let_go(&mut visual, at_level(resized, 0.7));
    assert_eq!(volumes_sent(&browser, &tab), vec![0.7, 0.2, 0.7]);
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_tab_unmuted_after_silence_was_asked_for_stays_unmuted(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.7);
    set(&mut visual, "Volume", 0.);
    assert!(tab_muted(&browser, &tab));
    browser.act(
        cx,
        Action::SetMuted {
            tab: tab.clone(),
            muted: false,
        },
    );
    let_go(&mut visual, at_level(track, 0.7));
    assert!(!tab_muted(&browser, &tab));
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_key_pressed_after_a_request_replaces_it(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.7);
    set(&mut visual, "Volume", 0.);
    assert!(tab_to(&browser, cx, "sidebar-player-volume"));
    press(&browser, cx, "end");
    press(&browser, cx, "home");
    assert_eq!(volumes_sent(&browser, &tab), vec![0.7, 1.0]);
    let_go(&mut browser.visual(cx), at_level(track, 0.7));
    assert!(tab_muted(&browser, &tab));
    assert_eq!(
        volumes_sent(&browser, &tab),
        vec![0.7, 1.0],
        "the older request never settles over the keys"
    );
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn a_step_from_assistive_technology_is_kept_when_letting_go(cx: &mut TestAppContext) {
    let (browser, tab, mut visual, track) = volume_held_at(cx, 0.);
    act(&mut visual, "Volume", A11yAction::Increment);
    assert!(!tab_muted(&browser, &tab));
    let_go(&mut visual, at_level(track, 0.));
    assert!(!tab_muted(&browser, &tab), "it is still heard");
    crate::sidebar::motion_clock::run_freely();
}

struct HeldColor {
    before: ThemeLook,
    at: Point<Pixels>,
    hue: f64,
}

fn color_held(browser: &Browser, profile: &ProfileId, visual: &mut VisualTestContext) -> HeldColor {
    let before = live_look(browser, profile);
    let pad = visual.debug_bounds("theme-pad").expect("the color pad");
    let on_pad = |x: f32, y: f32| pad.origin + point(pad.size.width * x, pad.size.height * y);
    let dot = &before.stops[0];
    visual.simulate_mouse_down(
        on_pad(dot.x as f32, dot.y as f32),
        MouseButton::Left,
        Modifiers::none(),
    );
    let at = on_pad(0.3, 0.6);
    drag_to(visual, at);
    let hue = value(visual, "Color 1");
    assert!(
        (hue - self::hue(&before, 0)).abs() > 5.,
        "the drag shows another hue: {hue}"
    );
    assert_eq!(live_look(browser, profile), before, "nothing is saved yet");
    HeldColor { before, at, hue }
}

#[gpui::test]
fn a_request_that_changes_nothing_leaves_a_theme_drag_alone(cx: &mut TestAppContext) {
    let (browser, profile, mut visual) = theme_pad(cx);
    let held = color_held(&browser, &profile, &mut visual);

    set(&mut visual, "Color 1", held.hue);
    let intensity = value(&mut visual, "Intensity");
    set(&mut visual, "Intensity", intensity);
    assert_eq!(value(&mut visual, "Grain"), 0.);
    act(&mut visual, "Grain", A11yAction::Decrement);
    assert_eq!(live_look(&browser, &profile), held.before, "still unsaved");
    assert_eq!(value(&mut visual, "Color 1"), held.hue, "still dragging");

    let_go(&mut visual, held.at);
    let saved = hue(&live_look(&browser, &profile), 0);
    assert!((saved - held.hue).abs() < 1e-6, "the drag lands: {saved}");
}

#[gpui::test]
fn a_request_that_changes_something_ends_a_theme_drag(cx: &mut TestAppContext) {
    let (browser, profile, mut visual) = theme_pad(cx);
    let held = color_held(&browser, &profile, &mut visual);
    set(&mut visual, "Intensity", 20.);
    let_go(&mut visual, held.at);
    let after = live_look(&browser, &profile);
    assert!((after.intensity - 0.2).abs() < 1e-9);
    assert_eq!(after.stops, held.before.stops, "the drag is taken back");

    let held = color_held(&browser, &profile, &mut visual);
    let saved = hue(&held.before, 0);
    set(&mut visual, "Color 1", saved);
    assert!((value(&mut visual, "Color 1") - saved).abs() < 1e-6);
    let_go(&mut visual, held.at);
    assert_eq!(
        live_look(&browser, &profile),
        held.before,
        "asking for the saved color takes the drag back"
    );
}
