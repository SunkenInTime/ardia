use gpui::{AppContext as _, TestAppContext, WindowHandle};
use state::commands::Command;
use state::model::{TabLayout, TabPin};
use state::settings::SettingsPatch;
use state::windows::{NewTabTarget, WindowKind};
use state::{Action, ProfileId, TabId};

use super::support::{Browser, apply_settings as settings, settings_window};
use crate::host::{DevToolsPanel, UtilityWindowKind};
use crate::keybindings::RunCommand;
use crate::mock::HostCall;
use crate::msg::RenameTarget;
use crate::settings::SettingsWindowView;
use crate::window::command_home::{CommandHome, home, opens_its_own_window};

fn run(browser: &Browser, cx: &mut TestAppContext, id: &str) {
    browser.update(cx, |view, window, cx| view.run_command(id, window, cx));
    cx.run_until_parked();
}

fn app_commands_sent(browser: &Browser) -> Vec<String> {
    app_commands_in(browser.host.take_calls())
}

fn app_commands_in(calls: Vec<HostCall>) -> Vec<String> {
    calls
        .into_iter()
        .filter_map(|call| match call {
            HostCall::AppCommand { command, .. } => Some(command),
            _ => None,
        })
        .collect()
}

const COMMAND_SHARDS: usize = 8;

fn commands_in_shard(shard: usize) -> impl Iterator<Item = Command> {
    Command::ALL
        .iter()
        .copied()
        .enumerate()
        .filter(move |(index, _)| index % COMMAND_SHARDS == shard)
        .map(|(_, command)| command)
}

macro_rules! command_home_shards {
    ($($test:ident => $shard:literal,)+) => {
        const SHARDS_TESTED: &[usize] = &[$($shard),+];
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                assert_commands_run_where_their_home_says(cx, $shard);
            }
        )+
    };
}

command_home_shards! {
    every_command_in_shard_0_runs_where_its_home_says => 0,
    every_command_in_shard_1_runs_where_its_home_says => 1,
    every_command_in_shard_2_runs_where_its_home_says => 2,
    every_command_in_shard_3_runs_where_its_home_says => 3,
    every_command_in_shard_4_runs_where_its_home_says => 4,
    every_command_in_shard_5_runs_where_its_home_says => 5,
    every_command_in_shard_6_runs_where_its_home_says => 6,
    every_command_in_shard_7_runs_where_its_home_says => 7,
}

#[test]
fn the_command_home_shards_cover_every_command_once() {
    assert_eq!(
        SHARDS_TESTED,
        (0..COMMAND_SHARDS).collect::<Vec<_>>().as_slice()
    );
    let swept: usize = SHARDS_TESTED
        .iter()
        .map(|&shard| commands_in_shard(shard).count())
        .sum();
    assert_eq!(swept, Command::ALL.len());
}

fn assert_commands_run_where_their_home_says(cx: &mut TestAppContext, shard: usize) {
    let mut wrong = Vec::new();
    for command in commands_in_shard(shard) {
        if matches!(
            command,
            Command::CloseWindow
                | Command::Hide
                | Command::HideOthers
                | Command::ShowAll
                | Command::Minimize
                | Command::Zoom
                | Command::ToggleFullScreen
        ) || command.refusal().is_some()
        {
            continue;
        }
        let browser = Browser::open(cx);
        browser.new_tab(cx, "https://routes.example/page");
        browser.host.take_calls();
        let windows = browser.state().windows.len();
        let id = command.id();
        run(&browser, cx, id);
        let calls = browser.host.take_calls();
        let opened = browser.state().windows.len() > windows
            || calls.iter().any(|call| {
                matches!(call, HostCall::Utility(kind) if *kind != UtilityWindowKind::Settings)
            });
        assert!(
            !opened || opens_its_own_window(command),
            "{command:?} opens a window, so opens_its_own_window must list it"
        );
        let forwarded = app_commands_in(calls).iter().any(|sent| sent == id);
        if forwarded != (home(command) == CommandHome::App) {
            wrong.push((id, home(command), forwarded));
        }
    }
    assert!(
        wrong.is_empty(),
        "commands whose window handling disagrees with their home: {wrong:?}"
    );
}

