use ardia_state::TabId;
use gpui::TestAppContext;
use gpui::accesskit::{Action as A11yAction, ActionData, Node, NodeId, Role};

use super::media_sessions::playing_in_background;
use super::mini_player_controls::{open_hover_player, pinned_playing, rest};
use super::support::{AnyWindow, Browser, SteppedClock};
use crate::UiHost;
use crate::media::mini_player::now_ms;
use crate::media::session::{MediaAction, NowPlaying};
use crate::mock::HostCall;

fn seek_bar(browser: &Browser, cx: &mut TestAppContext) -> (NodeId, Node) {
    let window: gpui::AnyWindowHandle = browser.handle.into();
    window.with_view(cx, |_, window, _| window.activate_a11y_for_tests());
    cx.run_until_parked();
    window.with_view(cx, |_, window, cx| {
        window.refresh();
        cx.refresh_windows();
    });
    cx.run_until_parked();
    window
        .with_view(cx, |_, window, _| window.a11y_tree_for_tests())
        .expect("an accessibility tree")
        .nodes
        .into_iter()
        .find(|(_, node)| node.role() == Role::Slider && node.label() == Some("Playback position"))
        .expect("the seek bar is spoken")
}

fn ask(
    browser: &Browser,
    cx: &mut TestAppContext,
    asked: impl IntoIterator<Item = (A11yAction, Option<ActionData>)>,
) {
    let (bar, _) = seek_bar(browser, cx);
    let window: gpui::AnyWindowHandle = browser.handle.into();
    window.with_view(cx, |_, window, cx| {
        for (action, data) in asked {
            window.perform_a11y_action_with_data_for_tests(bar, action, data, cx);
        }
    });
    cx.run_until_parked();
}

fn set(browser: &Browser, cx: &mut TestAppContext, data: ActionData) {
    ask(browser, cx, [(A11yAction::SetValue, Some(data))]);
}

fn sought(browser: &Browser, tab: &TabId) -> Vec<f64> {
    browser
        .host
        .calls()
        .iter()
        .filter_map(|call| match call {
            HostCall::MediaAction {
                tab: on,
                action: MediaAction::SeekTo(seconds),
            } if on == tab => Some(*seconds),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn the_seek_bar_tells_its_position_and_length_as_numbers(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    playing_in_background(cx, &browser, 1, |_| None);
    let (_, bar) = seek_bar(&browser, cx);
    assert_eq!(bar.value(), Some("0:30"), "a screen reader says the time");
    assert_eq!(bar.numeric_value(), Some(30.0));
    assert_eq!(bar.min_numeric_value(), Some(0.0));
    assert_eq!(bar.max_numeric_value(), Some(240.0));
    assert_eq!(bar.numeric_value_step(), Some(15.0));
}

#[gpui::test]
fn the_seek_bar_takes_a_position_in_seconds_or_as_a_time(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    for seconds in [100.0, 900.0, -5.0] {
        set(&browser, cx, ActionData::NumericValue(seconds));
    }
    assert_eq!(sought(&browser, &tab), [100.0, 240.0, 0.0]);
    for time in ["2:00", "soon", "1:02:03"] {
        set(&browser, cx, ActionData::Value(time.into()));
    }
    assert_eq!(sought(&browser, &tab)[3..], [120.0, 240.0]);
    let (_, bar) = seek_bar(&browser, cx);
    assert_eq!(bar.value(), Some("4:00"), "the bar shows where it went");
}

#[gpui::test]
fn the_seek_bar_steps_as_far_as_the_skip_buttons(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    ask(
        &browser,
        cx,
        [(A11yAction::Increment, None), (A11yAction::Increment, None)],
    );
    assert_eq!(
        sought(&browser, &tab),
        [45.0, 60.0],
        "two steps in one frame both count"
    );
    ask(&browser, cx, (0..5).map(|_| (A11yAction::Decrement, None)));
    assert_eq!(sought(&browser, &tab)[2..], [45.0, 30.0, 15.0, 0.0, 0.0]);
}

#[gpui::test]
fn a_step_right_after_a_new_report_goes_by_that_report_alone(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    let (bar, node) = seek_bar(&browser, cx);
    assert_eq!(node.max_numeric_value(), Some(240.0));
    let window: gpui::AnyWindowHandle = browser.handle.into();
    window.with_view(cx, |_, window, cx| {
        for duration in [Some(600.0), None, Some(100.0)] {
            for action in [A11yAction::Increment, A11yAction::Decrement] {
                let report = NowPlaying::sanitized(&serde_json::json!({
                    "title": "Next Song",
                    "playbackState": "playing",
                    "position": 300.0,
                    "duration": duration,
                    "playbackRate": 1.0,
                    "timestamp": now_ms(),
                    "actions": ["play", "pause"],
                    "controllable": true,
                }));
                browser.host.set_now_playing(&tab, report, now_ms());
                window.perform_a11y_action_with_data_for_tests(bar, action, None, cx);
            }
        }
    });
    assert_eq!(
        sought(&browser, &tab),
        [315.0, 285.0, 315.0, 285.0, 100.0, 85.0]
    );
}

#[gpui::test]
fn the_player_over_a_pinned_tab_seeks_too(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = pinned_playing(&browser, cx, "https://video.example.com/watch", true);
    rest(&browser, cx);
    open_hover_player(&browser, cx, &tab);
    set(&browser, cx, ActionData::NumericValue(20.0));
    assert_eq!(sought(&browser, &tab), [20.0]);
}

#[gpui::test]
fn every_request_from_every_second_lands_where_it_should(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = playing_in_background(cx, &browser, 1, |_| None).remove(0);
    let number = |seconds| Some(ActionData::NumericValue(seconds));
    let time = |text: &str| Some(ActionData::Value(text.into()));
    type Lands = fn(f64) -> f64;
    let requests: [(A11yAction, Option<ActionData>, Lands); 11] = [
        (A11yAction::Increment, None, |at| (at + 15.0).min(240.0)),
        (A11yAction::Decrement, None, |at| (at - 15.0).max(0.0)),
        (A11yAction::SetValue, None, |at| at),
        (A11yAction::SetValue, number(-5.0), |_| 0.0),
        (A11yAction::SetValue, number(100.5), |_| 100.5),
        (A11yAction::SetValue, number(f64::INFINITY), |_| 240.0),
        (A11yAction::SetValue, number(f64::NAN), |at| at),
        (A11yAction::SetValue, time("1:00"), |_| 60.0),
        (A11yAction::SetValue, time("4:01"), |_| 240.0),
        (A11yAction::SetValue, time("0"), |_| 0.0),
        (A11yAction::SetValue, time("soon"), |at| at),
    ];
    let (bar, _) = seek_bar(&browser, cx);
    let position = || {
        let session = browser.host.media_session(&tab).expect("a session");
        session.now.position_at(now_ms())
    };
    let window: gpui::AnyWindowHandle = browser.handle.into();
    window.with_view(cx, |_, window, cx| {
        for second in 0..=240 {
            let at = f64::from(second);
            for (action, data, lands) in &requests {
                window.perform_a11y_action_with_data_for_tests(
                    bar,
                    A11yAction::SetValue,
                    number(at),
                    cx,
                );
                assert_eq!(position(), at);
                window.perform_a11y_action_with_data_for_tests(bar, *action, data.clone(), cx);
                assert_eq!(position(), lands(at), "{action:?} {data:?} from {at}");
            }
        }
    });
}
