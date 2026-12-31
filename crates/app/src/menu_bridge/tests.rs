use super::*;

#[test]
fn check_for_updates_from_the_menu_reaches_the_updater() {
    let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-updates"),
    ));
    let engine: std::sync::Arc<dyn engine::BrowserEngine> =
        std::sync::Arc::new(engine::MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(
        store,
        engine,
        crate::CoordinatorConfig {
            background: true,
            scratch: true,
            ..crate::CoordinatorConfig::default()
        },
    );
    assert!(matches!(
        app.run_command("checkForUpdates", None),
        Ok(CommandOutcome::Ran)
    ));
}

#[test]
fn menu_zoom_runs_in_the_window_so_the_zoom_bubble_shows() {
    let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-zoom"),
    ));
    let engine: std::sync::Arc<dyn engine::BrowserEngine> =
        std::sync::Arc::new(engine::MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.start();
    app.pump();
    let window = app.focused_window().expect("a window");
    app.dispatch_action(Action::NewTab {
        window: window.clone(),
        tab: state::NewTab {
            url: Some("https://zoom.example/".into()),
            ..state::NewTab::default()
        },
    })
    .expect("a page");
    app.pump();
    for command in ["zoomIn", "zoomOut", "zoomReset"] {
        assert!(
            matches!(app.run_command(command, None), Ok(CommandOutcome::ForUi)),
            "{command} from the menu goes to the window, as the old app's zoomStep reported a user zoom"
        );
        let shown = app
            .store()
            .snapshot()
            .window(window.as_str())
            .and_then(|w| w.chrome.popover.clone());
        assert_eq!(shown, Some(Popover::Custom(format!("command:{command}"))));
        app.dispatch_action(Action::SetPopover {
            window: window.clone(),
            popover: None,
        })
        .expect("cleared");
    }
}

#[test]
fn profiles_cycle_in_both_directions() {
    let mut state = BrowserState::from_session(
        state::persistence::session::SessionData::fresh(Default::default()),
        1,
    );
    let ids = state::ids::IdGen::with_launch("menu");
    state
        .apply(
            Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            },
            2,
            &ids,
        )
        .unwrap();
    let first = state.profile_order[0].clone();
    let second = state.profile_order[1].clone();
    assert_eq!(profile_neighbor(&state, &first, 1), Some(second.clone()));
    assert_eq!(profile_neighbor(&state, &first, -1), Some(second.clone()));
    assert_eq!(profile_neighbor(&state, &second, 1), Some(first));
}

#[test]
fn history_lists_the_tab_whose_close_switched_the_window_to_another_profile() {
    let mut state = BrowserState::from_session(
        state::persistence::session::SessionData::fresh(Default::default()),
        1,
    );
    let ids = state::ids::IdGen::with_launch("menu-switch");
    let mut now = 1;
    let mut act = |state: &mut BrowserState, action: Action| {
        now += 1_000;
        state.apply(action, now, &ids).expect("the action applies")
    };
    let window = act(
        &mut state,
        Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        },
    )
    .window
    .expect("a window");
    let personal = state.windows[&window].profile_id.clone();
    act(
        &mut state,
        Action::NewTab {
            window: window.clone(),
            tab: state::NewTab {
                url: Some("https://personal.example/".into()),
                ..state::NewTab::default()
            },
        },
    );
    let work = act(
        &mut state,
        Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        },
    )
    .profile
    .expect("a profile");
    act(
        &mut state,
        Action::SwitchProfile {
            window: window.clone(),
            profile: work,
        },
    );
    act(
        &mut state,
        Action::NewTab {
            window: window.clone(),
            tab: state::NewTab {
                url: Some("https://video.example/".into()),
                ..state::NewTab::default()
            },
        },
    );
    let grouped: Vec<TabId> = ["https://one.example/", "https://two.example/"]
        .into_iter()
        .filter_map(|url| {
            act(
                &mut state,
                Action::NewTab {
                    window: window.clone(),
                    tab: state::NewTab {
                        url: Some(url.into()),
                        ..state::NewTab::default()
                    },
                },
            )
            .tab
        })
        .collect();
    act(
        &mut state,
        Action::CreateGroup {
            tabs: grouped,
            name: "Trip".into(),
        },
    );
    let group = state
        .groups
        .values()
        .find(|g| g.window_id == window)
        .map(|g| g.id.clone())
        .expect("a group");
    act(&mut state, Action::CloseGroup { group });
    let work_tabs: Vec<TabId> = state
        .view_tabs(window.as_str(), None)
        .iter()
        .map(|t| t.id.clone())
        .collect();
    act(
        &mut state,
        Action::CloseTabs {
            tabs: work_tabs,
            last_closes_window: true,
        },
    );
    assert_eq!(state.windows[&window].profile_id, personal);
    let video = state
        .closed
        .tabs
        .iter()
        .find(|c| c.tab.url == "https://video.example/")
        .map(|c| c.id.clone())
        .expect("the closed video");
    assert!(
        recently_closed_in(&state, Some(&window))
            .iter()
            .any(|(id, _)| *id == video)
    );
    let trip = state
        .closed
        .groups
        .iter()
        .find(|g| g.group.name == "Trip")
        .map(|g| g.id.clone())
        .expect("the closed group");
    assert!(
        recently_closed_groups_in(&state, Some(&window))
            .iter()
            .any(|(id, _)| *id == trip),
        "History's closed groups offer what ⇧⌘T and Clear see"
    );
}

