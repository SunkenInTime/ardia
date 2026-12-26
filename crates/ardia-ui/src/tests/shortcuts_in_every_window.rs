use std::sync::Arc;

use ardia_state::commands::Command;
use ardia_state::windows::WindowKind;
use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};

use super::support::Browser;
use crate::host::{OnboardingRecord, UiHost, UtilityWindowKind};
use crate::keybindings::RunCommand;
use crate::mock::{HostCall, MockUiHost};
use crate::settings::SettingsDestination;
use crate::window::app_shortcuts::window_id;
use crate::window::command_home::{acts_on_the_front_window, runs_without_a_window};

const LISTENING: [UtilityWindowKind; 3] = [
    UtilityWindowKind::Import,
    UtilityWindowKind::Onboarding,
    UtilityWindowKind::PluginInspector,
];

fn open(
    kind: UtilityWindowKind,
    host: &Arc<MockUiHost>,
    cx: &mut TestAppContext,
) -> AnyWindowHandle {
    let host: Arc<dyn UiHost> = host.clone();
    let window = cx
        .update(|cx| match kind {
            UtilityWindowKind::Import => crate::open_import_window(host, cx),
            UtilityWindowKind::Onboarding => crate::open_onboarding_picker(host, true, cx),
            UtilityWindowKind::PluginInspector => crate::open_plugin_inspector_window(host, cx),
            UtilityWindowKind::Settings => crate::open_settings_window(host, cx),
            UtilityWindowKind::Intro => crate::open_intro_window(host, cx),
        })
        .expect("the window opens");
    cx.run_until_parked();
    window
}

fn finish_setup(host: &MockUiHost) {
    host.save_onboarding(OnboardingRecord {
        completed: true,
        ..OnboardingRecord::default()
    });
}

fn press(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.update(|window, cx| {
        window.activate_window();
        window.dispatch_action(Box::new(RunCommand::new(id.to_owned())), cx);
    });
    visual.run_until_parked();
}

fn mains(host: &MockUiHost) -> usize {
    let state = host.store().snapshot();
    let windows = state.windows.values();
    windows.filter(|w| w.kind == WindowKind::Main).count()
}

fn every_press() -> Vec<(Command, String, bool)> {
    let commands = Command::ALL.iter().copied().filter(|c| c.is_app_wide());
    commands
        .flat_map(|command| {
            let bare = command.id().to_owned();
            let needs_a_choice = command.spec().chooses.is_some();
            let variants = command.spec().variants.iter();
            let chosen = variants.map(|choice| (command, format!("{bare}:{}", choice.arg), true));
            let chosen: Vec<_> = chosen.filter(|_| needs_a_choice).collect();
            std::iter::once((command, bare, !needs_a_choice)).chain(chosen)
        })
        .collect()
}

#[gpui::test]
fn every_app_shortcut_reaches_the_app_from_every_window_without_a_browser_window(
    cx: &mut TestAppContext,
) {
    for kind in LISTENING {
        let browser = Browser::open(cx);
        finish_setup(&browser.host);
        let window = open(kind, &browser.host, cx);
        browser.remove_window(cx);
        let mut reached = 0;
        for (command, id, complete) in every_press() {
            if matches!(command, Command::CloseWindow | Command::NewWindow) {
                continue;
            }
            browser.host.take_calls();
            press(window, &id, cx);
            let calls = browser.host.take_calls();
            let settings = SettingsDestination::from_command(command, None, None).is_some();
            let expected = if settings {
                calls.contains(&HostCall::Utility(UtilityWindowKind::Settings))
            } else if complete
                && runs_without_a_window(command)
                && !acts_on_the_front_window(command)
            {
                calls.contains(&HostCall::AppCommand {
                    window: ardia_state::WindowId::new(window_id(kind)),
                    command: id.clone(),
                })
            } else {
                assert!(
                    !calls
                        .iter()
                        .any(|call| matches!(call, HostCall::AppCommand { .. })),
                    "{id} in {kind:?} needs a browser window"
                );
                continue;
            };
            assert!(expected, "{id} does nothing in {kind:?}: {calls:?}");
            reached += 1;
        }
        assert!(reached > 18, "only {reached} shortcuts work in {kind:?}");
        let before = mains(&browser.host);
        press(window, "newWindow", cx);
        assert_eq!(mains(&browser.host), before + 1, "{kind:?}");
        press(window, "std:closeWindow:", cx);
        assert!(!cx.windows().contains(&window), "{kind:?} closes");
    }
}

#[gpui::test]
fn keys_pressed_in_every_window_open_new_windows_and_settings(cx: &mut TestAppContext) {
    let mac = ardia_state::platform::Platform::current().is_mac();
    for kind in LISTENING {
        let browser = Browser::open(cx);
        finish_setup(&browser.host);
        let window = open(kind, &browser.host, cx);
        for with_browser in [true, false] {
            if !with_browser {
                browser.remove_window(cx);
            }
            let mut visual = VisualTestContext::from_window(window, cx);
            visual.update(|window, _| window.activate_window());
            let before = mains(&browser.host);
            visual.simulate_keystrokes(if mac { "cmd-n" } else { "ctrl-n" });
            visual.run_until_parked();
            assert_eq!(
                mains(&browser.host),
                before + 1,
                "{kind:?}, browser {with_browser}"
            );
            browser.host.take_calls();
            visual.update(|window, _| window.activate_window());
            visual.simulate_keystrokes(if mac { "cmd-," } else { "ctrl-," });
            visual.run_until_parked();
            let calls = browser.host.take_calls();
            assert!(
                calls.contains(&HostCall::Utility(UtilityWindowKind::Settings)),
                "{kind:?}, browser {with_browser}: {calls:?}"
            );
        }
        window
            .update(cx, |_, window, _| window.remove_window())
            .expect("still open");
    }
}

#[gpui::test]
fn only_quit_works_in_welcome_until_setup_is_finished(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let welcome = open(UtilityWindowKind::Onboarding, &browser.host, cx);
    browser.remove_window(cx);
    let before = mains(&browser.host);
    for (command, id, _) in every_press() {
        if command == Command::CloseWindow {
            continue;
        }
        browser.host.take_calls();
        press(welcome, &id, cx);
        let calls = browser.host.take_calls();
        let sent = calls
            .iter()
            .filter(|call| matches!(call, HostCall::AppCommand { .. } | HostCall::Utility(_)))
            .count();
        assert_eq!(
            sent,
            usize::from(command == Command::Quit),
            "{id}: {calls:?}"
        );
    }
    assert_eq!(mains(&browser.host), before);
}