#[gpui::test]
fn each_platform_refuses_its_missing_commands_with_a_reason_and_no_effect(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://routes.example/page");
    for platform in crate::platform::Platform::ALL {
        cx.update(|cx| crate::platform::set(platform, cx));
        for command in Command::ALL {
            let Some(reason) = command.refusal_on(platform) else {
                continue;
            };
            let before = browser.state();
            browser.host.take_calls();
            run(&browser, cx, command.id());
            let after = browser.state();
            let toasts = |state: &state::BrowserState| {
                state
                    .window(browser.window.as_str())
                    .map(|w| w.chrome.toasts.clone())
                    .unwrap_or_default()
            };
            assert_eq!(
                toasts(&after).back().map(|toast| toast.message.clone()),
                Some(crate::i18n::t(reason).to_owned()),
                "{platform:?} {}",
                command.id()
            );
            assert_eq!(app_commands_sent(&browser), Vec::<String>::new());
            assert_eq!(after.settings, before.settings, "{platform:?} {command:?}");
            assert_eq!(after.tabs, before.tabs, "{platform:?} {command:?}");
        }
    }
}

#[gpui::test]
fn app_commands_from_the_keyboard_reach_the_app(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://routes.example/page");
    browser.host.take_calls();
    for id in [
        "caretBrowsing",
        "emailPageLocation",
        "taskManager",
        "releaseNotes",
        "copyDiagnostics",
        "std:miniaturizeAll:",
        "std:arrangeWindowsInFront:",
    ] {
        run(&browser, cx, id);
        assert_eq!(app_commands_sent(&browser), vec![id.to_owned()], "{id}");
    }
}

fn run_in_settings(
    settings: WindowHandle<SettingsWindowView>,
    cx: &mut TestAppContext,
    id: &'static str,
) {
    settings
        .update(cx, |_, window, cx| {
            window.activate_window();
            window.dispatch_action(Box::new(RunCommand::new(id)), cx);
        })
        .expect("settings are open");
    cx.run_until_parked();
}

const COMMANDS_WITH_THEIR_OWN_WINDOW: [Command; 8] = [
    Command::NewWindow,
    Command::NewIncognitoWindow,
    Command::NewLittleArdia,
    Command::SearchWithLittleArdia,
    Command::ReopenClosedWindow,
    Command::ImportBrowserData,
    Command::ShowOnboarding,
    Command::PluginInspector,
];

#[gpui::test]
fn a_command_with_its_own_window_run_from_settings_leaves_the_browser_window_behind(
    cx: &mut TestAppContext,
) {
    for command in COMMANDS_WITH_THEIR_OWN_WINDOW {
        let browser = Browser::open(cx);
        let settings = settings_window(cx, browser.host.clone());
        cx.run_until_parked();
        run_in_settings(settings, cx, "reload");
        assert_eq!(
            cx.update(|cx| cx.active_window()),
            Some(browser.handle.into()),
            "a command for the page still brings its window forward"
        );
        run_in_settings(settings, cx, command.id());
        assert_eq!(
            cx.update(|cx| cx.active_window()),
            Some(settings.into()),
            "{command:?}"
        );
    }
}

#[gpui::test]
fn the_console_and_inspect_shortcuts_open_their_devtools_panel(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.new_tab(cx, "https://routes.example/page");
    browser.host.take_calls();
    for (id, panel) in [
        ("javaScriptConsole", Some(DevToolsPanel::Console)),
        ("inspectElements", Some(DevToolsPanel::Inspect)),
        ("toggleDevTools", None),
    ] {
        run(&browser, cx, id);
        let calls = browser.host.take_calls();
        let expected = match panel {
            Some(panel) => HostCall::DevToolsPanel(tab.clone(), panel),
            None => HostCall::DevTools(tab.clone()),
        };
        assert!(calls.contains(&expected), "{id}: {calls:?}");
    }
}

#[gpui::test]
fn jump_to_selection_asks_the_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.new_tab(cx, "https://routes.example/page");
    browser.host.take_calls();
    run(&browser, cx, "jumpToSelection");
    assert!(
        browser
            .host
            .take_calls()
            .contains(&HostCall::JumpToSelection(tab))
    );
}

