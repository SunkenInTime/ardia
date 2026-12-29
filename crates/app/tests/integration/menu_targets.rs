use app::menu_bridge::IDC_VIEW_SOURCE;
use engine::TabAction;
use engine::mock::MockCall;
use serde_json::json;
use state::TabId;
use state::actions::Action;
use state::settings::SettingsPatch;
use state::windows::{CommandBarState, Popover};

use crate::common::Harness;

fn harness() -> Harness {
    let harness = Harness::new("menutargets");
    harness.settings(SettingsPatch::new().set("cliControl", true));
    harness
}

#[test]
fn a_find_aimed_at_a_background_tab_names_that_tab() {
    let h = harness();
    let window = h.window();
    let background = h.open(&window, "https://background.example/");
    let front = h.open(&window, "https://front.example/");
    assert_eq!(h.active(&window), front);
    for command in ["findInPage", "findAndReplace", "useSelectionForFind"] {
        h.app
            .answer_control(
                "run",
                &json!({ "command": command, "tab": background.as_str() }),
            )
            .unwrap();
        h.pump();
        assert_eq!(
            h.popover(&window),
            Some(Popover::Custom(format!(
                "command:{command}:{}",
                background.as_str()
            ))),
            "{command} carries the tab it was aimed at"
        );
        h.app
            .dispatch_action(Action::SetPopover {
                window: window.clone(),
                popover: None,
            })
            .unwrap();
    }
    h.app
        .answer_control(
            "run",
            &json!({ "command": "findInPage", "tab": front.as_str() }),
        )
        .unwrap();
    h.pump();
    assert_eq!(
        h.popover(&window),
        Some(Popover::Custom("command:findInPage".into())),
        "a find aimed at the tab in front runs as the menu's own"
    );
    h.app
        .dispatch_action(Action::OpenPeek {
            window: window.clone(),
            url: "https://peeked.example/".into(),
            source: Some(front.clone()),
        })
        .unwrap();
    h.pump();
    h.app
        .answer_control(
            "run",
            &json!({ "command": "findInPage", "tab": front.as_str() }),
        )
        .unwrap();
    h.pump();
    assert_eq!(
        h.popover(&window),
        Some(Popover::Custom(format!(
            "command:findInPage:{}",
            front.as_str()
        ))),
        "a find aimed at the tab under a Peek keeps that tab"
    );
}

#[test]
fn a_close_aimed_at_a_tab_closes_it_even_while_the_command_bar_is_open() {
    let h = harness();
    let window = h.window();
    let background = h.open(&window, "https://background.example/");
    let front = h.open(&window, "https://front.example/");
    let open_bar = || {
        h.app
            .dispatch_action(Action::SetCommandBar {
                window: window.clone(),
                state: CommandBarState {
                    open: true,
                    ..CommandBarState::default()
                },
            })
            .unwrap();
    };
    open_bar();
    h.app
        .answer_control(
            "run",
            &json!({ "command": "closeTab", "tab": background.as_str() }),
        )
        .unwrap();
    h.pump();
    let state = h.app.store().snapshot();
    assert!(
        state.tab(background.as_str()).is_none(),
        "the named tab closed"
    );
    assert!(state.tab(front.as_str()).is_some());
    assert!(
        state
            .window(window.as_str())
            .unwrap()
            .chrome
            .command_bar
            .open,
        "the command bar stays open"
    );
    h.app.run_command("closeTab", None).unwrap();
    h.pump();
    let state = h.app.store().snapshot();
    assert!(
        state.tab(front.as_str()).is_some(),
        "the menu's own Close Tab only dismisses the open bar"
    );
    assert!(
        !state
            .window(window.as_str())
            .unwrap()
            .chrome
            .command_bar
            .open
    );
}

#[test]
fn close_tab_with_a_peek_open_closes_the_peek_unless_a_tab_is_named() {
    let h = harness();
    let window = h.window();
    let other = h.open(&window, "https://other.example/");
    let under = h.open(&window, "https://under.example/");
    h.app
        .dispatch_action(Action::ActivateTab { tab: under.clone() })
        .unwrap();
    let open_peek = || {
        h.app
            .dispatch_action(Action::OpenPeek {
                window: window.clone(),
                url: "https://peeked.example/".into(),
                source: None,
            })
            .unwrap();
        h.pump();
        assert!(
            h.app
                .store()
                .snapshot()
                .shown_peek(window.as_str())
                .is_some()
        );
    };

    open_peek();
    h.app.run_command("closeTab", None).unwrap();
    h.pump();
    let state = h.app.store().snapshot();
    assert!(
        state.shown_peek(window.as_str()).is_none(),
        "the menu's Close Tab closes the Peek"
    );
    assert!(
        state.tab(under.as_str()).is_some(),
        "the tab under it stays"
    );

    open_peek();
    h.app
        .answer_control(
            "run",
            &json!({ "command": "closeTab", "tab": other.as_str() }),
        )
        .unwrap();
    h.pump();
    let state = h.app.store().snapshot();
    assert!(state.tab(other.as_str()).is_none(), "the named tab closes");
    assert!(state.tab(under.as_str()).is_some());
}

