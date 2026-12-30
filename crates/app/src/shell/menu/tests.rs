#[gpui::test]
fn opening_during_the_pump_leaves_menu_sync_for_the_next_turn(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    app.take_effects();
    let window = app.store().snapshot().window_order[0].clone();
    app.post(move |app| {
        app.effect(crate::ShellEffect::OpenBrowserWindow {
            window,
            kind: state::windows::WindowKind::Main,
            host: None,
        });
    });
    assert!(cx.update(|cx| shell.run_pump(cx)));
    assert_eq!(shell.menu_rebuilds(), 0);
    assert!(!cx.update(|cx| shell.run_pump(cx)));
    assert_eq!(shell.menu_rebuilds(), 1);
}

#[gpui::test]
fn a_paused_pager_only_holds_the_menu_while_its_window_is_on_screen(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use crate::host_window::fake::{DesktopProfile, FakeHostWindowBridge, FakeWindowEntry};
    use ::platform::{LogicalRect, WindowStateFlag};
    use ui::sidebar::{motion_clock, pager::with_pager};

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let mut shell = super::Shell::new(world.app.clone(), super::ShellMode::Hosted);
    let state = world.app.store().snapshot();
    let window = &state.window_order[0];
    let bridge = FakeHostWindowBridge::for_profile(DesktopProfile::MacOs);
    let _bridge = crate::host_window::install_test_bridge(bridge.clone());
    let mut entry = FakeWindowEntry::visible(1, LogicalRect::new(0.0, 0.0, 800.0, 600.0));
    let key = shell.menu_sync_key(0, &state);
    motion_clock::step_by_hand();
    let work = state::ProfileId::new("work");
    with_pager(window.as_str(), |pager| {
        pager.page_to(&work, 1, motion_clock::now(), true);
    });
    for visible in [false, true] {
        for minimized in [false, true] {
            for shown in [false, true] {
                entry.geometry.flags = entry
                    .geometry
                    .flags
                    .with(WindowStateFlag::Visible, visible)
                    .with(WindowStateFlag::Miniaturized, minimized)
                    .with(WindowStateFlag::ShownOnScreen, shown);
                bridge.set_window(window.clone(), entry.clone());
                shell.menus.pending = None;
                let before = bridge.shown_checks();
                assert_eq!(
                    cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)),
                    visible && !minimized && shown
                );
                assert_eq!(bridge.shown_checks(), before + 1);
            }
        }
    }
    shell.menus.pending = None;
    bridge.set_window(
        window.clone(),
        FakeWindowEntry::visible(1, entry.geometry.frame),
    );
    let before = bridge.shown_checks();
    shell.presented_browser = true;
    for _ in 0..8 {
        cx.update(|cx| {
            shell.sync_menu_with(cx, Some(true), |_, _, _, _| {
                panic!("menu installed mid-slide")
            });
        });
        assert!(shell.menu_sync_deferred());
    }
    assert_eq!(bridge.shown_checks(), before + 1);
    entry.geometry.flags = entry
        .geometry
        .flags
        .with(WindowStateFlag::ShownOnScreen, false);
    bridge.set_window(window.clone(), entry);
    assert!(!cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)));
    with_pager(window.as_str(), |pager| {
        pager.sync(&work, Some(1), motion_clock::now());
    });
    let before = bridge.shown_checks();
    assert!(cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)));
    let half = super::SLIDE_RECHECK / 2;
    motion_clock::advance(half);
    assert_eq!(
        crate::host_window::slide_recheck_after(&world.app, &state, super::SLIDE_RECHECK),
        Some(half)
    );
    assert_eq!(bridge.shown_checks(), before);
    assert!(!crate::host_window::slides_on_screen(&world.app, &state));
    assert_eq!(bridge.shown_checks(), before + 1);
    motion_clock::advance(half);
    assert!(!cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)));
    assert_eq!(bridge.shown_checks(), before + 2);
    with_pager(window.as_str(), |pager| {
        for _ in 0..60 {
            motion_clock::advance(std::time::Duration::from_millis(16));
            pager.sync(&work, Some(1), motion_clock::now());
            if !pager.animating() {
                break;
            }
        }
        assert!(!pager.moving());
    });
    assert!(cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)));
    motion_clock::advance(super::SLIDE_RECHECK);
    assert!(!cx.update(|cx| shell.menu_waits_for_pager(&key, &state, cx)));
    motion_clock::run_freely();
    with_pager(window.as_str(), |pager| *pager = Default::default());
}

#[gpui::test]
fn a_sidebar_that_keeps_moving_holds_the_menu_for_a_second_at_most(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use futures::{FutureExt as _, future::FusedFuture as _};
    use std::time::Duration;
    use ui::sidebar::motion_clock;
    use ui::window::{hover_hold, motion};

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let mut shell = super::Shell::new(world.app.clone(), super::ShellMode::Hosted);
    let state = world.app.store().snapshot();
    let window = state.window_order[0].clone();
    let key = shell.menu_sync_key(0, &state);
    motion_clock::step_by_hand();
    let dock = motion::Motion::rest(0.0);
    let mut peek = motion::Motion::rest(0.0);
    let step = Duration::from_millis(50);
    let mut turn = |shell: &mut super::Shell, slides: bool, at: u32| {
        let now = motion_clock::now();
        if slides && at.is_multiple_of(2) {
            let target = if at.is_multiple_of(4) { 1.0 } else { 0.0 };
            peek.go(target, motion::PEEK_MOVE.0, motion::PEEK_MOVE.1, now);
        }
        hover_hold::note_slides(window.as_str(), &dock, &peek, now);
        let idle = cx.update(|cx| shell.menu_idle(&key, &state, cx));
        motion_clock::advance(step);
        cx.executor().advance_clock(step);
        if let Some(pending) = &mut shell.menus.pending
            && !pending.timer.is_terminated()
        {
            let _ = (&mut pending.timer).now_or_never();
        }
        idle
    };
    let installed = (0..60).find(|at| turn(&mut shell, true, *at));
    let waited = step * installed.expect("the menu never caught up");
    assert_eq!(waited, crate::dock_draws::LONGEST_WAIT);
    shell.menus.pending = None;
    let still = (0..60).find(|at| turn(&mut shell, *at < 2, *at));
    assert!(step * still.unwrap() <= motion::PEEK_MOVE.0 + step * 4);
    motion_clock::run_freely();
}