fn work_profile(browser: &Browser, cx: &mut TestAppContext) -> ProfileId {
    let known = browser.state().profile_order.clone();
    browser.create_profile(cx, "Work", None);
    let state = browser.state();
    let work = state.profile_order.iter().find(|p| !known.contains(p));
    work.cloned().expect("a work profile")
}

fn opened_by(browser: &Browser, cx: &mut TestAppContext, id: &str) -> Vec<(WindowKind, ProfileId)> {
    let before = browser.state();
    run(browser, cx, id);
    let state = browser.state();
    let opened = state
        .windows
        .values()
        .filter(|w| before.window(w.id.as_str()).is_none());
    opened.map(|w| (w.kind, w.profile_id.clone())).collect()
}

const COMMANDS_WITH_A_PROFILE: [Command; 4] = [
    Command::MoveTabToProfile,
    Command::NewLittleArdia,
    Command::NewWindow,
    Command::SwitchProfile,
];

#[gpui::test]
fn a_chosen_profile_wins_over_the_front_windows_own(cx: &mut TestAppContext) {
    for command in COMMANDS_WITH_A_PROFILE {
        let browser = Browser::open(cx);
        let tab = browser.new_tab(cx, "https://routes.example/page");
        let own = browser.profile();
        let work = work_profile(&browser, cx);
        assert_eq!(browser.profile(), own, "the window stays in its profile");
        let opened = opened_by(&browser, cx, &format!("{}:{work}", command.id()));
        let state = browser.state();
        let landed = match command {
            Command::SwitchProfile => Some(browser.profile()),
            Command::MoveTabToProfile => state.tab(tab.as_str()).map(|t| t.profile_id.clone()),
            _ => opened.first().map(|(_, profile)| profile.clone()),
        };
        assert_eq!(landed, Some(work), "{command:?}");
    }
}

#[gpui::test]
fn little_ardia_opens_in_the_chosen_profile_or_else_the_front_windows(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let own = browser.profile();
    let work = work_profile(&browser, cx);
    let little = |profile: &ProfileId| vec![(WindowKind::LittleArdia, profile.clone())];
    let in_work = format!("newLittleArdia:{work}");
    opened_by(&browser, cx, &format!("newWindow:{work}"));
    assert_eq!(browser.state().last_active_profile(), work);
    assert_eq!(opened_by(&browser, cx, "newLittleArdia"), little(&own));
    assert_eq!(opened_by(&browser, cx, "newLittleArdia:gone"), little(&own));
    assert_eq!(opened_by(&browser, cx, &in_work), little(&work));
    browser.switch_profile(cx, &work);
    let in_personal = format!("newLittleArdia:{own}");
    assert_eq!(opened_by(&browser, cx, &in_personal), little(&own));

    let private = Browser::open_kind(cx, WindowKind::Incognito, |_| {});
    let work = work_profile(&private, cx);
    let in_work = format!("newLittleArdia:{work}");
    assert_eq!(opened_by(&private, cx, &in_work), little(&work));
}

#[gpui::test]
fn a_new_window_in_any_profile_opens_the_new_tab_page_address(cx: &mut TestAppContext) {
    let start = "https://start.example/";
    let browser = Browser::open(cx);
    let own = browser.profile();
    let work = work_profile(&browser, cx);
    browser.patch(cx, SettingsPatch::new().set("newTabUrl", start));
    for (id, profile) in [
        ("newWindow".to_owned(), &own),
        (format!("newWindow:{own}"), &own),
        (format!("newWindow:{work}"), &work),
    ] {
        let before = browser.state();
        let opened = opened_by(&browser, cx, &id);
        assert_eq!(opened, [(WindowKind::Main, profile.clone())], "{id}");
        let state = browser.state();
        let fresh = state
            .tabs
            .values()
            .filter(|t| before.tab(t.id.as_str()).is_none());
        let pages: Vec<_> = fresh.map(|t| (t.url.as_str(), &t.profile_id)).collect();
        assert_eq!(pages, [(start, profile)], "{id}");
    }
}

#[gpui::test]
fn move_to_profile_from_the_menu_moves_the_tab(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.new_tab(cx, "https://routes.example/page");
    let work = work_profile(&browser, cx);
    browser.set_popover(
        cx,
        Some(state::windows::Popover::Custom(format!(
            "command:moveTabToProfile:{work}"
        ))),
    );
    let moved = browser
        .state()
        .tab(tab.as_str())
        .map(|t| t.profile_id.clone());
    assert_eq!(moved, Some(work));
}

