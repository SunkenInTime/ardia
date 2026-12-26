use std::collections::BTreeMap;
use std::sync::Arc;

use ardia_state::TabId;
use ardia_state::commands::Command;
use ardia_state::model::Orientation;
use ardia_state::windows::WindowKind;
use gpui::accesskit::Role;
use gpui::{Focusable as _, TestAppContext};

use super::a11y_scenes::tree;
use super::support::{AnyWindow as _, Browser, SteppedClock, handle_of};
use crate::host_data::ExtensionPopupView;
use crate::keybindings::RunCommand;
use crate::mock::MockUiHost;
use crate::{OpenWindowTarget, UiHost, open_little_ardia_window};

fn popup() -> ExtensionPopupView {
    ExtensionPopupView {
        extension_id: "a".into(),
        anchor: None,
        name: "Alpha".into(),
        view: Some(handle_of(0x5000)),
        size: (300.0, 200.0),
        content_scale: None,
        sized: true,
    }
}

fn browser_on_a_page(cx: &mut TestAppContext, with_popup: bool) -> Browser {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://panels.example/page");
    if with_popup {
        browser
            .host
            .set_extension_popup(browser.window.clone(), Some(popup()));
        cx.run_until_parked();
    }
    browser
}

fn popup_open(browser: &Browser) -> bool {
    browser.host.extension_popup(&browser.window).is_some()
}

fn keys_are_in(browser: &Browser, cx: &mut TestAppContext) -> &'static str {
    browser.update(cx, |view, window, cx| {
        if view.find_input.focus_handle(cx).is_focused(window) {
            "find"
        } else if view.rename_input.focus_handle(cx).is_focused(window) {
            "rename"
        } else if view.focus.is_focused(window) {
            "window"
        } else if window.focused(cx).is_none() {
            "nothing"
        } else {
            "another field"
        }
    })
}

fn opens_its_panel_without_the_popup(cx: &mut TestAppContext, command: Command) {
    let _clock = SteppedClock::start();
    let browser = browser_on_a_page(cx, false);
    browser.run(cx, command.id());
    let keys = keys_are_in(&browser, cx);
    forget_panels(&browser, cx);
    browser.remove_window(cx);

    let browser = browser_on_a_page(cx, true);
    assert!(popup_open(&browser));
    browser.run(cx, command.id());
    assert!(
        !popup_open(&browser),
        "{command:?} opens its panel and leaves the extension's popup on screen"
    );
    assert_eq!(
        keys_are_in(&browser, cx),
        keys,
        "{command:?} gives the keys to the same place as without a popup"
    );
}

fn forget_panels(browser: &Browser, cx: &mut TestAppContext) {
    let key = browser.window.as_str();
    crate::sidebar::search_tabs::close(key);
    crate::sidebar::icon_picker::close(key);
    crate::sidebar::tab_switcher::cancel(key);
    cx.update(crate::onboarding::tour::end);
}

macro_rules! panel_commands {
    ($($test:ident => $command:ident,)+) => {
        const PANEL_COMMANDS: &[Command] = &[$(Command::$command),+];
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                opens_its_panel_without_the_popup(cx, Command::$command);
            }
        )+
    };
}

panel_commands! {
    find_closes_the_popup => FindInPage,
    find_and_replace_closes_the_popup => FindAndReplace,
    find_next_closes_the_popup => FindNext,
    find_previous_closes_the_popup => FindPrevious,
    the_bookmark_dialog_closes_the_popup => BookmarkPage,
    the_bookmark_all_tabs_dialog_closes_the_popup => BookmarkAllTabs,
    the_icon_picker_closes_the_popup => ChangeTabIcon,
    renaming_a_new_group_closes_the_popup => NewGroupWithTabs,
    renaming_a_tab_closes_the_popup => RenameTab,
    the_new_profile_dialog_closes_the_popup => NewProfile,
    the_profile_menu_closes_the_popup => OpenProfileMenu,
    the_pin_extensions_dialog_closes_the_popup => PinExtensions,
    tab_search_closes_the_popup => SearchTabs,
    the_tab_switcher_closes_the_popup => TabSwitcher,
    the_tool_tour_closes_the_popup => ToolTour,
}

fn fields_and_choices(cx: &mut TestAppContext, browser: &Browser) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for node in tree(cx, browser.handle.into()) {
        if matches!(
            node.role,
            Role::TextInput
                | Role::MenuItem
                | Role::ListBoxOption
                | Role::RadioButton
                | Role::Dialog
                | Role::AlertDialog
        ) {
            *found
                .entry(format!("{:?} {}", node.role, node.label))
                .or_default() += 1;
        }
    }
    found
}

const SHARDS: usize = 8;

fn every_other_command_keeps_the_popup(cx: &mut TestAppContext, shard: usize) {
    let _clock = SteppedClock::start();
    for command in Command::ALL
        .iter()
        .copied()
        .enumerate()
        .filter(|(index, _)| index % SHARDS == shard)
        .map(|(_, command)| command)
    {
        if PANEL_COMMANDS.contains(&command)
            || command.refusal().is_some()
            || matches!(
                command,
                Command::CloseWindow
                    | Command::Hide
                    | Command::HideOthers
                    | Command::ShowAll
                    | Command::Minimize
                    | Command::Zoom
                    | Command::ToggleFullScreen
            )
        {
            continue;
        }
        let browser = browser_on_a_page(cx, true);
        let tab = browser.active();
        let before = fields_and_choices(cx, &browser);
        browser.run(cx, command.id());
        let state = browser.state();
        let stays = state.window(browser.window.as_str()).is_some_and(|shown| {
            shown.active_tab() == Some(&tab)
                && !shown.chrome.command_bar.open
                && shown.chrome.popover.is_none()
        });
        if stays {
            assert!(
                popup_open(&browser),
                "{command:?} opens nothing here, so the extension's popup stays"
            );
            let new: Vec<_> = fields_and_choices(cx, &browser)
                .into_iter()
                .filter(|(field, count)| before.get(field).copied().unwrap_or(0) < *count)
                .collect();
            assert!(
                new.is_empty(),
                "{command:?} opens a panel over the extension's popup, so open_panels must know it: {new:?}"
            );
        }
        forget_panels(&browser, cx);
        browser.remove_window(cx);
    }
}

