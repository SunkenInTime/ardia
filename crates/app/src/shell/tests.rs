use ::platform::{HostCapabilities, OsKind};

use super::DownloadsQuestion;

#[test]
fn windows_claims_its_app_id_before_any_window_opens() {
    assert_eq!(super::WINDOWS_APP_ID, "Ardia.Browser");
    let shell = include_str!("mod.rs");
    let (_, install) = shell.split_once("pub fn install(").expect("install");
    let (_, body) = install.split_once(") {").expect("the body");
    assert!(
        body.trim_start()
            .starts_with("Shell::install_identity(cx);"),
        "the app id is the first thing install sets, before any window or icon"
    );
    let asking = include_str!("../hosted_desktop/first_start.rs");
    let (_, opens) = asking
        .split_once(".run_embedded(move |cx| {")
        .expect("the question before the first start");
    assert!(
        opens
            .trim_start()
            .starts_with("crate::shell::claim_identity(cx);"),
        "the question opens a window before install, so it claims the app id itself"
    );
    let windows = include_str!("windows.rs");
    let (_, identity) = windows
        .split_once("fn install_identity(")
        .expect("Windows identity");
    let (_, body) = identity.split_once(") {").expect("the body");
    assert!(
        body.trim_start()
            .starts_with("cx.set_app_identity(WINDOWS_APP_ID, WINDOWS_APP_NAME);")
    );
}

#[test]
fn only_a_shown_floating_window_that_is_not_ardias_own_counts_as_floating() {
    use super::{ShownWindow, floats_over_the_app};
    let video = ShownWindow {
        visible: true,
        on_active_space: true,
        level: 3,
        ..ShownWindow::default()
    };
    assert!(floats_over_the_app(&video));
    for not in [
        ShownWindow {
            visible: false,
            ..video
        },
        ShownWindow {
            miniaturized: true,
            ..video
        },
        ShownWindow {
            on_active_space: false,
            ..video
        },
        ShownWindow {
            panel: true,
            ..video
        },
        ShownWindow {
            ours: true,
            ..video
        },
        ShownWindow {
            child: true,
            ..video
        },
        ShownWindow { level: 0, ..video },
    ] {
        assert!(!floats_over_the_app(&not), "{not:?}");
    }
}

#[test]
fn launch_cards_are_the_active_tabs_of_the_windows_there_at_start() {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use state::Action;
    use state::windows::WindowKind;
    use ui::host::UiHost;

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("launch-cards"),
    ));
    let open = |store: &Arc<state::BrowserStore>| {
        store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .expect("a window");
        let state = store.snapshot();
        let window = state.window_order.last().expect("opened").clone();
        state
            .active_tab(window.as_str())
            .expect("its card")
            .id
            .clone()
    };
    let restored = open(&store);
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app =
        crate::AppCoordinator::new(store.clone(), engine, crate::CoordinatorConfig::default());
    let later = open(&store);
    assert!(app.is_launch_card(&restored));
    assert!(
        !app.is_launch_card(&later),
        "a window opened after start, like the one onboarding opens, is not a launch window"
    );
}

#[test]
fn a_dock_click_over_a_floating_video_is_counted_apart() {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};

    let _started = crate::telemetry::test_client::start_isolated(true);
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("dock-floating"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.dock_clicked(false, || true);
    app.dock_clicked(false, || false);
    app.dock_clicked(true, || {
        panic!("a shown browser window ends the click first")
    });
    let counts = telemetry::counts::take(telemetry::consent_now().as_ref());
    assert_eq!(counts["dock_reopens"], 2);
    assert_eq!(counts["dock_reopens_past_floating"], 1);
}

#[test]
fn a_dock_click_with_only_a_minimized_main_window_brings_that_window_back() {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use state::actions::Action;

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("dock-minimized"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app =
        crate::AppCoordinator::new(store.clone(), engine, crate::CoordinatorConfig::default());
    app.dispatch_action(Action::OpenWindow {
        kind: state::windows::WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    })
    .unwrap();
    let state = store.snapshot();
    let main = state
        .focus_order
        .iter()
        .find(|window| {
            state
                .window(window.as_str())
                .is_some_and(|w| w.kind.has_tabs())
        })
        .cloned()
        .expect("a main window");
    app.take_effects();
    app.dock_clicked(false, || false);
    let effects = app.take_effects();
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            crate::ShellEffect::FocusWindow { window } if *window == main
        )),
        "{effects:?}"
    );
    app.dock_clicked(true, || false);
    assert!(app.take_effects().is_empty());
}

#[gpui::test]
fn a_shown_settings_window_never_stands_in_for_a_minimized_or_closed_browser_window(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use state::actions::Action;

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("dock-settings"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app =
        crate::AppCoordinator::new(store.clone(), engine, crate::CoordinatorConfig::default());
    app.dispatch_action(Action::OpenWindow {
        kind: state::windows::WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    })
    .unwrap();
    let state = store.snapshot();
    let main = state
        .focus_order
        .iter()
        .find(|window| {
            state
                .window(window.as_str())
                .is_some_and(|w| w.kind.has_tabs())
        })
        .cloned()
        .expect("a main window");
    let browser: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let settings: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    {
        let mut bridge = app.bridge.lock();
        bridge.gpui.insert(main.clone(), browser);
        bridge.mirror_escape_facts(&main);
    }
    let only_settings = move |window: &mut gpui::Window| window.window_handle() == settings;
    let only_browser = move |window: &mut gpui::Window| window.window_handle() == browser;

    assert!(cx.update(|cx| app.browser_window_shown(cx, only_browser)));
    assert!(!cx.update(|cx| app.browser_window_shown(cx, only_settings)));
    app.take_effects();
    cx.update(|cx| {
        let shown = app.browser_window_shown(cx, only_settings);
        app.dock_clicked(shown, || false);
    });
    let effects = app.take_effects();
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            crate::ShellEffect::FocusWindow { window } if *window == main
        )),
        "a minimized browser window comes back while Settings is up: {effects:?}"
    );

    cx.update(|cx| browser.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert!(
        !cx.update(|cx| app.browser_window_shown(cx, |_| true)),
        "with the browser window closed, a shown Settings window is not a browser window"
    );
}