#[gpui::test]
fn hosted_menu_restores_option_shortcuts_when_no_page_can_receive_keys(
    cx: &mut gpui::TestAppContext,
) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::Action;
    use state::shortcuts::Shortcut;

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    app.dispatch_action(Action::SetShortcut {
        id: "newWindow".into(),
        shortcut: Shortcut::parse_glyphs("⌥N"),
    })
    .unwrap();
    let reject_next = std::cell::Cell::new(false);
    let mut check = |cx: &mut gpui::TestAppContext, active_has_key_window, windowless| {
        let mut offered = None;
        cx.update(|cx| {
            shell.sync_menu_with(cx, active_has_key_window, |bar, _, changed, _| {
                assert!(changed);
                let keys = crate::menu_bridge::native::commands_with_keys(bar);
                offered = Some(
                    keys.iter()
                        .any(|(id, _, key)| id == "newWindow" && key == "alt-n"),
                );
                !reject_next.replace(false)
            })
        });
        assert_eq!(offered, Some(windowless));
    };
    check(cx, None, false);
    for (has_key, windowless) in [(false, true), (true, false)] {
        reject_next.set(true);
        check(cx, Some(has_key), windowless);
        check(cx, Some(has_key), windowless);
    }
    for kind in [
        ui::UtilityWindowKind::Settings,
        ui::UtilityWindowKind::PluginInspector,
    ] {
        app.follow_key_utility(Some(kind));
        check(cx, Some(true), true);
        app.follow_key_utility(None);
        check(cx, Some(true), false);
    }
    let window = app.store().snapshot().window_order[0].clone();
    app.dispatch_action(Action::CloseWindow { window }).unwrap();
    world.pump();
    assert!(app.store().snapshot().window_order.is_empty());
    check(cx, None, true);
    app.dispatch_action(Action::OpenWindow {
        kind: state::windows::WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    })
    .unwrap();
    check(cx, None, false);
}

#[gpui::test]
fn hosted_menu_coalesces_switches_and_reuses_only_current_shortcuts(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::Action;
    use state::settings::SettingsPatch;
    use std::time::Duration;

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(10);
    let app = &world.app;
    let profile = app.store().snapshot().profile_order[0].clone();
    for i in (1..10).step_by(2) {
        app.dispatch_action(Action::AddBookmark {
            profile: profile.clone(),
            parent: None,
            title: format!("Hidden {i}"),
            url: format!("https://hidden-{i}.example/"),
        })
        .unwrap();
    }
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let installs = std::cell::Cell::new(0);
    let sync = |shell: &mut super::Shell, cx: &mut gpui::TestAppContext| {
        cx.update(|cx| {
            shell.sync_menu_with(cx, None, |bar, _, changed, _| {
                assert_eq!(changed, installs.get() != 1);
                let bookmark = bar
                    .commands()
                    .into_iter()
                    .find(|item| item.command == "bookmarkPage")
                    .unwrap();
                assert_eq!(
                    bookmark.title == "Edit Bookmark\u{2026}",
                    installs.get() > 0
                );
                installs.set(installs.get() + 1);
                true
            })
        });
        cx.run_until_parked();
    };
    let (sender, mut wakes) = crate::shell::wake_channel();
    let flush = |shell: &mut super::Shell,
                 cx: &mut gpui::TestAppContext,
                 wakes: &mut super::WakeReceiver| {
        use futures::FutureExt as _;
        shell
            .wait_for_pump(wakes, |shell| sync(shell, cx))
            .now_or_never()
    };
    let advance = |cx: &mut gpui::TestAppContext, ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    sync(&mut shell, cx);
    assert_eq!(installs.get(), 1);
    for tab in world.hidden {
        app.dispatch_action(Action::ActivateTab { tab }).unwrap();
        sync(&mut shell, cx);
        advance(cx, 40);
        assert_eq!(flush(&mut shell, cx, &mut wakes), None);
    }
    advance(cx, 109);
    assert_eq!(flush(&mut shell, cx, &mut wakes), None);
    assert_eq!(installs.get(), 1);
    advance(cx, 1);
    sender.try_send(()).unwrap();
    assert_eq!(flush(&mut shell, cx, &mut wakes), Some(true));
    assert_eq!(installs.get(), 1);
    assert_eq!(flush(&mut shell, cx, &mut wakes), None);
    assert_eq!(installs.get(), 2);
    assert_eq!(shell.menus.shortcut_resolutions, 1);
    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("shortcuts", serde_json::json!({"newTab": [""]})),
        from_sync: false,
    })
    .unwrap();
    sync(&mut shell, cx);
    advance(cx, 50);
    assert_eq!(flush(&mut shell, cx, &mut wakes), None);
    assert_eq!(shell.menus.shortcut_resolutions, 2);
    assert!(
        shell
            .menus
            .shortcuts
            .as_ref()
            .unwrap()
            .1
            .bindings("newTab")
            .is_empty()
    );
    crate::global_hotkey::input_source_changed(app);
    sync(&mut shell, cx);
    advance(cx, 50);
    assert_eq!(flush(&mut shell, cx, &mut wakes), None);
    assert_eq!(shell.menus.shortcut_resolutions, 3);
    assert_eq!(installs.get(), 4);
}