macro_rules! other_command_shards {
    ($($test:ident => $shard:literal,)+) => {
        const SHARDS_TESTED: &[usize] = &[$($shard),+];
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                every_other_command_keeps_the_popup(cx, $shard);
            }
        )+
    };
}

other_command_shards! {
    other_commands_in_shard_0_keep_the_popup => 0,
    other_commands_in_shard_1_keep_the_popup => 1,
    other_commands_in_shard_2_keep_the_popup => 2,
    other_commands_in_shard_3_keep_the_popup => 3,
    other_commands_in_shard_4_keep_the_popup => 4,
    other_commands_in_shard_5_keep_the_popup => 5,
    other_commands_in_shard_6_keep_the_popup => 6,
    other_commands_in_shard_7_keep_the_popup => 7,
}

#[test]
fn the_other_command_shards_cover_every_command() {
    assert_eq!(SHARDS_TESTED, (0..SHARDS).collect::<Vec<_>>().as_slice());
}

fn aim(browser: &Browser, cx: &mut TestAppContext, command: Command, tab: &TabId) {
    browser
        .host
        .set_extension_popup(browser.window.clone(), Some(popup()));
    cx.run_until_parked();
    let id = format!("{}:{}", command.id(), tab.as_str());
    browser.update(cx, |view, window, cx| view.run_command(&id, window, cx));
    cx.run_until_parked();
}

const AIMED_FINDS: [Command; 3] = [
    Command::FindInPage,
    Command::FindAndReplace,
    Command::UseSelectionForFind,
];

#[gpui::test]
fn finding_in_the_other_split_pane_closes_the_popup(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for command in AIMED_FINDS {
        for active_pane_finds in [false, true] {
            let case = format!("{command:?}, find open in the active pane: {active_pane_finds}");
            let browser = browser_on_a_page(cx, false);
            let first = browser.active();
            let second = browser.new_tab(cx, "https://panels.example/other");
            browser.split_tabs(
                cx,
                vec![first.clone(), second.clone()],
                Orientation::Horizontal,
            );
            browser.settle_split_motion(cx);
            let active = browser.active();
            let other = if active == first { second } else { first };
            let finds = |tab: &TabId| {
                let state = browser.state();
                state.tab(tab.as_str()).expect("the pane").live.find.open
            };
            browser.host.set_live_selection(other.clone(), "picked");
            if active_pane_finds {
                browser.run(cx, Command::FindInPage.id());
            }
            aim(&browser, cx, command, &other);
            assert_eq!(browser.active(), active, "{case}");
            assert_eq!(finds(&active), active_pane_finds, "{case}");
            assert!(finds(&other), "{case}");
            assert!(!popup_open(&browser), "{case}");
            aim(&browser, cx, command, &other);
            assert!(popup_open(&browser), "{case}: nothing new opened");
            browser.remove_window(cx);
        }
    }
}

#[gpui::test]
fn finding_in_a_tab_that_isnt_shown_keeps_the_popup(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for command in AIMED_FINDS {
        let browser = browser_on_a_page(cx, false);
        let hidden = browser.active();
        browser.new_tab(cx, "https://panels.example/front");
        browser.host.set_live_selection(hidden.clone(), "picked");
        aim(&browser, cx, command, &hidden);
        let state = browser.state();
        let tab = state.tab(hidden.as_str()).expect("the hidden tab");
        assert!(tab.live.find.open, "{command:?}");
        assert!(popup_open(&browser), "{command:?}");
        browser.remove_window(cx);
    }
}

#[gpui::test]
fn finding_in_little_ardia_closes_the_popup(cx: &mut TestAppContext) {
    for command in [
        Command::FindInPage,
        Command::FindAndReplace,
        Command::FindNext,
        Command::FindPrevious,
    ] {
        cx.update(crate::bind_global_keybindings);
        let host = MockUiHost::fresh();
        let window = host
            .open_window(WindowKind::LittleArdia, Some("https://panels.example/page"))
            .expect("a little window");
        let shared: Arc<dyn UiHost> = host.clone();
        let target = OpenWindowTarget {
            window_id: window.clone(),
            ..OpenWindowTarget::default()
        };
        let handle = cx
            .update(|cx| open_little_ardia_window(shared, target, cx))
            .expect("little ardia opens");
        handle.with_view(cx, |_, window, _| window.activate_window());
        host.set_extension_popup(window.clone(), Some(popup()));
        cx.run_until_parked();
        handle.with_view(cx, |_, window, cx| {
            window.dispatch_action(Box::new(RunCommand::new(command.id())), cx);
        });
        cx.run_until_parked();
        let state = host.store().snapshot();
        assert!(
            state
                .active_tab(window.as_str())
                .is_some_and(|tab| tab.live.find.open),
            "{command:?}"
        );
        assert!(host.extension_popup(&window).is_none(), "{command:?}");
    }
}