pub(crate) fn routed_app() -> std::sync::Arc<crate::AppCoordinator> {
    let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-routes"),
    ));
    let engine: std::sync::Arc<dyn engine::BrowserEngine> =
        std::sync::Arc::new(engine::MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(
        store,
        engine,
        crate::CoordinatorConfig {
            background: true,
            scratch: true,
            ..crate::CoordinatorConfig::default()
        },
    );
    app.start();
    app.pump();
    let window = app.focused_window().expect("a window");
    app.dispatch_action(Action::NewTab {
        window,
        tab: state::NewTab {
            url: Some("https://routes.example/".into()),
            ..state::NewTab::default()
        },
    })
    .expect("a page");
    app.pump();
    app
}

pub(crate) fn unrouted(result: &Result<CommandOutcome, String>) -> bool {
    matches!(result, Err(problem) if problem.ends_with("isn't a command") || problem.ends_with("has no handler here"))
}

#[test]
fn every_command_reaches_a_handler_and_app_commands_never_bounce_to_the_window() {
    use ui::window::command_home::{CommandHome, home};
    let app = routed_app();
    let mut dead = Vec::new();
    let mut bounced = Vec::new();
    for command in Command::ALL.iter().copied() {
        if matches!(command, Command::Quit) || home(command) == CommandHome::Platform {
            continue;
        }
        let id = command.id();
        let result = app.run_command(id, command.spec().variants.first().map(|v| v.arg));
        if let Some(reason) = command.refusal() {
            assert_eq!(result, Err(reason.to_owned()), "{id}");
            continue;
        }
        if unrouted(&result) {
            dead.push(id);
        }
        if home(command) == CommandHome::App && matches!(result, Ok(CommandOutcome::ForUi)) {
            bounced.push(id);
        }
        if let Some(window) = app.focused_window() {
            app.dispatch_quietly(Action::SetPopover {
                window,
                popover: None,
            });
        }
        app.pump();
    }
    assert!(dead.is_empty(), "commands with no handler: {dead:?}");
    assert!(
        bounced.is_empty(),
        "app commands sent back to the window, which would loop: {bounced:?}"
    );
}

fn close_every_window(app: &crate::AppCoordinator) {
    for window in app.store().snapshot().window_order.iter().cloned() {
        app.dispatch_action(Action::CloseWindow { window })
            .expect("closed");
    }
    app.pump();
    app.take_effects();
    assert!(app.store().snapshot().windows.is_empty());
}

const REFUSED_IN_A_TEST: [(Command, &str); 3] = [
    (
        Command::ReleaseNotes,
        "release notes aren't set for this build",
    ),
    (Command::VideoTour, "there's no video tour yet"),
    (
        Command::OpenFile,
        "a hidden or closing instance doesn't show the file picker",
    ),
];