#[gpui::test]
fn move_to_window_runs_in_the_window(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.new_tab(cx, "https://routes.example/page");
    run(&browser, cx, "moveTabToWindow:new");
    let home_window = browser
        .state()
        .tab(tab.as_str())
        .map(|t| t.window_id.clone());
    assert!(home_window.is_some_and(|w| w != browser.window));
}

fn selected_pair(browser: &Browser, cx: &mut TestAppContext) -> (TabId, TabId, TabId) {
    let tile = browser.new_tab(cx, "https://tile.example/");
    browser.set_pin(cx, &tile, Some(TabPin::TILE));
    let a = browser.new_tab(cx, "https://a.example/");
    let b = browser.new_tab(cx, "https://b.example/");
    browser.select_tabs(cx, vec![tile.clone(), a.clone(), b.clone()]);
    (tile, a, b)
}

#[gpui::test]
fn a_new_group_with_tabs_leaves_tiles_out_and_starts_renaming(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (tile, a, b) = selected_pair(&browser, cx);
    run(&browser, cx, "newGroupWithTabs");
    let state = browser.state();
    let group = state.group_of(a.as_str()).cloned().expect("a is grouped");
    assert_eq!(group.name, "", "the old app's groups start unnamed");
    assert!(group.tab_ids.contains(&b));
    assert!(!group.tab_ids.contains(&tile));
    assert_eq!(
        state.tab(tile.as_str()).and_then(|t| t.pin.clone()),
        Some(TabPin::TILE)
    );
    assert!(
        state
            .window(browser.window.as_str())
            .is_some_and(|w| w.chrome.selection.is_empty())
    );
    let renaming = browser.view(cx, |view| view.ui.rename.clone());
    assert_eq!(renaming, Some(RenameTarget::Group(group.id.clone())));
}

#[gpui::test]
fn a_new_group_with_tabs_in_the_top_strip_skips_the_inline_rename(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.act(
        cx,
        Action::SetTabLayout {
            window: None,
            layout: TabLayout::Top,
        },
    );
    let (_, a, _) = selected_pair(&browser, cx);
    run(&browser, cx, "newGroupWithTabs");
    assert!(browser.state().group_of(a.as_str()).is_some());
    assert_eq!(browser.view(cx, |view| view.ui.rename.clone()), None);
}

#[gpui::test]
fn new_tab_in_group_opens_the_new_tab_bar_aimed_at_the_group(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let a = browser.new_tab(cx, "https://a.example/");
    browser.group_tabs(cx, vec![a.clone()], "Reading", false);
    let group = browser
        .state()
        .group_of(a.as_str())
        .map(|g| g.id.clone())
        .expect("a group");
    settings(
        &browser,
        cx,
        SettingsPatch::new().set("newTabOpens", "commandBar"),
    );
    let tabs = browser.tab_count();
    run(&browser, cx, "newTabInGroup");
    assert_eq!(browser.tab_count(), tabs, "the bar opens before any tab");
    let bar = browser
        .state()
        .window(browser.window.as_str())
        .map(|w| w.chrome.command_bar.clone())
        .expect("a window");
    assert!(bar.open);
    assert_eq!(bar.new_tab, Some(NewTabTarget::Group(group)));
    run(&browser, cx, "newTabInGroup");
    let open = browser
        .state()
        .window(browser.window.as_str())
        .is_some_and(|w| w.chrome.command_bar.open);
    assert!(!open, "the shortcut toggles the bar closed again");
}

fn new_tab_enter() -> &'static str {
    if state::shortcuts::Platform::current().is_mac() {
        "cmd-enter"
    } else {
        "alt-enter"
    }
}

