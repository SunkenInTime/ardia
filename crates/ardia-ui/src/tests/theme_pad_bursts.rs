use std::sync::Arc;

use ardia_state::actions::ProfilePatch;
use ardia_state::{Action, ProfileId};
use ardia_theme::profile_theme::{pad_position, stop_lightness};
use ardia_theme::{ProfileColor, RgbaColor, ThemeColor, ThemeLook};
use gpui::accesskit::{Action as A11yAction, NodeId, Role};
use gpui::{
    Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};

use super::support::{Browser, settings_window};
use crate::UiHost;
use crate::theme_editor::preset_starting_theme;

pub(super) fn open_settings_pad(browser: &Browser, cx: &mut TestAppContext) -> VisualTestContext {
    let shared: Arc<dyn UiHost> = browser.host.clone();
    let handle = settings_window(cx, shared);
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, _| window.activate_window());
    let pane = visual
        .debug_bounds("settings-pane:Profiles")
        .expect("the Profiles pane is listed");
    visual.simulate_click(pane.center(), Modifiers::none());
    visual.run_until_parked();
    let content = visual
        .debug_bounds("settings-card")
        .expect("the settings card");
    visual.simulate_event(ScrollEvent {
        position: content.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-450.))),
        ..ScrollEvent::default()
    });
    visual.run_until_parked();
    visual
}

fn node(visual: &mut VisualTestContext, role: Role, label: &str) -> NodeId {
    visual.update(|window, cx| {
        window.activate_a11y_for_tests();
        window.refresh();
        cx.refresh_windows();
    });
    visual.run_until_parked();
    let tree = visual
        .update(|window, _| window.a11y_tree_for_tests())
        .expect("an accessibility tree once assistive technology is active");
    tree.nodes
        .iter()
        .find(|(_, data)| data.role() == role && data.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("the {role:?} {label:?} is spoken"))
}

fn within_one_frame(visual: &mut VisualTestContext, actions: &[(NodeId, A11yAction)]) {
    visual.update(|window, cx| {
        for (target, action) in actions {
            window.perform_a11y_action_for_tests(*target, *action, cx);
        }
    });
    visual.run_until_parked();
}

pub(super) fn live_look(browser: &Browser, profile: &ProfileId) -> ThemeLook {
    let state = browser.state();
    let profile = state.profile(profile.as_str()).expect("the profile");
    profile.theme.as_deref().map_or_else(
        || preset_starting_theme(profile.color.preset().spec().swatch).look,
        |theme| theme.look.clone(),
    )
}

pub(super) fn hue(look: &ThemeLook, index: usize) -> f64 {
    let stop = look.stops[index];
    (stop.y - 0.5)
        .atan2(stop.x - 0.5)
        .to_degrees()
        .rem_euclid(360.)
}

#[gpui::test]
fn intensity_steps_delivered_inside_one_frame_all_land(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let mut visual = open_settings_pad(&browser, cx);
    let before = live_look(&browser, &profile).intensity;
    let intensity = node(&mut visual, Role::Slider, "Intensity");

    within_one_frame(
        &mut visual,
        &[
            (intensity, A11yAction::Increment),
            (intensity, A11yAction::Increment),
            (intensity, A11yAction::Increment),
        ],
    );

    let after = live_look(&browser, &profile).intensity;
    assert!(
        (after - (before + 0.15)).abs() < 1e-9,
        "three steps before the next frame move intensity three notches: {before} -> {after}"
    );
}

#[gpui::test]
fn a_hue_step_right_after_adding_a_color_keeps_the_new_color(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let mut visual = open_settings_pad(&browser, cx);
    let before = live_look(&browser, &profile);
    assert_eq!(before.stops.len(), 1);
    let add = node(&mut visual, Role::Button, "Add Color");
    let first = node(&mut visual, Role::Slider, "Color 1");

    within_one_frame(
        &mut visual,
        &[(add, A11yAction::Click), (first, A11yAction::Increment)],
    );

    let after = live_look(&browser, &profile);
    assert_eq!(
        after.stops.len(),
        2,
        "stepping the main color before the next frame keeps the color just added"
    );
    let turned = (hue(&after, 0) - hue(&before, 0)).rem_euclid(360.);
    assert!(
        (turned - 5.).abs() < 1e-6,
        "the step still turns the main color by one notch: {turned}"
    );
    assert!(
        (stop_lightness(&after.stops[0]) - stop_lightness(&before.stops[0])).abs() < 1e-6,
        "a hue step keeps the main color's lightness"
    );
}

#[gpui::test]
fn lightness_and_grain_steps_inside_one_frame_compose(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let mut visual = open_settings_pad(&browser, cx);
    let before = live_look(&browser, &profile);
    let first = node(&mut visual, Role::Slider, "Color 1");
    let grain = node(&mut visual, Role::Slider, "Grain");

    within_one_frame(
        &mut visual,
        &[
            (grain, A11yAction::Increment),
            (first, A11yAction::Increment),
            (grain, A11yAction::Increment),
        ],
    );

    let after = live_look(&browser, &profile);
    assert!(
        (after.grain - (before.grain + 0.1)).abs() < 1e-9,
        "both grain steps land around a color step: {} -> {}",
        before.grain,
        after.grain
    );
    let turned = (hue(&after, 0) - hue(&before, 0)).rem_euclid(360.);
    assert!(
        (turned - 5.).abs() < 1e-6,
        "the color step between them is kept: {turned}"
    );
}

#[gpui::test]
fn snapping_to_a_preset_keeps_the_lightness_of_the_dragged_color(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let dark = RgbaColor::parse_hex_rgb("#120A1E").expect("a color");
    browser.act(
        cx,
        Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                theme: Some(Some(Arc::new(preset_starting_theme(dark)))),
                ..ProfilePatch::default()
            },
        },
    );
    let mut visual = open_settings_pad(&browser, cx);
    let before = live_look(&browser, &profile).stops[0];
    let blue = pad_position(ThemeColor::from_rgba(ProfileColor::Blue.spec().swatch));
    let pad = visual.debug_bounds("theme-pad").expect("the color pad");
    let on_pad = |(x, y): (f64, f64)| {
        pad.origin + point(pad.size.width * x as f32, pad.size.height * y as f32)
    };
    let near_blue = on_pad(blue) + point(px(3.), px(3.));

    visual.simulate_mouse_down(
        on_pad((before.x, before.y)),
        MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_move(near_blue, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(near_blue, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();

    let after = live_look(&browser, &profile).stops[0];
    assert!(
        (after.x - blue.0).abs() < 1e-6 && (after.y - blue.1).abs() < 1e-6,
        "the dot snaps to the hue and saturation of Blue: {after:?}"
    );
    assert!(
        (stop_lightness(&after) - stop_lightness(&before)).abs() < 1e-6,
        "the dark color stays dark: {before:?} -> {after:?}"
    );
}