#[test]
fn the_commands_said_to_run_without_a_window_are_the_ones_that_do() {
    use ui::window::command_home::{CommandHome, home, runs_without_a_window};
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = routed_app();
    let mut wrong = Vec::new();
    for command in Command::ALL.iter().copied().filter(|c| c.is_app_wide()) {
        if matches!(command, Command::Quit | Command::Undo | Command::Redo)
            || home(command) == CommandHome::Platform
            || command.refusal().is_some()
        {
            continue;
        }
        close_every_window(&app);
        let id = command.id();
        let newest = app
            .recently_closed()
            .first()
            .map(|(id, _)| id.as_str().to_owned());
        let arg = match command {
            Command::RestoreClosed => Some(newest.expect("a closed entry")),
            _ => command.spec().variants.first().map(|v| v.arg.to_owned()),
        };
        let result = app.run_command(id, arg.as_deref());
        let as_said = match &result {
            Ok(CommandOutcome::Ran) => runs_without_a_window(command),
            Ok(CommandOutcome::ForUi) => false,
            Err(problem) if runs_without_a_window(command) => {
                REFUSED_IN_A_TEST.contains(&(command, problem.as_str()))
            }
            Err(problem) => {
                problem.starts_with("there's no window") || problem.starts_with("there's no tab")
            }
        };
        if !as_said {
            wrong.push((id, result));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn every_utility_window_opens_windows_when_no_browser_window_is_left() {
    use ui::UiHost;
    use ui::UtilityWindowKind::{Import, Onboarding, PluginInspector, Settings};
    use ui::window::app_shortcuts::window_id;
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = routed_app();
    let press_in = |kind, id: &str| {
        close_every_window(&app);
        app.run_app_command(state::WindowId::new(window_id(kind)), id);
        app.store()
            .snapshot()
            .windows
            .values()
            .map(|window| window.kind)
            .collect::<Vec<_>>()
    };
    for kind in [Settings, Import, Onboarding, PluginInspector] {
        let press = |id: &str| press_in(kind, id);
        assert_eq!(press("newIncognitoWindow"), [WindowKind::Incognito]);
        assert_eq!(press("newLittleArdia"), [WindowKind::LittleArdia]);
        assert_eq!(press("reopenClosedWindow"), [WindowKind::Main]);
        assert_eq!(press("reopenClosedTab"), [WindowKind::Main]);
        app.take_effects();
        assert_eq!(press("searchWithLittleArdia"), []);
        assert!(
            app.take_effects()
                .iter()
                .any(|effect| matches!(effect, ShellEffect::ToggleLittleSearch { .. })),
            "{kind:?}"
        );
    }
}

#[gpui::test]
fn little_ardia_from_a_menu_comes_to_the_person_and_from_a_script_does_not(
    cx: &mut gpui::TestAppContext,
) {
    use ui::UiHost;
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-little"),
    ));
    let engine: std::sync::Arc<dyn engine::BrowserEngine> =
        std::sync::Arc::new(engine::MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.start();
    app.pump();
    let home = app.store().snapshot().profile_order[0].clone();
    app.dispatch_action(Action::CreateProfile {
        name: "Work".into(),
        color: None,
        icon: None,
    })
    .expect("a second profile");
    let work = app
        .store()
        .snapshot()
        .profile_order
        .iter()
        .find(|profile| **profile != home)
        .expect("a second profile")
        .clone();
    let handle: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    for behind in [false, true] {
        for arg in [None, Some(work.as_str())] {
            for menu in [true, false] {
                close_every_window(&app);
                if behind {
                    let main = app
                        .dispatch_action(Action::OpenWindow {
                            kind: WindowKind::Main,
                            profile: Some(home.clone()),
                            url: None,
                            frame: None,
                        })
                        .expect("a window")
                        .window
                        .expect("a window");
                    app.register_gpui_window(main, handle);
                }
                let ran = if menu {
                    app.run_menu_command("newLittleArdia", arg)
                } else {
                    app.run_command("newLittleArdia", arg)
                };
                let case = format!("menu {menu}, window open {behind}, profile {arg:?}: {ran:?}");
                assert!(matches!(ran, Ok(CommandOutcome::Ran)), "{case}");
                let state = app.store().snapshot();
                let little = state
                    .windows
                    .values()
                    .find(|window| window.kind == WindowKind::LittleArdia)
                    .expect("a Little Ardia window");
                let wanted = arg.unwrap_or(home.as_str());
                assert_eq!(little.profile_id.as_str(), wanted, "{case}");
                let opening = crate::little_handoff::take_opening(&little.id);
                assert_eq!(opening.summoned, menu, "{case}");
            }
        }
    }
}

#[test]
fn a_command_this_platform_refuses_says_why_on_every_route() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = routed_app();
    let listed = crate::control_tabs::commands_listing();
    let listed: Vec<&str> = listed
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|command| command["id"].as_str())
        .collect();
    let mut refused = 0;
    for command in Command::ALL.iter().copied() {
        let Some(reason) = command.refusal() else {
            continue;
        };
        refused += 1;
        let id = command.id();
        app.take_effects();
        assert_eq!(app.run_command(id, None), Err(reason.to_owned()), "{id}");
        assert_eq!(
            app.run_menu_command(id, None),
            Err(reason.to_owned()),
            "{id}"
        );
        assert!(app.take_effects().is_empty(), "{id} had an effect");
        assert!(!app.command_enabled(id, None), "{id}");
        assert!(!listed.contains(&id), "{id}");
        let answer = crate::control_methods::runnable_command(id).expect_err(id);
        assert_eq!(answer.code, "refused", "{id}");
        assert!(answer.message.contains(reason), "{id}: {}", answer.message);
        let launch = crate::config_settings::launch_action_problem(id).expect(id);
        assert!(launch.contains(reason), "{id}: {launch}");
    }
    assert!(refused > 0);
}