#[gpui::test]
fn a_second_launch_link_keeps_the_first_links_token_until_the_window_opens(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use crate::ShellEffect;
    use engine::{LinkActivation, MockBrowserEngine};

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("pending-activation"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    app.open_launch_urls(
        &serde_json::json!({"urls": ["https://first.example/", "https://second.example/"]}),
        LinkActivation::Token("launch".into()),
    )
    .unwrap();
    let state = app.store().snapshot();
    assert_eq!(state.windows.len(), 1);
    let window = state.main_window_for(None).unwrap().clone();
    assert_eq!(state.windows[&window].tab_ids.len(), 2);
    let effects: Vec<_> = app
        .take_effects()
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                ShellEffect::FocusWindowWithToken { .. } | ShellEffect::FocusWindow { .. }
            )
        })
        .collect();
    assert_eq!(
        effects,
        [
            ShellEffect::FocusWindowWithToken {
                window: window.clone(),
                token: "launch".into()
            },
            ShellEffect::FocusWindow {
                window: window.clone()
            },
        ]
    );
    cx.update(|cx| {
        for effect in effects {
            shell.apply(effect, cx);
        }
        assert_eq!(
            shell.pending_focus,
            Some((window.clone(), Some("launch".into())))
        );
        shell.apply(
            ShellEffect::FocusWindowWithToken {
                window: window.clone(),
                token: "newer".into(),
            },
            cx,
        );
        assert_eq!(shell.pending_focus, Some((window, Some("newer".into()))));
        app.open_home_window_now(None);
        let other = app.store().snapshot().window_order.last().unwrap().clone();
        shell.apply(
            ShellEffect::FocusWindow {
                window: other.clone(),
            },
            cx,
        );
        assert_eq!(shell.pending_focus, Some((other, None)));
    });
}

#[gpui::test]
fn the_last_window_quits_only_when_no_window_opened_before_the_check_ran(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use state::actions::Action;

    use crate::ShellEffect;

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("w7140-race"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.open_home_window_now(None);
    let main = app.store().snapshot().window_order[0].clone();
    let browser: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    {
        let mut bridge = app.bridge.lock();
        bridge.gpui.insert(main.clone(), browser);
        bridge.mirror_escape_facts(&main);
    }
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    assert_eq!(
        shell.quits_with_last_window,
        HostCapabilities::current().quits_with_last_window()
    );
    shell.quits_with_last_window = true;
    cx.update(|cx| super::watch_closed_windows(app.clone(), cx));
    let run_out_checks = |shell: &mut super::Shell, cx: &mut gpui::TestAppContext| {
        let ran_out: Vec<ShellEffect> = app
            .take_effects()
            .into_iter()
            .filter(|effect| *effect == ShellEffect::WindowsRanOut)
            .collect();
        let checks = ran_out.len();
        cx.update(|cx| {
            for effect in ran_out {
                shell.apply(effect, cx);
            }
        });
        checks
    };

    app.dispatch_quietly(Action::CloseWindow { window: main });
    cx.update(|cx| browser.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    let settings: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    assert_eq!(run_out_checks(&mut shell, cx), 1);
    assert!(
        !app.take_effects().contains(&ShellEffect::Quit),
        "Settings opened after the browser window closed, so Ardia stays"
    );

    cx.update(|cx| settings.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(run_out_checks(&mut shell, cx), 1);
    assert!(app.take_effects().contains(&ShellEffect::Quit));
}

#[gpui::test]
fn only_the_mac_shell_keeps_running_once_the_last_window_closes(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use state::actions::Action;

    use crate::ShellEffect;

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("w7687-default"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.open_home_window_now(None);
    let main = app.store().snapshot().window_order[0].clone();
    app.dispatch_quietly(Action::CloseWindow { window: main });
    app.take_effects();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);

    app.effect(ShellEffect::WindowsRanOut);
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });

    assert_eq!(
        app.take_effects().contains(&ShellEffect::Quit),
        HostCapabilities::current().quits_with_last_window(),
        "Windows and Linux quit with their last window, the Mac keeps its dock"
    );
}

#[gpui::test]
fn a_window_an_extension_places_partly_off_the_screen_opens_exactly_there(
    cx: &mut gpui::TestAppContext,
) {
    use engine::commands::{ExtensionWindowRequest, ExtensionWindowState, WindowPlace};
    use engine::{EngineBackend, EngineEvent, Rect};
    use state::windows::WindowKind;

    use crate::extension_windows::tests::{settle, world_on};

    if !ui::window::saved_frame::APP_SAVES_FRAMES {
        return;
    }
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    cx.update(ui::bind_global_keybindings);
    let (app, engine, first) = world_on(true, EngineBackend::Mock);
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    engine.emit(EngineEvent::ExtensionWindowRequest(
        ExtensionWindowRequest::CreateWindow {
            request: "c1".into(),
            tabs: Vec::new(),
            urls: vec!["https://placed.test/".into()],
            focused: true,
            state: ExtensionWindowState::Normal,
            popup: false,
            place: Some(WindowPlace {
                bounds: Rect::new(-100.0, 80.0, 900.0, 500.0),
                display: None,
            }),
            profile: None,
            incognito: false,
        },
    ));
    settle(&app);
    let state = app.store().snapshot();
    let placed = state.window_order.iter().find(|window| **window != first);
    let placed = placed.expect("a new window").clone();
    cx.update(|cx| shell.open_browser_window(placed.clone(), WindowKind::Main, None, cx));
    let handle = app.gpui_window(&placed).expect("the window opens");
    let bounds = handle
        .update(cx, |_, window, _| window.window_bounds().get_bounds())
        .expect("the window is open");
    let sides = [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    ];
    assert_eq!(sides.map(f32::from), [-100.0, 80.0, 900.0, 500.0]);
}

#[gpui::test]
fn a_relaunch_in_the_same_pump_as_the_last_window_closing_opens_a_window(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use engine::{BrowserEngine, EngineEvent, MockBrowserEngine};
    use state::actions::Action;

    use crate::ShellEffect;

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("w7687-relaunch"),
    ));
    let mock = Arc::new(MockBrowserEngine::started());
    let engine: Arc<dyn BrowserEngine> = mock.clone();
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.open_home_window_now(None);
    let main = app.store().snapshot().window_order[0].clone();
    app.dispatch_quietly(Action::CloseWindow { window: main });
    app.take_effects();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    shell.quits_with_last_window = true;

    app.effect(ShellEffect::WindowsRanOut);
    mock.emit(EngineEvent::WindowRequested {
        private: false,
        urls: Vec::new(),
        activation: Default::default(),
    });
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });

    assert!(
        !app.is_shutting_down(),
        "the relaunch the engine already answered keeps Ardia running"
    );
    assert!(!app.take_effects().contains(&ShellEffect::Quit));
    assert_eq!(app.store().snapshot().windows.len(), 1);
}