#[derive(Default)]
struct NativeMenu {
    bar: engine::macos::menu::MenuBar,
    held: Vec<u64>,
    held_rows: Vec<(String, Option<String>)>,
    built: usize,
    enabled: std::collections::BTreeMap<(String, Option<String>), bool>,
    installs: usize,
    last_set: Vec<(String, bool)>,
    refuses: bool,
}

fn with_held_rows(bar: &engine::macos::menu::MenuBar) -> engine::macos::menu::MenuBar {
    use engine::macos::menu::MenuItem;
    let mut bar = bar.clone();
    for item in bar.menus.iter_mut().flat_map(|menu| &mut menu.items) {
        if let MenuItem::Held(held) = item {
            *item = MenuItem::Submenu(held.menu().clone());
        }
    }
    bar
}

fn commands_in(menu: &engine::macos::menu::Menu) -> Vec<(String, Option<String>)> {
    let bar = engine::macos::menu::MenuBar {
        menus: vec![menu.clone()],
    };
    bar.commands()
        .into_iter()
        .map(|item| (item.command.clone(), item.arg.clone()))
        .collect()
}

impl NativeMenu {
    fn sync(&mut self, shell: &mut super::Shell, cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            shell.sync_menu_with(cx, None, |bar, _, _, _| {
                self.installs += 1;
                self.built = serde_json::to_string(&bar.install_spec(&self.held))
                    .unwrap()
                    .len();
                let kept: Vec<_> = bar
                    .held()
                    .filter(|held| self.held.contains(&held.id()))
                    .flat_map(|held| commands_in(held.menu()))
                    .map(|row| (row.clone(), self.enabled[&row]))
                    .collect();
                self.held = bar.held().map(|held| held.id()).collect();
                self.held_rows = bar
                    .held()
                    .flat_map(|held| commands_in(held.menu()))
                    .collect();
                self.bar = with_held_rows(bar);
                self.enabled = self
                    .bar
                    .commands()
                    .into_iter()
                    .map(|item| ((item.command.clone(), item.arg.clone()), true))
                    .collect();
                self.enabled.extend(kept);
                true
            })
        });
        shell.send_greying(|items| {
            if self.refuses {
                return Err(engine::EngineError::NotStarted);
            }
            for item in items {
                self.last_set.push((item.command.clone(), item.enabled));
                for ((command, arg), enabled) in &mut self.enabled {
                    if *command == item.command && (item.every || *arg == item.arg) {
                        *enabled = item.enabled;
                    }
                }
            }
            Ok(())
        });
        cx.run_until_parked();
    }

    fn settle(&mut self, shell: &mut super::Shell, cx: &mut gpui::TestAppContext) {
        use futures::FutureExt as _;
        self.last_set.clear();
        self.sync(shell, cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.run_until_parked();
        let (_sender, mut wakes) = crate::shell::wake_channel();
        let _ = shell
            .wait_for_pump(&mut wakes, |shell| self.sync(shell, cx))
            .now_or_never();
    }

    fn shows(&self, command: &str, arg: Option<&str>) -> bool {
        self.enabled[&(command.to_owned(), arg.map(str::to_owned))]
    }
}

fn open_window(app: &crate::AppCoordinator, kind: state::windows::WindowKind) -> state::WindowId {
    app.dispatch_action(state::Action::OpenWindow {
        kind,
        profile: None,
        url: None,
        frame: None,
    })
    .unwrap()
    .window
    .unwrap()
}

fn set_loading(app: &crate::AppCoordinator, tab: &state::TabId, loading: bool) {
    app.dispatch_action(state::Action::UpdatePage {
        tab: tab.clone(),
        update: state::actions::PageUpdate {
            loading: Some(loading),
            ..Default::default()
        },
    })
    .unwrap();
}

#[gpui::test]
fn a_page_load_installs_no_hosted_menu_and_greys_stop_when_asked(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    native.settle(&mut shell, cx);
    assert_eq!(native.installs, 1);
    for loading in [true, false, true, false] {
        let syncs = shell.menu_rebuilds();
        set_loading(app, &world.front, loading);
        native.settle(&mut shell, cx);
        assert!(shell.menu_rebuilds() > syncs, "the menu was compared again");
        assert_eq!(native.installs, 1, "loading {loading} installed the bar");
        assert_eq!(native.last_set, [("stop".to_owned(), loading)]);
        assert_eq!(native.shows("stop", None), loading);
        assert_eq!(app.command_enabled("stop", None), loading);
    }
}

#[gpui::test]
fn bookmarks_bar_items_are_grey_while_a_private_window_is_in_front(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::windows::WindowKind;

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    let profile = app.store().snapshot().profile_order[0].to_string();
    let check = |native: &NativeMenu, shown: bool| {
        for arg in ["always", "newTab", "never"] {
            assert_eq!(native.shows("setBookmarksBar", Some(arg)), shown, "{arg}");
        }
        assert!(native.shows("setAppearance", Some("dark")));
    };
    native.settle(&mut shell, cx);
    check(&native, true);
    for _ in 0..2 {
        let private = open_window(app, WindowKind::Incognito);
        native.settle(&mut shell, cx);
        check(&native, false);
        app.dispatch_action(state::Action::CloseWindow { window: private })
            .unwrap();
        world.pump();
        native.settle(&mut shell, cx);
        check(&native, true);
    }
    assert!(!native.shows("moveTabToProfile", Some(&profile)));
}

