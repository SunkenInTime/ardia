use std::sync::Arc;

use ardia_state::actions::ProfilePatch;
use ardia_state::settings::SettingsPatch;
use ardia_state::{Action, ProfileId};
use ardia_theme::RgbaColor;
use gpui::accesskit::ActionData;
use gpui::{TestAppContext, VisualTestContext};

use super::media_sessions::{playing_in_background, tab_muted, voiced, volumes_sent};
use super::slider_set_value::{ask, spoken, theme_pad};
use super::support::{Browser, settings_window};
use super::theme_pad_bursts::{hue, live_look, open_settings_pad};
use crate::UiHost;
use crate::media::mini_player::now_ms;
use crate::theme_editor::preset_starting_theme;

const UNREADABLE: [&str; 9] = [
    "", " ", "loud", "NaN", "inf", "-", "1:00", "5 em", "#00ff00",
];

fn say(visual: &mut VisualTestContext, label: &str, text: &str) {
    let (slider, _) = spoken(visual, label);
    ask(visual, slider, Some(ActionData::Value(text.into())));
}

fn shown(visual: &mut VisualTestContext, label: &str) -> String {
    let (_, node) = spoken(visual, label);
    node.value().expect("the text of the value").to_owned()
}

type Texts = fn(i32) -> String;

const SETTINGS: [(&str, &str, i32, i32, Texts); 6] = [
    (
        "appearance.sidebarTextSize",
        "Sidebar text size",
        11,
        20,
        |n| format!("{n} pt"),
    ),
    (
        "appearance.pageFrame",
        "Frame around the page",
        0,
        12,
        |n| match n {
            0 => "None".into(),
            n => format!("{n} pt"),
        },
    ),
    ("appearance.tabCornerRadius", "Tab corners", 0, 20, |n| {
        format!("{n} pt")
    }),
    ("appearance.glassTint", "Glass tint", 0, 100, |n| match n {
        0 => "Off".into(),
        n => format!("{n} %"),
    }),
    ("tabs.pipCaptionSize", "Text size", 75, 140, |n| {
        format!("{n}%")
    }),
    (
        "tabs.pipCaptionOpacity",
        "Background opacity",
        0,
        100,
        |n| format!("{n}%"),
    ),
];

const ONLY_ON_MAC: [&str; 2] = ["tabs.pipCaptionSize", "tabs.pipCaptionOpacity"];

#[gpui::test]
fn every_settings_slider_takes_every_text_it_can_show(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.act(
        cx,
        Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("interfaceStyle", "glass")
                .set("glassTintWithTheme", true),
            from_sync: false,
        },
    );
    let shared: Arc<dyn UiHost> = browser.host.clone();
    let handle = settings_window(cx, shared);
    crate::look::note_liquid_glass_available(true);
    let here = SETTINGS
        .into_iter()
        .filter(|(row, ..)| cfg!(target_os = "macos") || !ONLY_ON_MAC.contains(row));
    for (row, label, first, last, text) in here {
        handle
            .update(cx, |view, _, cx| view.reveal(row, cx))
            .expect("the settings window");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        for number in (first..=last).rev().chain([last]) {
            say(&mut visual, label, &text(number));
            assert_eq!(shown(&mut visual, label), text(number), "{label}");
        }
        say(&mut visual, label, &format!("{}", first + 3));
        assert_eq!(shown(&mut visual, label), text(first + 3), "{label}");
        let before = browser.state().settings.clone();
        for unreadable in UNREADABLE {
            say(&mut visual, label, unreadable);
            assert_eq!(browser.state().settings, before, "{label}: {unreadable:?}");
        }
        say(&mut visual, label, "9999");
        assert_eq!(shown(&mut visual, label), text(last), "{label}");
        say(&mut visual, label, "-9999");
        assert_eq!(shown(&mut visual, label), text(first), "{label}");
    }
}