#[gpui::test]
fn the_search_bar_keeps_the_global_shortcuts_that_close_it(cx: &mut gpui::TestAppContext) {
    let ids = state::ids::IdGen::with_launch("search-bar-in-front");
    let app = crate::AppCoordinator::new(
        std::sync::Arc::new(crate::test_fixtures::fresh_store(ids)),
        std::sync::Arc::new(engine::MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let bar = cx
        .update(|cx| ui::little_search::open(app, true, cx))
        .expect("the search bar opens");
    let window = cx
        .add_empty_window()
        .update(|window, _| window.window_handle());

    assert!(!super::in_front(Some(bar)));
    assert!(super::in_front(Some(window)));
}

#[gpui::test]
fn the_search_bars_own_shortcut_opens_and_closes_it(cx: &mut gpui::TestAppContext) {
    let ids = state::ids::IdGen::with_launch("search-bar-toggle");
    let app = crate::AppCoordinator::new(
        std::sync::Arc::new(crate::test_fixtures::fresh_store(ids)),
        std::sync::Arc::new(engine::MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    let mut open_after_a_press = || {
        let bar = state::WindowId::new(ui::little_search::WINDOW_ID);
        ui::UiHost::run_app_command(&*app, bar, "searchWithLittleArdia");
        let toggles = app.take_effects().into_iter();
        let toggles = toggles
            .filter(|effect| matches!(effect, crate::ShellEffect::ToggleLittleSearch { .. }));
        assert_eq!(toggles.count(), 1);
        cx.update(|cx| shell.toggle_little_search(None, cx));
        cx.run_until_parked();
        let windows = cx.windows().into_iter();
        windows.filter(|w| ui::little_search::is_bar(*w)).count()
    };
    assert_eq!([(); 4].map(|()| open_after_a_press()), [1, 0, 1, 0]);
}

#[gpui::test]
fn a_linux_restart_waits_for_front_tabs_before_onboarding(cx: &mut gpui::TestAppContext) {
    use super::{Shell, ShellEffect, ShellMode, UtilityWindowKind};
    use state::{Action, windows::WindowKind};

    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    for kind in [UtilityWindowKind::Intro, UtilityWindowKind::Onboarding] {
        for close_front in [false, true] {
            let (app, engine) = crate::coordinator::tests::unstarted_app_with(
                "restore-onboarding",
                crate::CoordinatorConfig::default(),
            );
            let mut shell = Shell::new(app.clone(), ShellMode::Standalone);
            app.show_windows_before_tabs();
            app.open_the_front_window_last();
            let open = |url: &str| {
                app.dispatch_action(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: Some(url.to_owned()),
                    frame: None,
                })
                .unwrap()
                .window
                .unwrap()
            };
            let behind = open("https://behind.example/");
            let front = open("https://front.example/");
            app.take_effects();
            app.effect(ShellEffect::OpenUtility(kind));
            app.start();
            assert!(cx.update(|cx| shell.apply_effects(cx)));
            assert!(app.gpui_window(&behind).is_some());
            assert!(app.gpui_window(&front).is_some());
            assert!(engine.live_tabs().is_empty());
            assert_eq!(shell.onboarding_waits, Some(kind));
            assert!(!shell.utility.contains_key(&kind));
            if close_front {
                app.dispatch_action(Action::CloseWindow { window: front })
                    .unwrap();
            }
            app.pump();
            cx.update(|cx| shell.apply_effects(cx));
            assert!(!engine.live_tabs().is_empty());
            assert_eq!(shell.onboarding_waits, None);
            assert!(shell.utility.contains_key(&kind));
        }
    }
}

#[gpui::test]
fn presenting_the_first_window_leaves_activation_to_the_launcher(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("w90-focus"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.dispatch_action(state::actions::Action::OpenWindow {
        kind: state::windows::WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    })
    .expect("opened");
    let focused = app
        .store()
        .snapshot()
        .focus_order
        .first()
        .cloned()
        .expect("a fresh session has a window");
    assert_eq!(
        app.window_presentation(&focused),
        crate::coordinator::Presentation::Activate
    );
    let mut shell = super::Shell::new(app, super::ShellMode::Standalone);
    let handle: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    cx.update(|cx| shell.present(&focused, handle, None, cx));
    cx.run_until_parked();
    assert_eq!(
        cx.app_activations(),
        Vec::<bool>::new(),
        "a launch with open -g stays in the background, as the old app did"
    );
}

#[gpui::test]
fn a_web_app_link_checks_what_is_in_front_when_the_window_comes_forward(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use crate::host_window::fake::{DesktopProfile, FakeHostWindowBridge};
    use engine::MockBrowserEngine;
    use ui::UiHost;

    let _scope = crate::control_scope::ControlScope::isolated();
    let bridge = FakeHostWindowBridge::for_profile(DesktopProfile::LinuxX11);
    let _bridge = crate::host_window::install_test_bridge(bridge.clone());
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("web-app-link"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    app.open_home_window_now(None);
    let window = app.store().snapshot().window_order[0].clone();
    let effect = || crate::ShellEffect::FocusWindowBehindWebApp {
        window: window.clone(),
    };
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    bridge.set_behind_an_engine_window(true);
    cx.update(|cx| shell.apply(effect(), cx));
    assert_eq!(shell.pending_focus, None, "no window to bring forward yet");

    let browser: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    let other: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    app.register_gpui_window(window.clone(), browser);
    other
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    for (behind, expected) in [(false, other), (true, browser)] {
        bridge.set_behind_an_engine_window(behind);
        cx.update(|cx| {
            shell.apply(effect(), cx);
            assert_eq!(cx.active_window(), Some(expected), "behind: {behind}");
        });
    }
}

#[gpui::test]
fn external_settings_links_only_activate_the_window_when_requested(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use engine::{LinkActivation, MockBrowserEngine};

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("settings-link"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    let settings: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    let browser: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    shell
        .utility
        .insert(super::UtilityWindowKind::Settings, settings);
    browser
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();

    for (activation, expected, activates) in [
        (LinkActivation::Background, browser, false),
        (LinkActivation::Normal, settings, true),
    ] {
        assert!(app.open_url_activated(
            "ardia://settings",
            crate::links::Batch::SINGLE,
            activation
        ));
        let effect = app
            .take_effects()
            .into_iter()
            .find(|effect| matches!(effect, crate::ShellEffect::OpenSettings { .. }))
            .expect("a settings link opens Settings");
        assert_eq!(
            effect,
            crate::ShellEffect::OpenSettings {
                destination: None,
                activate: activates
            }
        );
        cx.update(|cx| {
            shell.apply(effect, cx);
            assert_eq!(cx.active_window(), Some(expected));
        });
        assert_eq!(cx.app_activations().len(), usize::from(activates));
    }
}

#[gpui::test]
fn an_import_window_that_cant_open_ends_the_request_it_was_opened_for(
    cx: &mut gpui::TestAppContext,
) {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use ui::host::UtilityWindowKind::Import;
    use ui::import::{ImportWindowOpen, ImportWindowView, PreferredSource, request_source};

    let _scope = crate::control_scope::ControlScope::isolated();
    let app = crate::AppCoordinator::new(
        Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("import-refused"),
        )),
        Arc::new(engine::MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app, super::ShellMode::Standalone);
    let told = Rc::new(Cell::new(0));
    let count = Rc::clone(&told);
    let _told = cx.update(|cx| {
        cx.observe_global::<ImportWindowOpen>(move |cx| {
            if !cx.global::<ImportWindowOpen>().0 {
                count.set(count.get() + 1);
            }
        })
    });
    let mut ask = |refused, cx: &mut gpui::TestAppContext| {
        cx.update(|cx| request_source("chrome", "Google Chrome", cx));
        cx.simulate_refused_windows(refused);
        cx.update(|cx| shell.apply(crate::ShellEffect::OpenUtility(Import), cx));
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.try_global::<PreferredSource>().is_none()));
        (told.replace(0), cx.windows().len())
    };
    assert_eq!(ask(2, cx), (1, 0), "no window at all");
    assert_eq!(ask(1, cx), (1, 1), "a placeholder");
    assert_eq!(ask(0, cx), (1, 1), "the placeholder again");
    let placeholder = cx.windows()[0];
    placeholder
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ask(0, cx), (0, 1), "the import window takes the request");
    assert!(cx.windows()[0].downcast::<ImportWindowView>().is_some());
    assert_eq!(ask(0, cx), (0, 1), "and the next one");
}

#[gpui::test]
fn the_intro_handoff_never_activates_ardia_even_once_the_intro_has_closed(
    cx: &mut gpui::TestAppContext,
) {
    use engine::{BrowserEngine, MockBrowserEngine};
    use state::ids::IdGen;
    use std::sync::Arc;
    use ui::UiHost;
    use ui::host::UtilityWindowKind;

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
        "intro-handoff",
    )));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    assert!(!app.config().background);
    let intro: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let onboarding: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let settings: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let in_use: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    shell.utility.insert(UtilityWindowKind::Intro, intro);
    shell
        .utility
        .insert(UtilityWindowKind::Onboarding, onboarding);
    shell.utility.insert(UtilityWindowKind::Settings, settings);
    app.open_onboarding_picker();
    let handoff = app.take_effects();
    assert_eq!(handoff, vec![crate::ShellEffect::OpenOnboardingPicker]);
    intro
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!cx.windows().contains(&intro));
        in_use
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        for effect in handoff {
            shell.apply(effect, cx);
        }
        assert_eq!(
            cx.active_window(),
            Some(in_use),
            "the automatic handoff from Intro never activates the onboarding window"
        );
    });
    assert_eq!(
        cx.app_activations(),
        Vec::<bool>::new(),
        "the automatic handoff from Intro never pulls Ardia in front of the app in use"
    );
    cx.update(|cx| {
        shell.apply(
            crate::ShellEffect::OpenUtility(UtilityWindowKind::Settings),
            cx,
        );
        assert_eq!(cx.active_window(), Some(settings));
    });
    assert_eq!(cx.app_activations(), vec![true]);
}