#[gpui::test]
fn reader_turns_on_in_the_menu_when_only_the_page_check_changed(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    native.settle(&mut shell, cx);
    assert!(!native.shows("toggleReader", None));
    let marks = app.menu_marks(&app.shown_state());
    let page = app
        .store()
        .snapshot()
        .tab(world.front.as_str())
        .unwrap()
        .url
        .clone();
    for available in [true, false] {
        let report = crate::reader::ReaderReport::default();
        let document = app.bridge.lock().readers.document(&world.front);
        app.settle_reader(&world.front, &page, report, Some(available), document);
        native.settle(&mut shell, cx);
        assert_eq!(app.menu_marks(&app.shown_state()), marks);
        assert_eq!(native.installs, 1);
        assert_eq!(native.shows("toggleReader", None), available);
    }
}

#[gpui::test]
fn greying_that_failed_is_sent_again_on_the_next_sync(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    native.settle(&mut shell, cx);
    native.refuses = true;
    set_loading(app, &world.front, true);
    native.settle(&mut shell, cx);
    assert!(!native.shows("stop", None));
    native.refuses = false;
    native.settle(&mut shell, cx);
    assert!(native.shows("stop", None), "nothing else changed");
    assert_eq!(native.last_set, [("stop".to_owned(), true)]);
    assert_eq!(native.installs, 1);
    let syncs = shell.menu_rebuilds();
    native.settle(&mut shell, cx);
    assert_eq!(
        shell.menu_rebuilds(),
        syncs,
        "a sent value is not sent again"
    );
}

#[gpui::test]
fn one_place_stands_for_every_bookmark_folder(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::Action;
    use state::windows::WindowKind;

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    let profile = app.store().snapshot().profile_order[0].clone();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    let mut places = Vec::new();
    for count in [1, 20] {
        for i in 0..count {
            let parent = app
                .dispatch_action(Action::AddBookmarkFolder {
                    profile: profile.clone(),
                    parent: None,
                    title: format!("Folder {count} {i}"),
                    index: None,
                })
                .unwrap()
                .bookmark;
            app.dispatch_action(Action::AddBookmark {
                profile: profile.clone(),
                parent,
                title: format!("Kept {count} {i}"),
                url: format!("https://kept-{count}-{i}.example/"),
            })
            .unwrap();
        }
        native.settle(&mut shell, cx);
        places.push(shell.menus.greying.places());
    }
    assert_eq!(places[0], places[1]);
    let folders = |native: &NativeMenu| -> Vec<bool> {
        native
            .enabled
            .iter()
            .filter(|((command, _), _)| command == "addFolderToSidebar")
            .map(|(_, enabled)| *enabled)
            .collect()
    };
    assert_eq!(folders(&native), [true; 21]);
    open_window(app, WindowKind::LittleArdia);
    native.settle(&mut shell, cx);
    assert_eq!(folders(&native), [false; 21]);
}

fn add_bookmarks(app: &crate::AppCoordinator, count: usize) {
    use state::actions::Action;
    let profile = app.store().snapshot().profile_order[0].clone();
    let other = app
        .store()
        .snapshot()
        .bookmarks_of(&profile)
        .map(|tree| tree.other())
        .unwrap();
    for i in 0..count {
        app.dispatch_action(Action::AddBookmark {
            profile: profile.clone(),
            parent: (i % 2 == 0).then(|| other.clone()),
            title: format!("Saved {i}"),
            url: format!("https://saved-{i}.example/"),
        })
        .unwrap();
    }
}

#[gpui::test]
fn a_menu_install_sends_no_bookmark_it_already_sent(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::Action;

    let mut sizes = Vec::new();
    for count in [10, 1_000] {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = crate::tab_lifecycle::tests::World::new(3);
        let app = &world.app;
        add_bookmarks(app, count);
        let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
        let mut native = NativeMenu::default();
        native.settle(&mut shell, cx);
        let first = native.built;
        let held = native.held.clone();
        app.dispatch_action(Action::ActivateTab {
            tab: world.hidden[0].clone(),
        })
        .unwrap();
        app.dispatch_action(Action::CloseTabs {
            tabs: vec![world.hidden[1].clone()],
            last_closes_window: false,
        })
        .unwrap();
        native.settle(&mut shell, cx);
        assert_eq!(native.installs, 2, "a closed tab changes the History menu");
        assert_eq!(native.held, held);
        assert!(native.built < first);
        assert_eq!(
            native
                .last_set
                .iter()
                .filter(|(command, _)| command == "addFolderToSidebar")
                .count(),
            0
        );
        sizes.push(native.built);
        let saved = native
            .bar
            .commands()
            .into_iter()
            .filter(|item| item.command == "openBookmark")
            .count();
        assert!(saved >= count, "{saved} bookmarks are in the menu");
        add_bookmarks(app, 1);
        native.settle(&mut shell, cx);
        assert_eq!(native.held[0], held[0], "the bar's bookmarks didn't change");
        assert_ne!(native.held[1], held[1], "Other Bookmarks has a new one");
    }
    assert!(
        sizes[1].abs_diff(sizes[0]) < 200,
        "an install grows with the bookmarks: {sizes:?} bytes"
    );
}

#[gpui::test]
fn no_shortcut_belongs_to_a_row_of_the_held_bookmark_menus(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::Action;
    use state::shortcuts::{Platform, Shortcut};

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    add_bookmarks(app, 2);
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut native = NativeMenu::default();
    native.settle(&mut shell, cx);
    let rows: Vec<String> = native
        .held_rows
        .iter()
        .map(|(command, arg)| crate::menu_marks::state_key(command, arg.as_deref()))
        .collect();
    assert!(rows.iter().any(|row| row.starts_with("openBookmark:")));
    for id in &rows {
        app.dispatch_action(Action::SetShortcut {
            id: id.clone(),
            shortcut: Shortcut::parse_glyphs("⌃⌘9"),
        })
        .unwrap();
    }
    let keys = app.store().snapshot().shortcut_map(Platform::Mac);
    for id in &rows {
        assert_eq!(
            keys.bindings_for(id),
            None,
            "{id} needs its key in the menu"
        );
    }
}