#[gpui::test]
fn the_theme_sliders_take_the_text_they_show(cx: &mut TestAppContext) {
    let (browser, profile, mut visual) = theme_pad(cx);
    let look = || live_look(&browser, &profile);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let written = |profile: &ProfileId| {
        let state = browser.state();
        state.profile(profile.as_str()).unwrap().theme.is_some()
    };

    for label in ["Color 1", "Intensity", "Grain"] {
        let own = shown(&mut visual, label);
        say(&mut visual, label, &own);
        for unreadable in UNREADABLE {
            say(&mut visual, label, unreadable);
        }
        assert!(!written(&profile), "{label} keeps the preset untouched");
    }

    for percent in (0..=100).step_by(5) {
        for label in ["Intensity", "Grain"] {
            say(&mut visual, label, &format!("{percent}%"));
            assert_eq!(shown(&mut visual, label), format!("{percent}%"), "{label}");
        }
        let share = f64::from(percent) / 100.;
        assert!(near(look().intensity, share) && near(look().grain, share));
    }

    for degrees in (0..360).step_by(15) {
        for with_color in [false, true] {
            say(&mut visual, "Color 1", "77");
            let own = shown(&mut visual, "Color 1");
            let (color, _) = own.split_once(',').expect("the color's own value");
            let before = look();
            for other in [
                "garbage",
                "#123456",
                "",
                "1, 2",
                &format!("{color}, {color}"),
            ] {
                say(
                    &mut visual,
                    "Color 1",
                    &format!("{other}, {degrees} degrees"),
                );
                assert_eq!(look(), before, "{other:?} is not the color shown");
            }
            let text = if with_color {
                format!("{}, {degrees} degrees", color.to_lowercase())
            } else {
                format!("{degrees} degrees")
            };
            say(&mut visual, "Color 1", &text);
            let turned = hue(&look(), 0);
            assert!(near(turned, f64::from(degrees)), "{text}: {turned}");
            let own = shown(&mut visual, "Color 1");
            assert!(own.ends_with(&format!(", {degrees} degrees")), "{own}");
        }
    }
}

#[gpui::test]
fn any_spelling_of_the_text_shown_keeps_a_value_between_two_texts(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser.state().profile_order[0].clone();
    let mut theme = preset_starting_theme(RgbaColor::parse_hex_rgb("#808080").expect("a color"));
    theme.look.grain = 0.0125;
    theme.look.intensity = 0.4213;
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
    for (label, own) in [("Grain", "1%"), ("Intensity", "42%")] {
        assert_eq!(shown(&mut visual, label), own);
        let number = own.trim_end_matches('%');
        for text in [
            own.to_owned(),
            number.to_owned(),
            format!(" {number}  % "),
            format!("{number}.0"),
        ] {
            say(&mut visual, label, &text);
            assert_eq!(live_look(&browser, &profile), before, "{label}: {text:?}");
        }
    }
    let own = shown(&mut visual, "Color 1");
    let degrees = own.rsplit(' ').nth(1).expect("the number of degrees");
    for text in [
        own.clone(),
        degrees.to_owned(),
        format!("{degrees} DEGREES"),
    ] {
        say(&mut visual, "Color 1", &text);
        assert_eq!(live_look(&browser, &profile), before, "a gray stays gray");
    }
    say(&mut visual, "Intensity", "43");
    assert!((live_look(&browser, &profile).intensity - 0.43).abs() < 1e-9);
}

#[gpui::test]
fn the_volume_slider_takes_the_text_it_shows(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    let now = Some(voiced(0.5));
    browser.host.set_now_playing(&tab, now, now_ms());
    browser.redraw(cx);
    let mut visual = browser.visual(cx);
    for unreadable in UNREADABLE {
        say(&mut visual, "Volume", unreadable);
    }
    assert!(volumes_sent(&browser, &tab).is_empty());
    say(&mut visual, "Volume", "32%");
    say(&mut visual, "Volume", "40 %");
    say(&mut visual, "Volume", "250");
    assert_eq!(volumes_sent(&browser, &tab), vec![0.32, 0.4, 1.0]);
    say(&mut visual, "Volume", "0%");
    assert!(tab_muted(&browser, &tab), "nothing is silence");
}
