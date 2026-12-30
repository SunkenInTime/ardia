use super::*;
use crate::coordinator::CoordinatorConfig;
use engine::MockBrowserEngine;
use state::Action;
use state::ids::IdGen;
use state::settings::SettingsPatch;

fn app() -> Arc<AppCoordinator> {
    AppCoordinator::new(
        Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
            "reload",
        ))),
        Arc::new(MockBrowserEngine::started()),
        CoordinatorConfig {
            scratch: true,
            ..CoordinatorConfig::default()
        },
    )
}

#[test]
fn queued_file_reads_cannot_replace_a_later_choice() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let _theme = isolated_base_theme();
    let dir = tempfile::tempdir().unwrap();
    let app = app();
    let theme = wired(&app, dir.path().to_owned());
    std::fs::write(
        dir.path().join(CONFIG_FILE),
        r#"{"settings":{"appearance":"dark","tabLayout":"top"}}"#,
    )
    .unwrap();
    theme.read();
    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("appearance", "light"),
        from_sync: false,
    })
    .unwrap();
    app.pump();
    let state = app.store().snapshot();
    assert_eq!(state.settings.get("tabLayout").unwrap(), "top");
    assert_eq!(state.settings.get("appearance").unwrap(), "light");
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Dusk,
    Dawn,
    Partial,
    Edit,
    Switch,
    Pump,
}

fn replay(order: &[Event], dir: &Path) {
    use Event::*;
    use state::model::TabLayout;
    use state::persistence::session::{LoadOptions, session_from_doc};
    use state::windows::WindowKind;

    let _theme = isolated_base_theme();
    let app = app();
    let store = app.store();
    let open = || {
        store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .unwrap()
            .window
            .unwrap()
    };
    let windows = [open(), open()];
    let home = store.snapshot().windows[&windows[0]].profile_id.clone();
    let work = store
        .dispatch(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap();
    let theme = wired(&app, dir.to_owned());
    theme.on_problems(|_| {});
    let config = dir.join(CONFIG_FILE);
    let palette = dir.join("themes/sky.json");
    let mut appearance = "auto";
    let mut width = store.snapshot().settings.sidebar_width;
    let mut layout = TabLayout::Sidebar;
    let mut accent = None;
    for &event in order {
        match event {
            Dusk | Dawn => {
                let (mode, tabs, size, color) = match event {
                    Dusk => ("dark", TabLayout::Top, 240, "#123456"),
                    _ => ("auto", TabLayout::Sidebar, 260, "#abcdef"),
                };
                appearance = mode;
                layout = tabs;
                width = f64::from(size);
                accent = theme_file::theme_color(&Value::from(color));
                let doc = serde_json::json!({"theme":"sky","settings":{"appearance":mode,"tabLayout":tabs}});
                let roles =
                    serde_json::json!({"dark":{"accent":color},"metrics":{"sidebarWidth":size}});
                std::fs::write(&config, doc.to_string()).unwrap();
                std::fs::write(&palette, roles.to_string()).unwrap();
                theme.read();
                assert!(
                    theme.problems().is_empty(),
                    "{order:?} {:?}",
                    theme.problems()
                );
            }
            Partial => {
                std::fs::write(&config, r#"{"settings":{"appearance":"dark""#).unwrap();
                std::fs::write(&palette, "{").unwrap();
                theme.read();
                assert!(!theme.problems().is_empty(), "{order:?}");
            }
            Edit => {
                appearance = "light";
                width = 310.0;
                app.dispatch_action(Action::UpdateSettings {
                    patch: SettingsPatch::new()
                        .set("appearance", appearance)
                        .set("sidebarWidth", width),
                    from_sync: false,
                })
                .unwrap();
            }
            Switch => {
                for profile in [&work, &home, &work] {
                    store
                        .dispatch(Action::SwitchProfile {
                            window: windows[0].clone(),
                            profile: profile.clone(),
                        })
                        .unwrap();
                    assert_eq!(&store.snapshot().windows[&windows[0]].profile_id, profile);
                }
            }
            Pump => {
                app.pump();
            }
        }
        let shown = theme.applied.lock();
        assert_eq!(
            shown
                .as_ref()
                .map(|roles| theme_file::themed_roles(true, roles).accent),
            accent,
            "{order:?}"
        );
    }
    app.pump();
    let state = store.snapshot();
    for window in windows {
        assert_eq!(state.tab_layout(window.as_str()), layout, "{order:?}");
    }
    let Value::Object(doc) = state.to_session_value() else {
        unreachable!()
    };
    let (saved, _) = session_from_doc(doc, LoadOptions::default());
    for settings in [&*state.settings, &saved.settings] {
        assert_eq!(settings.get("appearance").unwrap(), appearance, "{order:?}");
        assert_eq!(settings.sidebar_width, width, "{order:?}");
        assert_eq!(settings.tab_layout, layout, "{order:?}");
    }
}

#[test]
fn every_order_of_file_reads_edits_switches_and_delivery() {
    use Event::*;
    fn walk(events: &mut [Event], at: usize, dir: &Path) -> usize {
        if at == events.len() {
            replay(events, dir);
            return 1;
        }
        let mut cases = 0;
        for next in at..events.len() {
            events.swap(at, next);
            cases += walk(events, at + 1, dir);
            events.swap(at, next);
        }
        cases
    }
    let _scope = crate::control_scope::ControlScope::isolated();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("themes")).unwrap();
    let mut events = [Dusk, Dawn, Partial, Edit, Switch, Pump];
    assert_eq!(walk(&mut events, 0, dir.path()), 720);
}

#[test]
fn changing_back_during_a_read_also_supersedes_the_file() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let _theme = isolated_base_theme();
    let dir = tempfile::tempdir().unwrap();
    for from_sync in [false, true] {
        let app = app();
        let theme = wired(&app, dir.path().to_owned());
        let store = Arc::clone(app.store());
        *theme.at_each_step.lock() = Some(Box::new(move |_, step| {
            if step == watching::Step::ConfigRead {
                for mode in ["light", "auto"] {
                    store
                        .dispatch(Action::UpdateSettings {
                            patch: SettingsPatch::new().set("appearance", mode),
                            from_sync,
                        })
                        .unwrap();
                }
            }
        }));
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            r#"{"settings":{"appearance":"dark"}}"#,
        )
        .unwrap();
        theme.read();
        app.pump();
        assert_eq!(
            app.store().snapshot().settings.get("appearance").unwrap(),
            "auto"
        );
    }
}