#[gpui::test]
fn hosted_greying_answers_as_it_did_when_every_mark_was_stored(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use crate::menu_bridge::native;
    use state::actions::Action;
    use state::windows::WindowKind;

    fn check(
        shell: &mut super::Shell,
        cx: &mut gpui::TestAppContext,
        shown: &mut NativeMenu,
        what: &str,
    ) {
        shown.settle(shell, cx);
        let app = &shell.coordinator;
        let state = app.shown_state();
        let mut context = native::menu_context(&state, &app.recently_closed());
        context.extensions = app.menu_extensions(&state);
        let mut before = native::menu_bar(&context);
        native::add_tile_pin_item(&mut before, app.command_enabled("togglePin", Some("tile")));
        native::apply_marks(&mut before, &app.menu_marks(&state));
        let layer = crate::global_hotkey::live_shift_layer();
        let keys = state.shortcut_map_on(state::shortcuts::Platform::Mac, &layer);
        let windowless = app.has_key_utility() || state.window_order.is_empty();
        native::apply_shortcuts_on(&mut before, &keys, &layer, windowless);
        let (now, before) = (shown.bar.commands(), before.commands());
        assert_eq!(now.len(), before.len(), "{what}");
        for (now, before) in now.into_iter().zip(before) {
            assert_eq!((&now.command, &now.arg), (&before.command, &before.arg));
            if now.command == "noop" {
                continue;
            }
            let arg = now.arg.as_deref();
            let live = app.command_enabled(&now.command, arg);
            let name = format!("{what}: {} {arg:?}", now.command);
            assert_eq!(now.enabled && live, before.enabled && live, "{name}");
            assert_eq!(
                shown.shows(&now.command, arg),
                before.enabled && live,
                "{name}, set in place"
            );
            assert_eq!(now.hidden, before.hidden, "{name}");
        }
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(0);
    let app = &world.app;
    add_bookmarks(app, 6);
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Hosted);
    let mut shown = NativeMenu::default();
    let window = app.store().snapshot().window_order[0].clone();
    let settings = Some(ui::UtilityWindowKind::Settings);
    check(&mut shell, cx, &mut shown, "a finished page");
    for loading in [true, false] {
        set_loading(app, &world.front, loading);
        check(&mut shell, cx, &mut shown, "a page load");
        app.follow_key_utility(settings);
        check(&mut shell, cx, &mut shown, "Settings over a page load");
        app.follow_key_utility(None);
    }
    app.dispatch_action(Action::NewTab {
        window: window.clone(),
        tab: state::actions::NewTab::default(),
    })
    .unwrap();
    check(&mut shell, cx, &mut shown, "an empty tab");
    app.follow_key_utility(settings);
    check(&mut shell, cx, &mut shown, "Settings over an empty tab");
    app.follow_key_utility(None);
    for kind in [WindowKind::Incognito, WindowKind::LittleArdia] {
        let opened = open_window(app, kind);
        check(&mut shell, cx, &mut shown, "another kind of window");
        app.follow_key_utility(settings);
        check(&mut shell, cx, &mut shown, "Settings over another window");
        app.follow_key_utility(None);
        app.dispatch_action(Action::CloseWindow { window: opened })
            .unwrap();
        world.pump();
    }
    app.dispatch_action(Action::CloseWindow { window }).unwrap();
    world.pump();
    app.follow_key_utility(settings);
    check(&mut shell, cx, &mut shown, "Settings with no window");
    for command in ["closeTab", "reload", "stop"] {
        assert!(!shown.shows(command, None), "{command}");
    }
}

#[gpui::test]
fn a_pump_coalesces_tab_switches_into_the_final_tabs_menu(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use state::actions::{Action, PageUpdate};

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = crate::tab_lifecycle::tests::World::new(2);
    let app = &world.app;
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    app.dispatch_quietly(Action::UpdatePage {
        tab: world.hidden[1].clone(),
        update: PageUpdate {
            loading: Some(true),
            ..PageUpdate::default()
        },
    });
    cx.update(|cx| shell.run_pump(cx));
    cx.update(|cx| shell.run_pump(cx));
    let before = shell.menu_rebuilds();
    let signature = shell.menus.signature;
    for tab in world.hidden {
        app.post(move |app| {
            app.dispatch_action(Action::ActivateTab { tab }).unwrap();
        });
    }
    cx.update(|cx| shell.run_pump(cx));
    assert_eq!(shell.menu_rebuilds(), before + 1);
    assert_ne!(shell.menus.signature, signature);
    let menus = cx.update(|cx| cx.get_menus().expect("installed menu bar"));
    let stop_disabled = menus.iter().flat_map(|menu| &menu.items).find_map(|item| {
        let gpui::OwnedMenuItem::Action {
            action, disabled, ..
        } = item
        else {
            return None;
        };
        let command = action.as_any().downcast_ref::<super::MenuCommand>()?;
        (command.command == "stop").then_some(*disabled)
    });
    assert_eq!(stop_disabled, Some(false));
    cx.update(|cx| shell.run_pump(cx));
    assert_eq!(shell.menu_rebuilds(), before + 1);
}