#[gpui::test]
fn the_intro_closing_while_active_hands_activation_to_onboarding_over_the_browser(
    cx: &mut gpui::TestAppContext,
) {
    use engine::{BrowserEngine, MockBrowserEngine};
    use state::ids::IdGen;
    use std::sync::Arc;
    use ui::UiHost;
    use ui::host::UtilityWindowKind;

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    for (was_active, background) in [(true, false), (false, false), (true, true)] {
        let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
            "intro-closed",
        )));
        let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
        let app = crate::AppCoordinator::new(
            store,
            engine,
            crate::CoordinatorConfig {
                background,
                ..crate::CoordinatorConfig::default()
            },
        );
        let browser: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
        let onboarding: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
        let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
        shell
            .utility
            .insert(UtilityWindowKind::Onboarding, onboarding);
        app.intro_closed(was_active);
        let effects = app.take_effects();
        assert_eq!(
            effects,
            vec![crate::ShellEffect::IntroClosed { was_active }]
        );
        cx.update(|cx| {
            browser
                .update(cx, |_, window, _| window.activate_window())
                .unwrap();
            for effect in effects {
                shell.apply(effect, cx);
            }
            let expected = if was_active && !background {
                onboarding
            } else {
                browser
            };
            assert_eq!(
                cx.active_window(),
                Some(expected),
                "intro was active {was_active}, background {background}"
            );
        });
    }
}

#[gpui::test]
fn closing_a_little_ardia_placeholder_stops_counting_it_as_floating(cx: &mut gpui::TestAppContext) {
    use engine::{BrowserEngine, MockBrowserEngine};
    use state::ids::IdGen;
    use std::sync::Arc;
    use ui::sidebar::strip_drag::{note_window_floating, window_floating};

    let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
        "little-placeholder",
    )));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    let little = state::WindowId::new("little-placeholder");
    let handle = cx
        .update(|cx| super::open_placeholder(cx, &app, Some(little.clone()), "Little Ardia", None))
        .expect("a placeholder window");
    note_window_floating(&little, true);
    assert!(window_floating(&little));
    handle
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(
        !window_floating(&little),
        "a closed placeholder must not keep its window id in floating tracking"
    );
}

#[test]
fn the_downloads_question_names_what_cancels_them() {
    let closing = DownloadsQuestion::new(1, false);
    assert_eq!(closing.title, "Close and cancel downloads?");
    assert_eq!(
        closing.detail,
        "A download is still in progress. Closing the window cancels it."
    );
    assert_eq!(closing.keep, "Keep Downloading");
    let quitting = DownloadsQuestion::new(3, true);
    let (word, verb) = if OsKind::current().is_windows() {
        ("Exit", "exit")
    } else {
        ("Quit", "quit")
    };
    assert_eq!(quitting.leave, word);
    assert_eq!(quitting.keep, "Cancel");
    assert_eq!(
        quitting.title,
        format!("Are you sure you want to {verb} Ardia?")
    );
    assert_eq!(
        quitting.detail,
        format!(
            "You have 3 downloads in progress. If you {verb} now, these downloads will be canceled."
        )
    );
    assert_eq!(
        DownloadsQuestion::new(1, true).detail,
        format!(
            "You have 1 download in progress. If you {verb} now, this download will be canceled."
        )
    );
}

#[gpui::test]
fn escape_keeps_the_downloads(cx: &mut gpui::TestAppContext) {
    cx.update(ui::alert::install_prompt_builder);
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);

    for quitting in [false, true] {
        let question = DownloadsQuestion::new(1, quitting);
        let mut answer = cx.update(|window, cx| question.prompt(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert_eq!(answer.try_recv(), Ok(Some(1)), "{:?}", question.title);
    }
}

#[gpui::test]
fn closing_a_window_makes_ardia_look_again_whether_it_is_in_front(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let app = crate::tab_lifecycle::tests::World::new(0).app;
    for _ in 0..12 {
        if app.pump().rounds == 0 {
            break;
        }
    }
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = wakes.clone();
    app.set_waker(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    });
    cx.update(|cx| super::watch_closed_windows(app.clone(), cx));
    let stays_open: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let window: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    window
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
    let before = wakes.load(Ordering::SeqCst);
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    assert_eq!(cx.windows(), [stays_open]);
    assert!(
        wakes.load(Ordering::SeqCst) > before,
        "nothing else tells Ardia that another app is in front now (#17243)"
    );
    app.set_waker(|| {});
}