#[test]
fn copy_last_freeze_copies_what_was_recorded() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = routed_app();
    app.take_effects();
    assert_eq!(
        app.run_command("copyLastFreeze", None),
        Ok(CommandOutcome::Ran)
    );
    let copied = app
        .take_effects()
        .into_iter()
        .find_map(|effect| match effect {
            crate::coordinator::ShellEffect::Copy(text) => Some(text),
            _ => None,
        })
        .expect("copied text");
    let (version, report) = copied.split_once('\n').expect("a version, then a report");
    assert_eq!(
        version,
        format!("Ardia {}", crate::cli::current_app_version())
    );
    let whole = match report.split_once('\n') {
        Some((froze, fields)) => {
            froze.starts_with("The main thread froze for ")
                && froze.ends_with(" s ago")
                && serde_json::from_str::<serde_json::Value>(fields).is_ok()
        }
        None => {
            report == crate::app_commands::NO_FREEZES
                || (report.starts_with("No freeze ") && report.ends_with(" ms."))
        }
    };
    assert!(whole, "{copied}");
}

#[test]
fn chrome_command_reports_false_engine_result_as_not_run() {
    let app = routed_app();
    let window = app.focused_window();
    assert_eq!(
        app.chrome_command(window.clone(), IDC_TASK_MANAGER),
        Ok(CommandOutcome::Ran)
    );
    assert!(app.chrome_command(window, 0).is_err());
}

#[test]
fn moving_a_private_tab_to_a_new_window_is_refused_before_a_window_opens() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = routed_app();
    let open_page = |window: &WindowId| {
        let tab = app
            .dispatch_action(Action::NewTab {
                window: window.clone(),
                tab: state::NewTab {
                    url: Some("https://moved.example/".into()),
                    ..state::NewTab::default()
                },
            })
            .expect("a page")
            .tab
            .expect("its tab");
        app.pump();
        tab
    };
    let window_count = || app.store().snapshot().windows.len();
    let window_of = |tab: &TabId| {
        app.store()
            .snapshot()
            .tab(tab.as_str())
            .map(|t| t.window_id.clone())
    };

    for command in ["moveTabToWindow", "moveTabToWindow:new"] {
        let source = app.focused_window().expect("a normal window");
        open_page(&source);
        let tab = open_page(&source);
        let before = window_count();
        assert_eq!(app.run_command(command, None), Ok(CommandOutcome::Ran));
        assert_eq!(window_count(), before + 1, "{command} opens one window");
        let landed = window_of(&tab).expect("the moved tab");
        assert_ne!(landed, source, "{command} moves the tab out");
        assert_eq!(app.focused_window(), Some(landed));
        app.pump();
    }

    let private = app
        .dispatch_action(Action::OpenWindow {
            kind: WindowKind::Incognito,
            profile: None,
            url: None,
            frame: None,
        })
        .expect("a private window")
        .window
        .expect("its id");
    app.pump();
    let tab = open_page(&private);
    assert_eq!(app.focused_window(), Some(private.clone()));
    assert_eq!(app.active_tab(), Some(tab.clone()));
    let before = window_count();
    for command in ["moveTabToWindow", "moveTabToWindow:new"] {
        assert!(app.run_command(command, None).is_err(), "{command}");
        assert_eq!(window_count(), before, "{command} opens no window");
        assert_eq!(window_of(&tab), Some(private.clone()), "{command}");
    }
}