#[gpui::test]
fn sync_menu_skips_scroll_progress_ticks_and_updates_on_real_changes(
    cx: &mut gpui::TestAppContext,
) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use std::sync::Arc;

    use engine::{BrowserEngine, EngineEvent, MockBrowserEngine, PageScrollAck, ViewToken};
    use state::actions::{Action, PageUpdate};
    use state::settings::SettingsPatch;

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-gate"),
    ));
    let mock = Arc::new(MockBrowserEngine::started());
    let engine: Arc<dyn BrowserEngine> = mock.clone();
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    app.start();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    let tab = app.active_tab().expect("active tab");
    let engine_tab = app.engine_tab(&tab).expect("bound tab");
    let profile = app.store().snapshot().profile_order[0].clone();
    let bar = app
        .store()
        .snapshot()
        .bookmarks_of(&profile)
        .expect("bookmark tree")
        .bar();
    for i in 0..100 {
        app.dispatch_action(Action::AddBookmark {
            profile: profile.clone(),
            parent: Some(bar.clone()),
            title: format!("Bookmark {i}"),
            url: format!("https://bm{i}.example/"),
        })
        .expect("bookmark added");
    }
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    let after_setup = shell.menu_rebuilds();
    assert!(after_setup >= 1);

    let view = ViewToken::from_raw(1).expect("view token");
    for i in 0..200 {
        mock.emit(EngineEvent::PageScroll {
            view,
            ack: PageScrollAck::Update,
            consumed: true,
        });
        mock.emit(EngineEvent::StatusText {
            tab: engine_tab,
            text: format!("https://hover{i}.example/"),
        });
        mock.emit(EngineEvent::ProgressChanged {
            tab: engine_tab,
            progress: f64::from(i % 100) / 100.0,
        });
        cx.update(|cx| {
            let _ = shell.run_pump(cx);
        });
    }
    assert_eq!(
        shell.menu_rebuilds(),
        after_setup,
        "scroll, status text, and progress ticks must not rebuild menus"
    );

    app.dispatch_action(Action::AddBookmark {
        profile: profile.clone(),
        parent: Some(bar),
        title: "Fresh Bookmark".into(),
        url: "https://fresh.example/".into(),
    })
    .expect("fresh bookmark");
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    let after_bookmark = shell.menu_rebuilds();
    assert_eq!(
        after_bookmark,
        after_setup + 1,
        "adding a bookmark must rebuild menus immediately"
    );

    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("showBookmarks", false),
        from_sync: false,
    })
    .expect("settings update");
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    let after_setting = shell.menu_rebuilds();
    assert_eq!(
        after_setting,
        after_bookmark + 1,
        "settings changes must rebuild menus immediately"
    );

    app.dispatch_quietly(Action::UpdatePage {
        tab,
        update: PageUpdate {
            loading: Some(true),
            ..PageUpdate::default()
        },
    });
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    let after_loading = shell.menu_rebuilds();
    assert_eq!(
        after_loading,
        after_setting + 1,
        "loading state change must rebuild menus immediately"
    );

    app.follow_key_utility(Some(ui::UtilityWindowKind::Settings));
    cx.update(|cx| {
        shell.sync_menu(cx);
    });
    let after_settings_key = shell.menu_rebuilds();
    assert_eq!(
        after_settings_key,
        after_loading + 1,
        "settings utility focus must rebuild menus immediately"
    );
    app.follow_key_utility(None);
    cx.update(|cx| {
        shell.sync_menu(cx);
    });
    let after_unfocus_settings = shell.menu_rebuilds();
    assert_eq!(after_unfocus_settings, after_settings_key + 1);

    {
        let mut bridge = app.bridge.lock();
        bridge.extension_lists.insert(profile, Vec::new());
        bridge.extension_lists_revision = bridge.extension_lists_revision.wrapping_add(1);
    }
    cx.update(|cx| {
        shell.sync_menu(cx);
    });
    let after_ext = shell.menu_rebuilds();
    assert_eq!(
        after_ext,
        after_unfocus_settings + 1,
        "extension list changes must rebuild menus immediately"
    );

    app.effect(crate::ShellEffect::InstallMenu);
    cx.update(|cx| {
        let _ = shell.run_pump(cx);
    });
    assert_eq!(
        shell.menu_rebuilds(),
        after_ext + 1,
        "InstallMenu must force a menu rebuild"
    );

    let before_stale_check = shell.menu_rebuilds();
    let stale_rev = app.menu_revision().saturating_sub(1);
    let snap = app.store().snapshot();
    let stale_key = shell.menu_sync_key(stale_rev, &snap);
    assert_eq!(
        stale_key.menu_revision, stale_rev,
        "menu_sync_key must store the pre-snapshot revision"
    );
    shell.menus.sync_key = Some(stale_key);
    cx.update(|cx| {
        shell.sync_menu(cx);
    });
    assert_eq!(
        shell.menu_rebuilds(),
        before_stale_check + 1,
        "a cached key with an older revision must trigger a rebuild on the next sync"
    );

    let key_off = super::MenuSyncKey {
        menu_revision: 1,
        live_revision: 1,
        extension_lists_revision: 0,
        shift_layer_epoch: 1,
        focused_window: None,
        command_window: None,
        active_tab: None,
        settings_is_key: false,
        on_top: false,
        active_bound: false,
        peek_bound: false,
        active_reader: None,
        peek_reader: None,
        locale: ui::i18n::Locale::English,
    };
    let key_on = super::MenuSyncKey {
        on_top: true,
        ..key_off.clone()
    };
    assert_ne!(key_off, key_on);
}