#[gpui::test]
fn a_pump_that_stays_busy_gives_the_platform_a_turn_before_pumping_again(
    cx: &mut gpui::TestAppContext,
) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const BUSY_JOBS: usize = 1_000;
    fn keep_busy(app: &super::AppCoordinator, runs: Arc<AtomicUsize>) {
        if runs.fetch_add(1, Ordering::SeqCst) < BUSY_JOBS {
            app.post(move |app| keep_busy(app, runs));
        }
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let app = crate::tab_lifecycle::tests::World::new(0).app;
    for _ in 0..12 {
        if app.pump().rounds == 0 {
            break;
        }
    }
    app.take_effects();
    let (sender, wakes) = super::wake_channel();
    let backlog = sender.clone();
    app.set_waker(move || {
        let _ = sender.try_send(());
    });
    let shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    let runs = Arc::new(AtomicUsize::new(0));
    keep_busy(&app, runs.clone());
    cx.spawn(|mut cx| async move { super::pump::keep_pumping(shell, wakes, false, &mut cx).await })
        .detach();
    let other_turn = Arc::new(AtomicBool::new(false));
    let seen = other_turn.clone();
    cx.spawn(|_| async move { seen.store(true, Ordering::SeqCst) })
        .detach();
    cx.run_until_parked();
    let first = runs.load(Ordering::SeqCst);
    assert!(
        other_turn.load(Ordering::SeqCst) && first < BUSY_JOBS,
        "a pump that ends busy yields before pumping again, so other main-thread work runs ({first} busy jobs ran first)"
    );
    let first_backlog = backlog.max_capacity() - backlog.capacity();
    let mut before = first;
    for _ in 0..3 {
        cx.executor().advance_clock(super::pump::PLATFORM_TURN);
        cx.run_until_parked();
        let after = runs.load(Ordering::SeqCst);
        assert!(
            after > before && after - before < BUSY_JOBS,
            "each turn pumps once more and yields again ({before} then {after})"
        );
        assert!(
            backlog.max_capacity() - backlog.capacity() <= first_backlog,
            "busy turns drain the wakes they already served ({} queued, {first_backlog} after the first turn)",
            backlog.max_capacity() - backlog.capacity()
        );
        before = after;
    }
    drop(backlog);
    app.set_waker(|| {});
    runs.store(BUSY_JOBS, Ordering::SeqCst);
    cx.executor().advance_clock(super::pump::PLATFORM_TURN);
    cx.run_until_parked();
}

#[test]
fn an_idle_shell_waits_for_a_wake_and_stops_when_the_channel_closes() {
    use futures::FutureExt as _;

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let mut shell = super::Shell::new(world.app, super::ShellMode::Standalone);
    let (sender, mut wakes) = super::wake_channel();
    let mut next = || {
        shell
            .wait_for_pump(&mut wakes, |_| panic!("no menu is pending"))
            .now_or_never()
    };
    assert_eq!(next(), None);
    for _ in 0..4 {
        sender.try_send(()).unwrap();
        for _ in 0..1024 {
            assert!(matches!(
                sender.try_send(()),
                Err(tokio::sync::mpsc::error::TrySendError::Full(()))
            ));
        }
        assert_eq!(next(), Some(true));
        assert_eq!(next(), None);
    }
    drop(sender);
    assert_eq!(next(), Some(false));
}

#[test]
fn launch_warms_the_first_frame_faces_and_leaves_bold_and_tabular_digits_for_later() {
    let base = gpui::font("Inter");
    let (first, later) = super::ui_font_set(&base);
    let weights = |fonts: &[gpui::Font]| fonts.iter().map(|f| f.weight).collect::<Vec<_>>();
    assert_eq!(
        weights(&first),
        [
            gpui::FontWeight::NORMAL,
            gpui::FontWeight::MEDIUM,
            gpui::FontWeight::SEMIBOLD
        ]
    );
    assert!(first.iter().all(|font| font.features == base.features));
    assert_eq!(later.len(), 5);
    assert_eq!(later[0].weight, gpui::FontWeight::BOLD);
    assert_eq!(later[0].features, base.features);
    assert!(later[1..].iter().all(|font| font.features != base.features));
    assert_eq!(
        weights(&later[1..]),
        [
            gpui::FontWeight::NORMAL,
            gpui::FontWeight::MEDIUM,
            gpui::FontWeight::SEMIBOLD,
            gpui::FontWeight::BOLD
        ]
    );
    assert!(
        first
            .iter()
            .chain(&later)
            .all(|font| font.family == base.family)
    );
}

#[gpui::test]
fn launch_binds_the_keymap_the_first_window_would_otherwise_reinstall(
    cx: &mut gpui::TestAppContext,
) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let state = world.app.store().snapshot();
    cx.update(ui::bind_global_keybindings);
    assert!(
        cx.update(|cx| ui::keybindings::sync(&state, cx)),
        "the boot defaults alone leave the first window a keymap to reinstall"
    );
    cx.update(ui::bind_global_keybindings);
    cx.update(|cx| super::bind_launch_shortcuts(&world.app, cx));
    assert!(
        !cx.update(|cx| ui::keybindings::sync(&state, cx)),
        "the first window's sync_shortcuts finds the launch keymap already bound"
    );
}

