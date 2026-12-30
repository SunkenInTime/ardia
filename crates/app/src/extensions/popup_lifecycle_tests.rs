use engine::{
    BrowserEngine as _, EngineBackend, EngineEvent, ExtensionInstallPrompt, PermissionRequest,
    TabCommand,
};
use state::windows::WindowKind;
use state::{Action, ProfileId, WindowId};

use crate::tab_lifecycle::tests::World;

#[test]
fn extension_uninstall_keeps_other_profiles_views_alive() {
    for backend in [
        EngineBackend::Mac,
        EngineBackend::Linux,
        EngineBackend::Windows,
    ] {
        for shared in [false, true] {
            for id in ["alpha", "beta"] {
                for drain in [false, true] {
                    check_lifetime(backend, shared, id, drain);
                }
            }
        }
    }
}

fn check_lifetime(backend: EngineBackend, shared: bool, id: &str, drain: bool) {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::on(backend, 1, |_| {});
    let app = &world.app;
    let home = app.store().snapshot().window_order[0].clone();
    let work = app
        .dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap();
    if shared {
        app.dispatch_action(Action::ShareProfileData {
            profile: work.clone(),
            with: ProfileId::default_profile(),
        })
        .unwrap();
    }
    let other = app
        .dispatch_action(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(work.clone()),
            url: Some("https://work.example/".into()),
            frame: None,
        })
        .unwrap();
    let window = other.window.unwrap();
    let tab = other.tab.unwrap();
    world.pump();
    let views = |window: &WindowId| {
        let bridge = app.bridge.lock();
        (
            bridge.popups.get(window).map(|p| p.engine_tab),
            bridge.side_panels.get(window).and_then(|p| p.engine_tab),
        )
    };
    for extension in ["alpha", "beta"] {
        world.engine.set_extension_popup(
            extension,
            Some(&format!("chrome-extension://{extension}/popup.html")),
        );
    }
    for (window, tab, extension) in [(&home, &world.front, "alpha"), (&window, &tab, id)] {
        app.open_side_panel(window, Some(tab.clone()), extension);
        app.open_extension_popup(window, tab, extension, None, None);
    }
    world.engine.emit(EngineEvent::PermissionRequested {
        tab: Some(world.engine_tab(&world.front)),
        request: PermissionRequest {
            id: "ask".into(),
            origin: "https://front.example".into(),
            permissions: vec!["camera".into()],
            ..Default::default()
        },
    });
    world.engine.emit(EngineEvent::ExtensionInstallPrompt {
        profile: app.engine_profile_of(&tab),
        tab: Some(world.engine_tab(&tab)),
        prompt: ExtensionInstallPrompt {
            request_id: "install".into(),
            ..Default::default()
        },
    });
    world.pump();
    let original = views(&window).0.unwrap();
    app.popup_resized(original, 300.0, 200.0, None);
    let token = world
        .engine
        .native_view_handle(original)
        .unwrap()
        .handle()
        .token();
    app.defer_popup_close(&window, original);
    world
        .engine
        .tab_command(original, TabCommand::CloseNow)
        .unwrap();
    app.extensions_changed(app.service_profile_dir(&work).as_deref());
    if drain {
        world.pump();
    }
    app.open_extension_popup(&window, &tab, id, None, None);
    let replacement = views(&window).0.unwrap();
    assert_ne!(replacement, original);
    app.popup_resized(replacement, 310.0, 210.0, None);
    world.pump();
    assert!(app.focus_extension_view(&window, token).is_none());
    assert!(!app.is_popup_tab(original));
    let kept = views(&window);
    assert_eq!(kept.0, Some(replacement));
    assert!(kept.1.is_some());
    assert!(views(&home).0.is_some() && views(&home).1.is_some());
    app.uninstall_extension(&home, "alpha");
    world.pump();
    assert_eq!(views(&home), (None, None));
    let removed = shared && id == "alpha";
    assert_eq!(
        views(&window),
        if removed { (None, None) } else { kept },
        "{backend:?}, shared={shared}, id={id}, drain={drain}"
    );
    assert_eq!(world.engine.live_tabs().contains(&replacement), !removed);
    app.dispatch_action(Action::ActivateTab {
        tab: world.hidden[0].clone(),
    })
    .unwrap();
    world.pump();
    let asking = || app.bridge.lock().prompts.request("ask").map(|(tab, _)| tab);
    assert_eq!(asking(), Some(world.front.clone()));
    app.dispatch_action(Action::CloseTabs {
        tabs: vec![world.front.clone()],
        last_closes_window: false,
    })
    .unwrap();
    world.pump();
    assert_eq!(asking(), None);
    assert!(app.install_prompt_for(&window).is_some());
    app.open_extension_popup(&home, &world.hidden[0], "beta", None, None);
    let survivor = views(&home).0.unwrap();
    app.dispatch_action(Action::DeleteProfile { profile: work })
        .unwrap();
    world.pump();
    assert!(app.install_prompt_for(&window).is_none());
    assert!(!app.bridge.lock().prompts.has_extension_installs());
    assert_eq!(views(&window), (None, None));
    assert_eq!(views(&home).0, Some(survivor));
    assert!(app.bridge.lock().popup_tabs.keys().eq([&survivor]));
}

#[test]
fn a_side_panel_with_the_same_url_in_another_profile_gets_its_own_page() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::new(0);
    let app = &world.app;
    let home = app.store().snapshot().window_order[0].clone();
    let work = app
        .dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap();
    app.open_side_panel(&home, Some(world.front.clone()), "alpha");
    world.pump();
    let panel = || app.bridge.lock().side_panels[&home].engine_tab.unwrap();
    let first = panel();
    let next = app
        .dispatch_action(Action::NewTab {
            window: home.clone(),
            tab: state::actions::NewTab {
                url: Some("https://work.example/".into()),
                profile: Some(work),
                ..Default::default()
            },
        })
        .unwrap()
        .tab
        .unwrap();
    app.dispatch_action(Action::ActivateTab { tab: next.clone() })
        .unwrap();
    world.pump();
    assert_eq!(app.shown_tab(&home), Some(next.clone()));
    app.sync_side_panel_on(&home, Some(next.clone()));
    world.pump();
    assert_ne!(panel(), first);
    assert_eq!(
        world.engine.tab_info(panel()).unwrap().profile,
        app.engine_profile_of(&next)
    );
    assert!(!world.engine.live_tabs().contains(&first));
}