#[test]
fn localize_menus_translates_marked_and_tile_pin_items_and_keeps_user_names() {
    use engine::macos::menu::{MenuBookmark, MenuBookmarks, MenuContext, MenuItem, ProfileEntry};
    use ui::i18n::{Locale, with_locale};

    fn find_command_title(items: &[MenuItem], command: &str, arg: Option<&str>) -> Option<String> {
        for item in items {
            match item {
                MenuItem::Command(c) if c.command == command && c.arg.as_deref() == arg => {
                    return Some(c.title.clone());
                }
                MenuItem::Submenu(sub) => {
                    if let Some(found) = find_command_title(&sub.items, command, arg) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn find_submenu_title(items: &[MenuItem], wanted: &str) -> Option<String> {
        for item in items {
            if let MenuItem::Submenu(sub) = item {
                if sub.title == wanted {
                    return Some(sub.title.clone());
                }
                if let Some(found) = find_submenu_title(&sub.items, wanted) {
                    return Some(found);
                }
            }
        }
        None
    }

    with_locale(Locale::SimplifiedChinese, || {
        let context = MenuContext {
            profiles: vec![
                ProfileEntry {
                    id: "p1".into(),
                    title: "General".into(),
                    current: true,
                    swatch: 0x112233,
                },
                ProfileEntry {
                    id: "p2".into(),
                    title: "Work".into(),
                    current: false,
                    swatch: 0x778899,
                },
            ],
            bookmarks: MenuBookmarks {
                recent: Vec::new(),
                bar: vec![MenuBookmark {
                    id: "folder-1".into(),
                    title: "General".into(),
                    url: None,
                    children: Some(vec![MenuBookmark {
                        id: "bm-1".into(),
                        title: "General".into(),
                        url: Some("https://example.com".into()),
                        children: None,
                    }]),
                }],
                other: Vec::new(),
            }
            .into(),
            ..MenuContext::default()
        };
        let mut bar = crate::menu_bridge::native::menu_bar(&context);
        crate::menu_bridge::native::add_tile_pin_item(&mut bar, true);
        let mut marks = crate::menu_marks::MenuMarks::default();
        marks.titles.push(("togglePin".into(), "Unpin".into()));
        marks
            .titles
            .push(("bookmarkPage".into(), "Edit Bookmark\u{2026}".into()));
        crate::menu_bridge::native::apply_marks(&mut bar, &marks);
        super::localize_menus(&mut bar.menus);

        let gpui = super::gpui_menus(&bar);
        let windows_menus: Vec<&str> = gpui
            .iter()
            .filter(|menu| menu.is_windows_menu)
            .map(|menu| menu.name.as_ref())
            .collect();
        assert_eq!(windows_menus, vec!["窗口"]);

        let all: Vec<MenuItem> = bar.menus.into_iter().map(MenuItem::Submenu).collect();
        assert_eq!(
            find_command_title(&all, "togglePin", None).as_deref(),
            Some("取消置顶")
        );
        assert_eq!(
            find_command_title(&all, "togglePin", Some("tile")).as_deref(),
            Some("将置顶标签页移至顶部应用")
        );
        assert_eq!(
            find_command_title(&all, "bookmarkPage", None).as_deref(),
            Some("编辑书签\u{2026}")
        );
        assert_eq!(
            find_command_title(&all, "switchProfile", Some("p1")).as_deref(),
            Some("General")
        );
        assert_eq!(
            find_command_title(&all, "moveTabToProfile", Some("p1")).as_deref(),
            Some("General")
        );
        assert_eq!(
            find_command_title(&all, "openBookmark", Some("bm-1")).as_deref(),
            Some("General")
        );
        assert_eq!(
            find_command_title(&all, "addFolderToSidebar", Some("folder-1")).as_deref(),
            Some("作为分组添加到侧边栏")
        );
        assert_eq!(
            find_submenu_title(&all, "General").as_deref(),
            Some("General")
        );
        assert_eq!(
            find_submenu_title(&all, "书签栏").as_deref(),
            Some("书签栏")
        );
        assert_eq!(
            find_command_title(&all, "moveTabToWindow", Some("new")).as_deref(),
            Some("新建窗口")
        );
    });
}

#[gpui::test]
fn sync_menu_defers_while_native_menu_tracks_and_flushes_after_end(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use std::sync::Arc;

    use engine::{BrowserEngine, EngineEvent, MockBrowserEngine, PageScrollAck, ViewToken};
    use state::actions::Action;
    use state::settings::SettingsPatch;

    fn menus_contain_title(menus: &[gpui::OwnedMenu], needle: &str) -> bool {
        fn item_contains(item: &gpui::OwnedMenuItem, needle: &str) -> bool {
            match item {
                gpui::OwnedMenuItem::Action { name, .. } => name.as_str() == needle,
                gpui::OwnedMenuItem::Submenu(sub) => {
                    sub.name.as_str() == needle
                        || sub.items.iter().any(|child| item_contains(child, needle))
                }
                gpui::OwnedMenuItem::Separator | gpui::OwnedMenuItem::SystemMenu(_) => false,
            }
        }
        menus.iter().any(|menu| {
            menu.name.as_str() == needle
                || menu.items.iter().any(|item| item_contains(item, needle))
        })
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("menu-tracking-defer"),
    ));
    let mock = Arc::new(MockBrowserEngine::started());
    let engine: Arc<dyn BrowserEngine> = mock.clone();
    let app = crate::AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
    let (sender, mut wakes) = futures::channel::mpsc::unbounded::<()>();
    let test_thread = std::thread::current().id();
    app.set_waker(move || {
        if std::thread::current().id() == test_thread {
            let _ = sender.unbounded_send(());
        }
    });
    let mut take_wakes = move || {
        let mut taken = 0;
        while wakes.try_recv().is_ok() {
            taken += 1;
        }
        taken
    };
    crate::popup_host::install(&app);
    app.start();
    let mut shell = super::Shell::new(app.clone(), super::ShellMode::Standalone);
    fn pump_until_idle(cx: &mut gpui::TestAppContext, shell: &mut super::Shell) {
        for _ in 0..32 {
            cx.run_until_parked();
            let opened = cx.update(|cx| shell.run_pump(cx));
            cx.run_until_parked();
            let reopened = cx.update(|cx| shell.run_pump(cx));
            cx.run_until_parked();
            if !opened && !reopened {
                return;
            }
        }
        panic!("the shell pump never went idle");
    }
    pump_until_idle(cx, &mut shell);
    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("showBookmarks", true),
        from_sync: false,
    })
    .expect("settings updated");
    pump_until_idle(cx, &mut shell);
    take_wakes();
    let initial_rebuilds = shell.menu_rebuilds();
    assert!(initial_rebuilds >= 1);
    assert!(!shell.menu_sync_deferred());

    let tab = app.active_tab().expect("active tab");
    let engine_tab = app.engine_tab(&tab).expect("bound tab");
    let profile = app.store().snapshot().profile_order[0].clone();
    let bar = app
        .store()
        .snapshot()
        .bookmarks_of(&profile)
        .expect("bookmark tree")
        .bar();
    let menu_bar_root = 0x1000;
    let popup_root = 0x2000;

    crate::menu_tracking::note_begin(menu_bar_root);
    let view = ViewToken::from_raw(1).expect("view token");
    mock.emit(EngineEvent::PageScroll {
        view,
        ack: PageScrollAck::Update,
        consumed: true,
    });
    mock.emit(EngineEvent::ProgressChanged {
        tab: engine_tab,
        progress: 0.5,
    });
    pump_until_idle(cx, &mut shell);
    take_wakes();
    assert_eq!(shell.menu_rebuilds(), initial_rebuilds);
    assert!(
        !shell.menu_sync_deferred(),
        "unchanged menu state during tracking must not mark a deferred sync"
    );

    app.dispatch_action(Action::AddBookmark {
        profile,
        parent: Some(bar),
        title: "Deferred Menu Bookmark".into(),
        url: "https://deferred.example/".into(),
    })
    .expect("bookmark added");
    assert!(take_wakes() >= 1, "a bookmark change must wake the shell");
    pump_until_idle(cx, &mut shell);
    take_wakes();
    cx.update(|cx| {
        let installed = cx.get_menus().unwrap_or_default();
        assert!(
            !menus_contain_title(&installed, "Deferred Menu Bookmark"),
            "open native menu must not be replaced while tracking"
        );
    });
    assert_eq!(
        shell.menu_rebuilds(),
        initial_rebuilds,
        "sync_menu must not rebuild or install while a native menu is tracking"
    );
    assert!(shell.menu_sync_deferred());

    crate::menu_tracking::note_begin(popup_root);
    assert!(!crate::menu_tracking::note_end(popup_root));
    assert_eq!(
        take_wakes(),
        0,
        "closing an inner menu while the menu bar stays open must not wake a flush"
    );
    assert!(crate::popup_host::menu_open());

    assert!(crate::menu_tracking::note_end(menu_bar_root));
    assert!(
        take_wakes() >= 1,
        "ending outermost menu tracking must wake the shell to flush deferred sync"
    );
    pump_until_idle(cx, &mut shell);
    take_wakes();
    cx.update(|cx| {
        let installed = cx.get_menus().unwrap_or_default();
        assert!(
            menus_contain_title(&installed, "Deferred Menu Bookmark"),
            "the wake from the menu close must install the deferred change"
        );
    });
    assert_eq!(shell.menu_rebuilds(), initial_rebuilds + 1);
    assert!(!shell.menu_sync_deferred());

    pump_until_idle(cx, &mut shell);
    take_wakes();
    assert_eq!(
        shell.menu_rebuilds(),
        initial_rebuilds + 1,
        "flushed sync must not trigger another rebuild on the next pump"
    );

    let before_layout = state::shortcuts::ShiftLayer::from_keys([('1', '!')]);
    let after_layout = state::shortcuts::ShiftLayer::from_keys([('1', '"')]);
    crate::global_hotkey::hold_shift_layer(before_layout.clone());
    cx.update(|cx| {
        ui::keybindings::set_shift_layer(before_layout, cx);
        cx.set_menus(Vec::new());
    });
    crate::menu_tracking::note_begin(menu_bar_root);
    crate::global_hotkey::input_source_changed(&app);
    assert!(
        take_wakes() >= 1,
        "an input source change must wake the shell"
    );
    crate::global_hotkey::hold_shift_layer(after_layout);
    pump_until_idle(cx, &mut shell);
    take_wakes();
    cx.update(|cx| {
        assert_eq!(
            ui::keybindings::shift_layer(cx).typed_with_shift('1'),
            Some('"'),
            "GPUI key handling must take the new layout while a native menu tracks"
        );
        assert!(
            cx.get_menus().unwrap_or_default().is_empty(),
            "an input source change must not reinstall the open menu bar"
        );
    });
    assert!(crate::popup_host::menu_open());
    assert!(shell.menu_sync_deferred());

    assert!(crate::menu_tracking::note_end(menu_bar_root));
    assert!(take_wakes() >= 1);
    pump_until_idle(cx, &mut shell);
    take_wakes();
    cx.update(|cx| {
        assert!(
            menus_contain_title(
                &cx.get_menus().unwrap_or_default(),
                "Deferred Menu Bookmark"
            ),
            "a layout-only change must reinstall the menu bar once tracking ends"
        );
    });
    assert!(!shell.menu_sync_deferred());
}