#[gpui::test]
fn a_question_closes_when_its_asker_stops_waiting(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use engine::MockBrowserEngine;

    use crate::ShellEffect;

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("withdrawn-question"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    cx.update(|cx| cx.set_prompt_builder(gpui::fallback_prompt_renderer));
    let id = state::WindowId::new("w");
    let handle: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    app.bridge.lock().gpui.insert(id.clone(), handle);
    let question = ui::Confirmation {
        title: "Delete “Work”?".into(),
        message: String::new(),
        confirm: "Delete".into(),
        destructive: true,
    };
    let asked = || {
        let reply = app.ask_confirmation(Some(id.clone()), question.clone(), "Cancel");
        let effect = app
            .take_effects()
            .into_iter()
            .find(|effect| matches!(effect, ShellEffect::Confirm(_)))
            .expect("a question for the shell");
        (reply, effect)
    };
    let drawn = |cx: &mut gpui::TestAppContext| {
        handle
            .update(cx, |_, window, _| window.active_prompt_id().is_some())
            .expect("the window is open")
    };

    let (reply, effect) = asked();
    cx.update(|cx| shell.apply(effect, cx));
    cx.run_until_parked();
    assert!(drawn(cx), "the question shows while its asker waits");
    drop(reply);
    cx.run_until_parked();
    assert!(!drawn(cx), "the question closes once nobody waits for it");

    let (reply, effect) = asked();
    drop(reply);
    cx.update(|cx| shell.apply(effect, cx));
    cx.run_until_parked();
    assert!(
        !drawn(cx),
        "a question withdrawn before it was drawn never shows"
    );
}

#[gpui::test]
fn copied_diagnostics_end_with_the_graphics_line(cx: &mut gpui::TestAppContext) {
    use engine::{BrowserEngine, MockBrowserEngine};
    use std::sync::Arc;

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("copy-diagnostics"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.take_effects();
    assert_eq!(
        app.run_command("copyDiagnostics", None),
        Ok(crate::menu_bridge::CommandOutcome::Ran)
    );
    let copied = app
        .take_effects()
        .into_iter()
        .find(|effect| matches!(effect, crate::ShellEffect::CopyDiagnostics(_)))
        .expect("the copy");
    let expected = format!("{}\ngraphics: unknown", app.diagnostics());
    let mut shell = super::Shell::new(app, super::ShellMode::Standalone);
    cx.update(|cx| shell.apply(copied, cx));
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(text, Some(expected));
}

#[gpui::test]
fn a_shortcut_held_in_a_page_stops_with_the_window_it_closed(cx: &mut gpui::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use engine::{BrowserEngine, MockBrowserEngine};
    use gpui::{InteractiveElement as _, ParentElement as _};
    use ui::keybindings::{RunCommand, RunReservedCommand};

    use crate::ShellEffect;

    type Ran = Rc<RefCell<Vec<(usize, bool)>>>;
    struct Browser(usize, Ran, gpui::FocusHandle);
    impl gpui::Render for Browser {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let note = |at: usize, ran: &Ran| {
                let ran = ran.clone();
                move || ran.borrow_mut().push((at, gpui::key_repeats()))
            };
            let (reserved, plain) = (note(self.0, &self.1), note(self.0, &self.1));
            gpui::div()
                .track_focus(&self.2)
                .on_action(move |_: &RunReservedCommand, _, _| reserved())
                .on_action(move |_: &RunCommand, _, _| plain())
                .child("page")
        }
    }

    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("held-page-close"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    let ran = Ran::default();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    let windows: Vec<(state::WindowId, gpui::AnyWindowHandle)> = (0..3)
        .map(|at| {
            let handle = cx.add_window(|_, cx| Browser(at, ran.clone(), cx.focus_handle()));
            handle
                .update(cx, |view, window, cx| window.focus(&view.2, cx))
                .unwrap();
            let id = state::WindowId::from(format!("held-{at}"));
            app.bridge.lock().gpui.insert(id.clone(), handle.into());
            (id, handle.into())
        })
        .collect();
    cx.run_until_parked();
    gpui::watch_key_holds();
    let w = || vec!["w".to_owned()];
    let shortcut = |at: usize, is_repeat: bool| ShellEffect::RunPageShortcut {
        window: windows[at].0.clone(),
        command: "closeWindow".to_owned(),
        hold: 0,
        pressed: w(),
        is_repeat,
        key_hold: gpui::key_hold(&w()),
    };
    let mut run = |cx: &mut gpui::TestAppContext, effects: Vec<ShellEffect>| {
        cx.update(|cx| {
            for effect in effects {
                shell.apply(effect, cx);
            }
        });
        cx.run_until_parked();
        assert!(!gpui::key_repeats(), "it ends with the shortcut");
        std::mem::take(&mut *ran.borrow_mut())
    };
    let close = |cx: &mut gpui::TestAppContext, at: usize| {
        cx.update(|cx| {
            windows[at]
                .1
                .update(cx, |_, window, _| window.remove_window())
        })
        .unwrap();
    };

    let none: [(usize, bool); 0] = [];
    assert_eq!(run(cx, vec![shortcut(0, false)]), [(0, false)]);
    assert_eq!(
        run(cx, vec![shortcut(0, true), shortcut(0, false)]),
        [(0, true), (0, false)],
        "it repeats in its own window, and each one says so for itself"
    );
    close(cx, 0);
    gpui::note_window_closed(w());
    assert_eq!(run(cx, vec![shortcut(1, true)]), none);
    assert_eq!(
        run(cx, vec![shortcut(1, false)]),
        none,
        "Chromium can miss it"
    );
    let queued = shortcut(1, true);
    gpui::note_keys_still_held(&[]);
    assert_eq!(run(cx, vec![queued]), none, "queued before it was let go");
    gpui::note_window_closed(w());
    assert_eq!(
        run(cx, vec![shortcut(1, false)]),
        [(1, true)],
        "held again in this page while an unrelated window closed"
    );
    close(cx, 1);
    gpui::note_keys_still_held(&[]);
    gpui::note_window_closed(Vec::new());
    assert_eq!(run(cx, vec![shortcut(2, false)]), [(2, false)]);
}

thread_local! {
    static PAGE_IN: std::cell::Cell<Option<gpui::WindowId>> = const { std::cell::Cell::new(None) };
}

struct PageKeyboard;

impl PageKeyboard {
    fn follow() -> Self {
        ui::keybindings::page_keyboard::set_page_keyboard_owner(|| PAGE_IN.get());
        Self
    }
}

impl Drop for PageKeyboard {
    fn drop(&mut self) {
        ui::keybindings::page_keyboard::set_page_keyboard_owner(|| None);
        PAGE_IN.set(None);
    }
}

#[gpui::test]
fn a_question_for_no_window_in_particular_is_asked_where_the_keyboard_is(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use engine::MockBrowserEngine;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Keyboard {
        Nowhere,
        Ardia,
        Page,
        ClosedPage,
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let [named, keyboard, closed]: [gpui::AnyWindowHandle; 3] =
        std::array::from_fn(|_| cx.add_window(|_, _| gpui::Empty).into());
    gpui::VisualTestContext::from_window(closed, cx).update(|window, _| window.remove_window());
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("window-to-ask"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let name = state::WindowId::new("named");
    let gone = state::WindowId::new("gone");
    app.bridge.lock().gpui.insert(name.clone(), named);
    let _page = PageKeyboard::follow();
    for asked in [None, Some(&name), Some(&gone)] {
        for holder in [
            Keyboard::Nowhere,
            Keyboard::Ardia,
            Keyboard::Page,
            Keyboard::ClosedPage,
        ] {
            let mut native = gpui::VisualTestContext::from_window(keyboard, cx);
            native.update(|window, _| window.activate_window());
            native.run_until_parked();
            if holder != Keyboard::Ardia {
                native.deactivate_window();
            }
            PAGE_IN.set(match holder {
                Keyboard::Page => Some(keyboard.window_id()),
                Keyboard::ClosedPage => Some(closed.window_id()),
                Keyboard::Nowhere | Keyboard::Ardia => None,
            });
            let expected = match (asked, holder) {
                (Some(window), _) if *window == name => Some(named),
                (_, Keyboard::Ardia) | (None, Keyboard::Page) => Some(keyboard),
                _ => None,
            };
            assert_eq!(
                cx.update(|cx| super::Shell::window_to_ask(&app, asked, cx)),
                expected,
                "{asked:?}, keyboard {holder:?}"
            );
        }
    }
}

#[gpui::test]
fn quitting_asks_in_the_window_whose_page_has_the_keyboard(cx: &mut gpui::TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use crate::ShellEffect;
    use engine::MockBrowserEngine;

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("quit-in-a-page"),
    ));
    let app = crate::AppCoordinator::new(
        store,
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    let handle: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    gpui::VisualTestContext::from_window(handle, cx).deactivate_window();
    assert_eq!(cx.update(|cx| cx.active_window()), None);
    let _page = PageKeyboard::follow();
    PAGE_IN.set(Some(handle.window_id()));

    let mut reply = app.ask_confirmation(
        None,
        ui::Confirmation {
            title: "Quit Ardia?".into(),
            message: String::new(),
            confirm: "Quit".into(),
            destructive: false,
        },
        "Cancel",
    );
    let question = app
        .take_effects()
        .into_iter()
        .find(|effect| matches!(effect, ShellEffect::Confirm(_)))
        .expect("a question for the shell");
    let answered = Rc::new(Cell::new(None));
    let left = answered.clone();
    cx.update(|cx| shell.apply(question, cx));
    assert!(cx.has_pending_prompt(), "the quit question shows");
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(reply.try_recv(), Ok(Some(true)));

    cx.update(|cx| {
        shell.ask_about_downloads(
            None,
            DownloadsQuestion::new(1, true),
            true,
            cx,
            move |choice| left.set(Some((choice.leave, choice.chosen))),
        )
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt(), "the downloads question shows");
    assert_eq!(answered.get(), None, "nothing is decided yet");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(
        answered.get(),
        Some((false, true)),
        "the download keeps going"
    );
}

#[gpui::test]
fn a_quit_question_comes_to_the_front_when_another_app_is_there(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use crate::ShellEffect;
    use engine::MockBrowserEngine;
    use state::Action;
    use state::windows::WindowKind;
    use ui::UiHost as _;

    let _scope = crate::control_scope::ControlScope::isolated();
    let _page = PageKeyboard::follow();
    for background in [false, true] {
        let app = crate::AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(
                state::ids::IdGen::with_launch("quit-behind"),
            )),
            Arc::new(MockBrowserEngine::started()),
            crate::CoordinatorConfig {
                background,
                ..Default::default()
            },
        );
        let [older, last] = std::array::from_fn(|_| {
            let opened = app.dispatch_action(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            });
            let id = opened.expect("a window").window.expect("its id");
            let handle: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
            app.register_gpui_window(id.clone(), handle);
            (id, handle)
        });
        app.dispatch_quietly(Action::FocusWindow {
            window: last.0.clone(),
        });
        let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
        for handle in [older.1, last.1] {
            let mut native = gpui::VisualTestContext::from_window(handle, cx);
            native.update(|window, _| window.activate_window());
            native.run_until_parked();
            native.deactivate_window();
        }
        assert_eq!(cx.update(|cx| cx.active_window()), None);
        app.take_effects();
        let activated = cx.app_activations().len();
        let named = background.then(|| last.0.clone());
        cx.update(|cx| {
            shell.apply(ShellEffect::ComeForwardToAsk { window: None }, cx);
            shell.come_forward_to_ask(named.as_ref(), cx);
        });
        cx.run_until_parked();
        if <super::Shell as super::ShellBackend>::QUIT_QUESTIONS_ARE_APP_WIDE {
            let asked = &cx.app_activations()[activated..];
            assert_eq!(
                asked,
                if background {
                    &[][..]
                } else {
                    &[true, true][..]
                }
            );
            continue;
        }
        let expected = (!background).then_some(last.1);
        assert_eq!(cx.update(|cx| cx.active_window()), expected);

        gpui::VisualTestContext::from_window(last.1, cx).deactivate_window();
        let mut reply = app.ask_confirmation(
            None,
            ui::Confirmation {
                title: "Quit Ardia?".into(),
                message: String::new(),
                confirm: "Quit".into(),
                destructive: false,
            },
            "Cancel",
        );
        let asks = app.take_effects();
        cx.update(|cx| asks.into_iter().for_each(|asked| shell.apply(asked, cx)));
        assert_eq!(cx.has_pending_prompt(), !background, "nothing is dropped");
        if background {
            continue;
        }
        let mut other = gpui::VisualTestContext::from_window(older.1, cx);
        other.update(|window, _| window.activate_window());
        other.run_until_parked();
        cx.update(|cx| shell.apply(ShellEffect::ComeForwardToAsk { window: None }, cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(last.1), "it asks");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(reply.try_recv(), Ok(Some(false)));

        gpui::VisualTestContext::from_window(last.1, cx).deactivate_window();
        let window = Some(older.0.clone());
        cx.update(|cx| shell.apply(ShellEffect::ComeForwardToAsk { window }, cx));
        cx.run_until_parked();
        let front = cx.update(|cx| cx.active_window());
        assert_eq!(front, Some(older.1), "its page asks");
    }
}

#[gpui::test]
fn a_quit_shows_the_downloads_question_in_the_window_that_asks(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use crate::ShellEffect;
    use engine::MockBrowserEngine;
    use ui::UiHost as _;

    let _scope = crate::control_scope::ControlScope::isolated();
    let _page = PageKeyboard::follow();
    let app = crate::AppCoordinator::new(
        Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("quit-in-a-window"),
        )),
        Arc::new(MockBrowserEngine::started()),
        crate::CoordinatorConfig::default(),
    );
    let [asks, other]: [gpui::AnyWindowHandle; 2] =
        std::array::from_fn(|_| cx.add_window(|_, _| gpui::Empty).into());
    let name = state::WindowId::new("asks");
    app.register_gpui_window(name.clone(), asks);
    let mut shell = super::Shell::new(app, super::ShellMode::Standalone);
    let question = |quitting| ShellEffect::ConfirmCloseWithDownloads {
        window: Some(name.clone()),
        request: 1,
        count: 1,
        quitting,
    };
    let go_elsewhere = |cx: &mut gpui::TestAppContext| {
        let mut native = gpui::VisualTestContext::from_window(other, cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(other));
    };
    for quitting in [false, true] {
        let shown_in = if quitting { asks } else { other };
        go_elsewhere(cx);
        cx.update(|cx| shell.apply(question(quitting), cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(shown_in));
        assert_eq!(shell.quit_question.upgrade().is_some(), quitting);
        if quitting {
            go_elsewhere(cx);
            cx.update(|cx| shell.apply(ShellEffect::ComeForwardToAsk { window: None }, cx));
            cx.run_until_parked();
            assert_eq!(cx.update(|cx| cx.active_window()), Some(asks));
        }
        cx.simulate_prompt_answer(if quitting {
            "Cancel"
        } else {
            "Keep Downloading"
        });
        cx.run_until_parked();
        assert!(shell.quit_question.upgrade().is_none(), "it is answered");
    }
}

#[gpui::test]
fn a_quit_question_that_cannot_show_keeps_an_open_window_and_its_download(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;

    use crate::ShellEffect;
    use engine::MockBrowserEngine;

    if <super::Shell as super::ShellBackend>::QUIT_QUESTIONS_ARE_APP_WIDE {
        return;
    }
    let _scope = crate::control_scope::ControlScope::isolated();
    for window_is_open in [true, false] {
        let app = crate::AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(
                state::ids::IdGen::with_launch("unshown-question"),
            )),
            Arc::new(MockBrowserEngine::started()),
            crate::CoordinatorConfig::default(),
        );
        if window_is_open {
            app.dispatch_quietly(state::Action::OpenWindow {
                kind: state::windows::WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            });
        }
        let attempt = app.claim_quit_attempt(false).expect("a new quit");
        let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
        cx.update(|cx| {
            shell.apply(
                ShellEffect::ConfirmQuitWithDownloads { count: 1, attempt },
                cx,
            )
        });
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt(), "there's nowhere to ask");
        assert_eq!(app.is_shutting_down(), !window_is_open);
        assert_eq!(app.quit_attempt_is_live(attempt), !window_is_open);
    }
}