fn folder_with_a_current_tab(
    browser: &Browser,
    cx: &mut TestAppContext,
    opens: &str,
) -> (TabId, state::GroupId) {
    settings(
        browser,
        cx,
        SettingsPatch::new()
            .set("newTabOpens", opens)
            .set("newTabPosition", "nextToCurrent"),
    );
    let a = browser.new_tab(cx, "https://a.example/");
    let b = browser.new_tab(cx, "https://b.example/");
    browser.group_tabs(cx, vec![a.clone(), b], "Reading", false);
    browser.activate_tab(cx, &a);
    let state = browser.state();
    let group = state.group_of(a.as_str()).expect("a folder").id.clone();
    (a, group)
}

fn sits_below_in_the_folder(browser: &Browser, current: &TabId, group: &state::GroupId) {
    let new = browser.active();
    let state = browser.state();
    let tabs = &state.windows[&browser.window].tab_ids;
    let at = tabs.iter().position(|t| t == current).expect("listed");
    assert_eq!(tabs.get(at + 1), Some(&new));
    assert_eq!(state.group_of(new.as_str()).map(|g| &g.id), Some(group));
}

#[gpui::test]
fn new_tab_below_the_current_tab_opens_inside_its_folder(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (current, group) = folder_with_a_current_tab(&browser, cx, "page");
    browser.keys(cx, "cmd-t");
    sits_below_in_the_folder(&browser, &current, &group);
}

#[gpui::test]
fn a_new_tab_bar_pick_below_the_current_tab_opens_inside_its_folder(cx: &mut TestAppContext) {
    for keys in ["enter", new_tab_enter()] {
        let browser = Browser::open(cx);
        let (current, group) = folder_with_a_current_tab(&browser, cx, "commandBar");
        browser.keys(cx, "cmd-t");
        browser.typed(cx, "https://picked.example/");
        browser.keys(cx, keys);
        assert_ne!(browser.active(), current, "{keys}");
        sits_below_in_the_folder(&browser, &current, &group);
    }
}

#[gpui::test]
fn a_second_tab_from_a_blank_new_tab_opens_inside_the_same_folder(cx: &mut TestAppContext) {
    for opens in ["page", "commandBar"] {
        let browser = Browser::open(cx);
        let (_, group) = folder_with_a_current_tab(&browser, cx, "page");
        browser.keys(cx, "cmd-t");
        let blank = browser.active();
        if opens == "commandBar" {
            settings(&browser, cx, SettingsPatch::new().set("newTabOpens", opens));
            browser.keys(cx, "cmd-t");
        }
        browser.typed(cx, "https://second.example/");
        browser.keys(cx, new_tab_enter());
        assert_ne!(browser.active(), blank, "{opens}");
        sits_below_in_the_folder(&browser, &blank, &group);
    }
}

#[gpui::test]
fn a_new_tab_asked_for_from_the_address_field_stays_out_of_the_folder(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (current, _) = folder_with_a_current_tab(&browser, cx, "commandBar");
    browser.keys(cx, "cmd-l");
    browser.typed(cx, "https://typed.example/");
    browser.keys(cx, new_tab_enter());
    let new = browser.active();
    assert_ne!(new, current);
    assert!(browser.state().group_of(new.as_str()).is_none());
}

#[gpui::test]
fn the_quit_shortcut_tells_the_host_whether_its_key_is_held(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let host = crate::mock::MockUiHost::fresh();
    let (little, _) = super::little_ardia_counts::little_ardia(cx, &host, false);
    cx.run_until_parked();
    let quit = || {
        Box::new(crate::keybindings::RunReservedCommand::new(
            Command::Quit.id().to_owned(),
        ))
    };
    for (held, sent) in [(false, "quit:shortcut"), (true, "quit:heldShortcut")] {
        browser.host.take_calls();
        host.take_calls();
        gpui::note_key_repeats(held);
        browser.update(cx, |_, window, cx| window.dispatch_action(quit(), cx));
        cx.update_window(little.into(), |_, window, cx| {
            window.dispatch_action(quit(), cx)
        })
        .expect("Little Ardia is open");
        cx.run_until_parked();
        gpui::note_key_repeats(false);
        assert_eq!(app_commands_sent(&browser), [sent]);
        assert_eq!(app_commands_in(host.take_calls()), [sent], "Little Ardia");
    }
    run(&browser, cx, Command::Quit.id());
    assert_eq!(
        app_commands_sent(&browser),
        [Command::Quit.id()],
        "Quit from a menu or the command bar stays the plain command, which asks with a dialog"
    );
}
