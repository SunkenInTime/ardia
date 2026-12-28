use std::sync::Arc;

use ardia_state::actions::ProfilePatch;
use ardia_state::{Action, ProfileId};
use ardia_theme::profile_theme::stop_lightness;
use ardia_theme::{RgbaColor, ThemeLook};
use gpui::accesskit::{Action as A11yAction, ActionData, Node, NodeId, Role};
use gpui::{Context, Render, TestAppContext, VisualTestContext, Window, prelude::*};

use super::media_sessions::{playing_in_background, tab_muted, voiced, volumes_sent};
use super::support::{Browser, settings_window};
use super::theme_pad_bursts::{hue, live_look, open_settings_pad};
use crate::UiHost;
use crate::media::mini_player::now_ms;
use crate::primitives::controls::Slider;
use crate::theme_editor::preset_starting_theme;

fn spoken(visual: &mut VisualTestContext, label: &str) -> (NodeId, Node) {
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

fn ask(visual: &mut VisualTestContext, slider: NodeId, data: Option<ActionData>) {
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
    let steps = f64::from(
        ardia_theme::SidebarTextSize::MAX_POINTS - ardia_theme::SidebarTextSize::MIN_POINTS,
    );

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
        Slider::new("fixed", 0.5, &self.0).keyboard("Fixed", "50 %")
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

fn theme_pad(cx: &mut TestAppContext) -> (Browser, ProfileId, VisualTestContext) {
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