#[gpui::test]
fn an_ended_system_quit_leaves_no_question_behind(cx: &mut gpui::TestAppContext) {
    use super::{AnyWindowHandle, Shell, ShellEffect, ShellMode, WindowId};
    use crate::AppCoordinator;
    use engine::{EngineEvent, GlobalCommand, MockBrowserEngine, mock::MockCall};
    use std::sync::Arc;
    use ui::host::UiHost as _;

    if !OsKind::current().is_linux() {
        return;
    }
    let _scope = crate::control_scope::ControlScope::isolated();
    cx.update(|cx| cx.set_prompt_builder(gpui::fallback_prompt_renderer));
    for downloading in [true, false] {
        let engine = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(
                state::ids::IdGen::with_launch("ended-quit"),
            )),
            engine.clone(),
            crate::CoordinatorConfig::default(),
        );
        if downloading {
            let id = format!("{}1", crate::webkit::downloads::ID_PREFIX);
            let row = serde_json::from_value(serde_json::json!({
                "id": id,
                "url": "https://files.example/big.zip",
                "filename": "big.zip",
                "state": "downloading",
            }))
            .expect("a download row");
            app.dispatch_quietly(state::Action::UpsertDownload {
                download: Box::new(row),
            });
        } else {
            app.dispatch_quietly(state::Action::UpdateSettings {
                patch: state::settings::SettingsPatch::new().set("warnBeforeQuitting", true),
                from_sync: false,
            });
        }
        let windows: [AnyWindowHandle; 2] = ["left", "right"].map(|name| {
            let handle = cx.add_window(|_, _| gpui::Empty).into();
            app.register_gpui_window(WindowId::new(name), handle);
            handle
        });
        let mut shell = Shell::new(app.clone(), ShellMode::Standalone);
        let mut hears = |command: &str, attempt: &str, cx: &mut gpui::TestAppContext| {
            engine.emit(EngineEvent::MenuCommand {
                command: command.into(),
                arg: Some(attempt.into()),
            });
            app.pump();
            for effect in app.take_effects() {
                if matches!(
                    effect,
                    ShellEffect::Confirm(_)
                        | ShellEffect::ComeForwardToAsk { .. }
                        | ShellEffect::ConfirmQuitWithDownloads { .. }
                        | ShellEffect::DismissQuitQuestion { .. }
                ) {
                    cx.update(|cx| shell.apply(effect, cx));
                }
            }
            for _ in 0..4 {
                app.poll_parked();
                cx.run_until_parked();
            }
        };
        let keyboard_moves_to = |window: AnyWindowHandle, cx: &mut gpui::TestAppContext| {
            let mut native = gpui::VisualTestContext::from_window(window, cx);
            native.update(|window, _| window.activate_window());
            native.run_until_parked();
        };
        let asking = |cx: &mut gpui::TestAppContext| {
            windows.map(|window| {
                window
                    .update(cx, |_, window, _| window.has_active_prompt())
                    .expect("an open window")
            })
        };

        keyboard_moves_to(windows[0], cx);
        hears("terminateRequested", "1", cx);
        assert_eq!(asking(cx), [true, false], "downloading: {downloading}");
        hears("terminateUnanswered", "1", cx);
        assert_eq!(asking(cx), [false, false], "downloading: {downloading}");

        hears("terminateRequested", "2", cx);
        assert_eq!(asking(cx), [true, false], "downloading: {downloading}");
        keyboard_moves_to(windows[1], cx);
        hears("terminateRequested", "3", cx);
        assert_eq!(asking(cx), [false, true], "downloading: {downloading}");

        hears("terminateRequested", "4", cx);
        assert_eq!(asking(cx), [false, true], "downloading: {downloading}");
        cx.simulate_keystrokes(windows[1], "escape");
        cx.run_until_parked();
        app.poll_parked();
        assert_eq!(asking(cx), [false, false], "downloading: {downloading}");
        let answers: Vec<_> = engine
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                MockCall::Global(GlobalCommand::AnswerTerminate { quit, attempt }) => {
                    Some((quit, attempt))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            answers,
            [(false, Some("4".into()))],
            "downloading: {downloading}"
        );

        let mut attempt = 4;
        let mut asked_in = None;
        for steps in 0..4_u32.pow(3) {
            for place in 0..3 {
                match steps / 4_u32.pow(place) % 4 {
                    window @ (0 | 1) => {
                        attempt += 1;
                        asked_in = Some(window as usize);
                        keyboard_moves_to(windows[window as usize], cx);
                        hears("terminateRequested", &attempt.to_string(), cx);
                    }
                    2 => {
                        asked_in = None;
                        hears("terminateUnanswered", &attempt.to_string(), cx);
                    }
                    _ => {
                        if let Some(window) = asked_in.take() {
                            cx.simulate_keystrokes(windows[window], "escape");
                            cx.run_until_parked();
                            app.poll_parked();
                        }
                    }
                }
                assert_eq!(
                    asking(cx),
                    [asked_in == Some(0), asked_in == Some(1)],
                    "downloading: {downloading}, steps {steps} at {place}"
                );
            }
        }
    }
}
