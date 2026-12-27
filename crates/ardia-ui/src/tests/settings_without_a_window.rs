use ardia_state::commands::Command;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use gpui::{TestAppContext, WindowHandle};

use super::support::{Browser, settings_window};
use crate::host::SETTINGS_WINDOW_ID;
use crate::keybindings::RunCommand;
use crate::mock::HostCall;
use crate::settings::{SettingsDestination, SettingsWindowView};
use crate::window::command_home::runs_without_a_window;

fn press(settings: WindowHandle<SettingsWindowView>, cx: &mut TestAppContext, id: &str) {
    let id = id.to_owned();
    settings
        .update(cx, |_, window, cx| {
            window.activate_window();
            window.dispatch_action(Box::new(RunCommand::new(id)), cx);
        })
        .expect("settings are open");
    cx.run_until_parked();
}

fn sent_to_the_app(browser: &Browser) -> Vec<(String, String)> {
    browser
        .host
        .take_calls()
        .into_iter()
        .filter_map(|call| match call {
            HostCall::AppCommand { window, command } => Some((window.as_str().to_owned(), command)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn app_shortcuts_pressed_in_settings_reach_the_app_when_no_browser_window_is_open(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let settings = settings_window(cx, browser.host.clone());
    cx.run_until_parked();
    browser.remove_window(cx);
    let mut reached = 0;
    for command in Command::ALL.iter().copied().filter(|c| c.is_app_wide()) {
        if matches!(command, Command::NewWindow | Command::CloseWindow)
            || SettingsDestination::from_command(command, None, None).is_some()
        {
            continue;
        }
        let bare = command.id().to_owned();
        let needs_a_choice = command.spec().chooses.is_some();
        let mut presses = vec![(bare.clone(), !needs_a_choice)];
        if needs_a_choice {
            let variants = command.spec().variants.iter();
            presses.extend(variants.map(|choice| (format!("{bare}:{}", choice.arg), true)));
        }
        for (id, complete) in presses {
            browser.host.take_calls();
            press(settings, cx, &id);
            let expected = if complete && runs_without_a_window(command) {
                reached += 1;
                vec![(SETTINGS_WINDOW_ID.to_owned(), id.clone())]
            } else {
                Vec::new()
            };
            assert_eq!(sent_to_the_app(&browser), expected, "{id}");
        }
    }
    assert!(reached > 15, "only {reached} commands reached the app");
}

#[gpui::test]
fn new_window_pressed_in_settings_still_opens_one_when_no_browser_window_is_open(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let settings = settings_window(cx, browser.host.clone());
    cx.run_until_parked();
    browser.remove_window(cx);
    let mains = |browser: &Browser| {
        browser
            .state()
            .windows
            .values()
            .filter(|window| window.kind == WindowKind::Main)
            .count()
    };
    let before = mains(&browser);
    press(settings, cx, "newWindow");
    assert_eq!(mains(&browser), before + 1);
    assert_eq!(sent_to_the_app(&browser), Vec::new());
}

#[gpui::test]
fn a_new_window_or_tab_pressed_in_settings_opens_the_new_tab_page_address(cx: &mut TestAppContext) {
    let start = "https://start.example/";
    for id in ["newWindow", "newTab"] {
        let browser = Browser::open(cx);
        browser.patch(cx, SettingsPatch::new().set("newTabUrl", start));
        let settings = settings_window(cx, browser.host.clone());
        cx.run_until_parked();
        browser.remove_window(cx);
        let before = browser.state();
        press(settings, cx, id);
        let state = browser.state();
        let fresh = state
            .tabs
            .values()
            .filter(|t| before.tab(t.id.as_str()).is_none());
        let pages: Vec<_> = fresh.map(|t| t.url.as_str()).collect();
        assert_eq!(pages, [start], "{id}");
    }
}