#[test]
fn page_commands_with_a_peek_open_run_on_the_peek() {
    let h = harness();
    let window = h.window();
    let under = h.open(&window, "https://under.example/");
    h.app
        .dispatch_action(Action::ActivateTab { tab: under.clone() })
        .unwrap();
    h.app
        .dispatch_action(Action::OpenPeek {
            window: window.clone(),
            url: "https://peeked.example/".into(),
            source: None,
        })
        .unwrap();
    h.pump();
    let peek = h
        .app
        .store()
        .snapshot()
        .shown_peek(window.as_str())
        .expect("a peek")
        .tab_id
        .clone();

    h.app.run_command("toggleMute", None).unwrap();
    h.pump();
    let state = h.app.store().snapshot();
    assert!(state.tab(peek.as_str()).expect("the peek").muted);
    assert!(
        !state.tab(under.as_str()).expect("the tab under").muted,
        "Mute with a Peek open mutes the Peek, as in 0.2.49"
    );

    h.app.run_command("toggleMute", Some("site")).unwrap();
    h.pump();
    assert_eq!(
        h.app.store().snapshot().settings.muted_sites,
        ["peeked.example"]
    );
}

#[test]
fn peek_control_zoom_keeps_an_explicit_tab_target() {
    let h = harness();
    let window = h.window();
    let under = h.open(&window, "https://under-zoom.example/");
    h.app
        .dispatch_action(Action::OpenPeek {
            window: window.clone(),
            url: "https://peek-zoom.example/".into(),
            source: Some(under.clone()),
        })
        .unwrap();
    h.pump();
    let peek = h
        .app
        .store()
        .snapshot()
        .shown_peek(window.as_str())
        .expect("a peek")
        .tab_id
        .clone();
    let zoom = |tab: &TabId| h.app.store().snapshot().tab(tab.as_str()).unwrap().zoom;
    for (command, value) in [
        ("zoomIn", 1.1),
        ("zoomOut", 1.0),
        ("zoomIn", 1.1),
        ("zoomReset", 1.0),
    ] {
        h.app
            .answer_control("run", &json!({ "command": command, "tab": under.as_str() }))
            .unwrap();
        h.pump();
        assert!((zoom(&under) - value).abs() < 0.001, "{command}");
        assert_eq!(zoom(&peek), 1.0);
    }
}

#[test]
fn peek_control_view_source_uses_the_peek_or_the_named_tab() {
    for named in [false, true] {
        let h = harness();
        let window = h.window();
        let background = h.open(&window, "https://background-source.example/");
        let under = h.open(&window, "https://under-source.example/");
        h.app
            .dispatch_action(Action::OpenPeek {
                window: window.clone(),
                url: "https://peek-source.example/".into(),
                source: Some(under.clone()),
            })
            .unwrap();
        h.pump();
        let state = h.app.store().snapshot();
        let target = if named {
            &background
        } else {
            &state.shown_peek(window.as_str()).expect("a peek").tab_id
        };
        let engine_tab = h.app.engine_tab(target).expect("a Chromium tab");
        h.engine.take_calls();
        let request = if named {
            json!({ "command": "viewSource", "tab": background.as_str() })
        } else {
            json!({ "command": "viewSource" })
        };
        h.app.answer_control("run", &request).unwrap();
        h.pump();
        assert_eq!(h.active(&window), under);
        let calls = h.engine.take_calls();
        let source_tabs: Vec<_> = calls
            .iter()
            .filter_map(|call| match call {
                MockCall::TabAction(tab, TabAction::ExecuteChromeCommand { command })
                    if *command == IDC_VIEW_SOURCE =>
                {
                    Some(*tab)
                }
                _ => None,
            })
            .collect();
        assert_eq!(source_tabs, [engine_tab]);
    }
}

#[test]
fn the_native_mute_title_follows_the_same_peek_as_the_command() {
    let h = harness();
    let window = h.window();
    let under = h.open(&window, "https://under.example/");
    h.app
        .dispatch_action(Action::ActivateTab { tab: under.clone() })
        .unwrap();
    h.app.run_command("toggleMute", Some("site")).unwrap();
    let mute_title = || {
        h.app
            .menu_titles(&h.app.store().snapshot())
            .into_iter()
            .find_map(|(command, title)| (command == "toggleMute").then_some(title))
    };
    assert_eq!(mute_title(), Some("Unmute Site"));
    h.app
        .dispatch_action(Action::OpenPeek {
            window,
            url: "https://peeked.example/".into(),
            source: Some(under),
        })
        .unwrap();
    h.pump();
    assert_eq!(mute_title(), None);
    h.app.run_command("toggleMute", None).unwrap();
    assert_eq!(mute_title(), Some("Unmute Tab"));
    assert_eq!(
        h.app.store().snapshot().settings.muted_sites,
        ["under.example"]
    );
}
