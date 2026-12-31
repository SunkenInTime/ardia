use std::sync::Arc;
use std::time::Duration;

use engine::mock::MockCall;
use engine::{EngineError, EngineEvent, MockBrowserEngine};
use gpui::Image;
use state::ids::IdGen;
use state::model::{PageKind, TabPage, TabPin};
use state::persistence::session::{LoadOptions, SessionData};
use state::pin_handoff::RENEWAL_WAIT;
use state::tabs::Tab;
use state::windows::{BrowserWindow, WindowKind};
use state::{Action, BrowserState, BrowserStore, NewTab, TabId, WindowId};
use ui::UiHost;

use crate::control_scope::{ControlScope, Entered};
use crate::coordinator::{AppCoordinator, LocalTask};
use crate::held_clock_tests::HeldClock;

const SHOT: &str = "Page.captureScreenshot";
const SECOND: Duration = Duration::from_secs(1);
const HALF: Duration = Duration::from_millis(500);

struct World {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    first: WindowId,
    second: WindowId,
    plain: TabId,
    page: TabId,
    clock: HeldClock,
    _scope: Entered,
}

fn with_a_shared_pin() -> (BrowserState, WindowId, WindowId) {
    let mut state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 1);
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    };
    let opened = state.apply(open, 0, &IdGen::with_launch("seed"));
    let first = opened.expect("done").window.expect("a window");
    let second = WindowId::new("w-second");
    let profile = state.windows[&first].profile_id.clone();
    let tab = |id: &str, window: &WindowId, url: &str, at| {
        Tab::new(TabId::new(id), window.clone(), profile.clone(), url, at)
    };
    let mut held = tab("pin-a", &first, "https://mail.example/", 10);
    held.pin = Some(TabPin::TILE);
    let mut copy = tab("pin-b", &second, "https://mail.example/", 0);
    copy.pin = Some(TabPin::TILE);
    copy.pin_key = Some("pin-a".into());
    copy.page = TabPage::ASLEEP;
    let plain = tab("plain", &second, "https://plain.example/", 0);
    for tab in [held, copy, plain] {
        Arc::make_mut(&mut state.tabs).insert(tab.id.clone(), Arc::new(tab));
    }
    let mut one = (*state.windows[&first]).clone();
    one.tab_ids.insert(0, TabId::new("pin-a"));
    one.active_tab_ids
        .insert(profile.clone(), TabId::new("pin-a"));
    let mut two = BrowserWindow::new(second.clone(), WindowKind::Main, profile.clone(), 0);
    two.tab_ids = vec![TabId::new("pin-b"), TabId::new("plain")];
    two.active_tab_ids.insert(profile, TabId::new("plain"));
    for window in [one, two] {
        Arc::make_mut(&mut state.windows).insert(window.id.clone(), Arc::new(window));
    }
    Arc::make_mut(&mut state.window_order).push(second.clone());
    Arc::make_mut(&mut state.focus_order).push(second.clone());
    (state, first, second)
}

impl World {
    fn before_switch() -> World {
        let scope = ControlScope::isolated();
        let (state, first, second) = with_a_shared_pin();
        let ids = IdGen::with_launch("renewal");
        let store = Arc::new(BrowserStore::in_memory(state, ids));
        let engine = Arc::new(MockBrowserEngine::started());
        let config = crate::CoordinatorConfig {
            scratch: true,
            ..crate::CoordinatorConfig::default()
        };
        let app = AppCoordinator::new(store, engine.clone(), config);
        app.set_waker(|| {});
        app.start();
        let world = World {
            app,
            engine,
            first,
            second,
            plain: TabId::new("plain"),
            page: TabId::new("pin-a"),
            clock: HeldClock::start(),
            _scope: scope,
        };
        world.settle();
        assert_eq!(world.shots(), 0);
        world.pictures_work(true);
        world
    }

    fn new() -> World {
        let world = Self::before_switch();
        world.act(Action::SelectTabAt {
            window: world.second.clone(),
            index: Some(0),
        });
        let state = world.app.store().snapshot();
        let shown = |window: &WindowId| state.active_tab(window.as_str()).expect("a tab");
        assert_eq!(shown(&world.second).id, world.page, "the page moves over");
        let kind = &shown(&world.first).page.kind;
        assert!(matches!(kind, PageKind::Frozen { .. }), "{kind:?}");
        assert_eq!(world.shots(), 1);
        world.picture();
        world
    }

    fn pictures_work(&self, work: bool) {
        self.engine.set_devtools_handler(SHOT, move |_, _| {
            if work {
                Ok(serde_json::json!({ "data": "AAAA" }))
            } else {
                Err(EngineError::failed("nothing painted"))
            }
        });
    }

    fn settle(&self) {
        for _ in 0..16 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn act(&self, action: Action) {
        self.app.dispatch_action(action).expect("done");
        self.settle();
    }

    fn show(&self, tab: &TabId) {
        self.act(Action::ActivateTab { tab: tab.clone() });
    }

    fn passes(&self, time: Duration) {
        assert_eq!(time.as_millis() % HALF.as_millis(), 0);
        for _ in 0..time.as_millis() / HALF.as_millis() {
            self.clock.advance(HALF);
            self.settle();
        }
    }

    fn loads(&self, loading: bool) {
        let tab = self.app.engine_tab(&self.page).expect("its page");
        self.engine
            .emit(EngineEvent::LoadingChanged { tab, loading });
        self.settle();
    }

    fn goes_to(&self, url: &str) {
        let tab = self.app.engine_tab(&self.page).expect("its page");
        self.engine.push_same_document(tab, url).expect("open");
        self.settle();
    }

    fn shots(&self) -> usize {
        let calls = self.engine.calls();
        let shots = calls
            .iter()
            .filter(|call| matches!(call, MockCall::DevTools(_, method, _) if method == SHOT));
        shots.count()
    }

    fn picture(&self) -> Arc<Image> {
        self.app.frozen_picture(&self.first).expect("a picture")
    }
}

#[test]
fn the_picture_follows_the_page_after_a_link_a_new_address_and_a_reload() {
    for (what, loads, moves, pictures) in [
        ("a link", true, true, 2),
        ("a new address", false, true, 1),
        ("a reload", true, false, 2),
    ] {
        let world = World::new();
        let old = world.picture();
        if loads {
            world.loads(true);
        }
        if moves {
            world.goes_to("https://mail.example/next");
        }
        if loads {
            world.loads(false);
        }
        world.passes(RENEWAL_WAIT - SECOND);
        assert_eq!(world.shots(), 1, "{what}: too early");
        assert!(Arc::ptr_eq(&old, &world.picture()), "{what}");
        world.passes(SECOND);
        assert_eq!(world.shots(), 2, "{what}: one new picture");
        assert!(!Arc::ptr_eq(&old, &world.picture()), "{what}: it is shown");
        world.passes(RENEWAL_WAIT * 4);
        assert_eq!(world.shots(), 1 + pictures, "{what}: and no more");
    }
}

#[test]
fn an_address_that_changes_shortly_before_the_picture_brings_one_more() {
    let world = World::new();
    world.goes_to("https://mail.example/1");
    world.passes(RENEWAL_WAIT - HALF);
    world.goes_to("https://mail.example/2");
    world.passes(HALF);
    assert_eq!(world.shots(), 2);
    let early = world.picture();
    world.passes(RENEWAL_WAIT - HALF);
    assert_eq!(world.shots(), 2);
    world.passes(HALF);
    assert_eq!(world.shots(), 3, "a full wait after the last change");
    assert!(!Arc::ptr_eq(&early, &world.picture()));
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 3);
}

#[test]
fn a_quiet_page_with_pictures_in_two_windows_is_left_alone() {
    let world = World::new();
    let opened = world.app.dispatch_action(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    });
    let window = opened.expect("done").window.expect("a third window");
    world.settle();
    world.act(Action::SelectTabAt {
        window,
        index: Some(0),
    });
    assert!(world.app.frozen_picture(&world.first).is_some());
    assert!(world.app.frozen_picture(&world.second).is_some());
    let before = world.shots();
    world.goes_to("https://mail.example/1");
    world.passes(HALF);
    world.goes_to("https://mail.example/2");
    world.passes(RENEWAL_WAIT * 3);
    assert_eq!(world.shots(), before + 4, "two in each window");
    world.passes(RENEWAL_WAIT * 6);
    assert_eq!(world.shots(), before + 4, "and no more");
}

#[test]
fn a_page_that_never_rests_is_pictured_once_per_wait() {
    let world = World::new();
    for second in 0..20 {
        world.goes_to(&format!("https://mail.example/{second}"));
        world.passes(SECOND);
    }
    assert_eq!(world.shots(), 1 + 4);
    world.goes_to("https://mail.example/last");
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 1 + 6, "until a wait passed without a change");
}

#[test]
fn a_page_that_loads_for_long_is_pictured_on_the_way_and_at_the_end() {
    let world = World::new();
    world.loads(true);
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 2);
    world.loads(false);
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 3);
}

#[test]
fn an_address_that_changes_while_a_click_takes_the_picture_is_not_missed() {
    for changes in [false, true] {
        let world = World::new();
        let (revision, begun) = world.app.store.current();
        let copy = begun.active_tab(world.first.as_str()).expect("a tab");
        let handoffs = |app: &AppCoordinator| {
            let mut bridge = app.bridge.lock();
            bridge.pin_handoffs.begin(&begun, &copy.id, revision)
        };
        let click = handoffs(&world.app).expect("a click");
        if changes {
            world.goes_to("https://mail.example/next");
        }
        let picture = Arc::new(Image::from_bytes(gpui::ImageFormat::Jpeg, vec![0]));
        world
            .app
            .picture_taken(click.clone(), begun.clone(), Some(picture));
        world.app.commit_handoff(click, begun.clone());
        world.settle();
        assert_eq!(world.shots(), 1 + usize::from(changes));
    }
}

#[test]
fn an_address_that_changes_before_the_first_picture_is_there_is_not_missed() {
    let world = World::new();
    let tasks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = tasks.clone();
    world
        .app
        .attach_spawner(move |task| sink.borrow_mut().push(task));
    world.act(Action::SelectTabAt {
        window: world.first.clone(),
        index: Some(0),
    });
    world.goes_to("https://mail.example/next");
    let wakes = crate::test_fixtures::count_wakes_on_this_thread(&world.app);
    let finish = || {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let held: Vec<LocalTask> = std::mem::take(&mut *tasks.borrow_mut());
        for mut task in held {
            if task.as_mut().poll(&mut context).is_pending() {
                tasks.borrow_mut().push(task);
            }
        }
    };
    finish();
    assert!(world.app.frozen_picture(&world.second).is_some());
    assert!(wakes.load(std::sync::atomic::Ordering::SeqCst) > 0);
    world.settle();
    world.passes(RENEWAL_WAIT);
    finish();
    assert_eq!(world.shots(), 3);
}

#[test]
fn a_page_behind_another_tab_is_left_alone_until_it_is_in_front() {
    let world = World::new();
    world.show(&world.plain);
    world.goes_to("https://mail.example/next");
    world.loads(true);
    world.loads(false);
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 1);
    world.show(&world.page);
    world.passes(RENEWAL_WAIT);
    assert_eq!(world.shots(), 2);
}

#[test]
fn a_wait_comes_to_nothing_once_the_picture_is_gone() {
    for closes in [true, false] {
        let world = World::new();
        world.goes_to("https://mail.example/next");
        let window = world.first.clone();
        if closes {
            world.act(Action::CloseWindow { window });
        } else {
            let tab = NewTab::default();
            world.act(Action::NewTab { window, tab });
        }
        world.passes(RENEWAL_WAIT * 4);
        assert_eq!(world.shots(), 1, "closes: {closes}");
        assert!(world.app.engine_tab(&world.page).is_some());
    }
}

#[test]
fn a_picture_that_fails_leaves_the_old_one_and_is_not_repeated() {
    let world = World::new();
    let old = world.picture();
    world.pictures_work(false);
    world.goes_to("https://mail.example/next");
    world.passes(RENEWAL_WAIT * 4);
    assert_eq!(world.shots(), 2);
    assert!(Arc::ptr_eq(&old, &world.picture()));
    world.pictures_work(true);
    world.goes_to("https://mail.example/later");
    world.passes(RENEWAL_WAIT);
    assert_eq!(world.shots(), 3);
    assert!(!Arc::ptr_eq(&old, &world.picture()));
}

#[test]
fn a_page_that_starts_and_ends_loads_is_pictured_once_per_wait() {
    for (first_loads, load, rest) in [
        (false, HALF, HALF),
        (true, HALF, HALF),
        (false, SECOND, HALF),
        (true, SECOND, HALF),
    ] {
        let world = World::new();
        if first_loads {
            world.loads(true);
            world.act(Action::SelectTabAt {
                window: world.first.clone(),
                index: Some(0),
            });
            assert!(world.app.frozen_picture(&world.second).is_some());
        }
        let before = world.shots();
        for _ in 0..20_000 / (load + rest).as_millis() {
            world.loads(true);
            world.passes(load);
            world.loads(false);
            world.passes(rest);
        }
        let busy = world.shots() - before;
        world.passes(RENEWAL_WAIT * 4);
        let quiet = world.shots() - before - busy;
        println!("LOADS first {first_loads}, {load:?}: {busy} in 20 s, {quiet} afterwards");
        let most = 4 + usize::from(first_loads);
        assert!(busy <= most, "{first_loads}: {busy}");
        assert!(quiet <= 2, "{first_loads}: {quiet} afterwards");
    }
}

#[test]
fn a_renewal_whose_timer_does_not_start_is_tried_again() {
    let mut woken = Vec::new();
    for refused in [false, true] {
        let world = World::new();
        let wakes = crate::test_fixtures::count_wakes_on_this_thread(&world.app);
        if refused {
            world.clock.refuse_next();
        }
        world.goes_to("https://mail.example/next");
        world.goes_to("https://mail.example/later");
        world.passes(RENEWAL_WAIT * 4);
        assert!(world.shots() > 1, "refused {refused}: a new picture");
        world.goes_to("https://mail.example/last");
        let before = world.shots();
        world.passes(RENEWAL_WAIT);
        assert_eq!(world.shots(), before + 1, "refused {refused}");
        world.passes(RENEWAL_WAIT * 4);
        woken.push(wakes.load(std::sync::atomic::Ordering::SeqCst));
    }
    println!("WAKES with a timer {}, refused once {}", woken[0], woken[1]);
    assert!(woken[1] <= woken[0], "it doesn't wake the app itself");
}

#[test]
fn commands_during_pin_capture_act_on_the_incoming_page() {
    for command in ["closeTab", "reload", "forceReload"] {
        for pictured in [false, true] {
            let world = World::before_switch();
            let app = &world.app;
            let page = app.engine_tab(&world.page).unwrap();
            let (revision, before) = app.store.current();
            let request = {
                let mut bridge = app.bridge.lock();
                let handoffs = &mut bridge.pin_handoffs;
                let request = handoffs
                    .begin(&before, &TabId::new("pin-b"), revision)
                    .unwrap();
                if pictured {
                    let picture = Arc::new(Image::from_bytes(gpui::ImageFormat::Jpeg, vec![0]));
                    handoffs.bridge(&request, picture);
                }
                request
            };
            let start = world.engine.calls().len();
            app.run_command_at(command, None, Some(world.second.clone()), None)
                .unwrap();
            let after = app.store.snapshot();
            assert!(
                after.tabs.contains_key(&world.plain),
                "{command} closed the outgoing tab"
            );
            assert!(!app.bridge.lock().pin_handoffs.bridged(&world.first));
            app.commit_handoff(request, before);
            world.settle();
            let settled = app.store.snapshot();
            assert_eq!(
                settled.tabs.len(),
                after.tabs.len(),
                "a late move added a tab"
            );
            if command == "closeTab" {
                assert!(app.engine_tab(&world.page).is_none());
                assert_eq!(
                    settled.active_tab(world.second.as_str()).unwrap().id,
                    world.plain
                );
            } else {
                assert_eq!(
                    after.active_tab(world.second.as_str()).unwrap().id,
                    world.page
                );
                let calls = world.engine.calls();
                let reloads: Vec<_> = calls[start..]
                    .iter()
                    .filter_map(|call| match call {
                        MockCall::Tab(tab, engine::TabCommand::Reload) => Some((*tab, false)),
                        MockCall::Tab(tab, engine::TabCommand::ReloadIgnoringCache) => {
                            Some((*tab, true))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(reloads, [(page, command == "forceReload")]);
            }
        }
    }
}

#[gpui::test]
fn close_shortcut_during_pin_capture_keeps_the_outgoing_tab(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    let world = World::before_switch();
    let app = &world.app;
    let target = ui::OpenWindowTarget {
        window_id: world.second.clone(),
        ..Default::default()
    };
    let handle = cx
        .update(|cx| ui::open_browser_window(app.clone(), target, cx))
        .unwrap();
    cx.run_until_parked();
    let tasks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = tasks.clone();
    app.attach_spawner(move |task| sink.borrow_mut().push(task));
    world.show(&TabId::new("pin-b"));
    assert_eq!(
        app.store
            .snapshot()
            .active_tab(world.second.as_str())
            .unwrap()
            .id,
        world.plain
    );
    let close = ui::keybindings::RunCommand {
        id: "closeTab".into(),
        shortcut_modifiers: None,
    };
    handle
        .update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(close), cx)
        })
        .unwrap();
    cx.run_until_parked();
    let after = app.store.snapshot();
    assert!(after.tabs.contains_key(&world.plain));
    assert!(!after.tabs[&world.page].page.has_page());
    handle
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    app.begin_shutdown();
}

#[test]
fn only_an_implicit_command_in_the_destination_finishes_pin_capture() {
    let world = World::before_switch();
    let app = &world.app;
    let (revision, before) = app.store.current();
    let request = app
        .bridge
        .lock()
        .pin_handoffs
        .begin(&before, &TabId::new("pin-b"), revision)
        .unwrap();
    for (window, tab) in [
        (&world.first, None),
        (&world.second, Some(world.plain.clone())),
    ] {
        app.run_command_at("reload", None, Some(window.clone()), tab)
            .unwrap();
        assert!(
            app.bridge
                .lock()
                .pin_handoffs
                .still_wanted(&request, &app.store.snapshot())
        );
    }
    app.for_ui(Some(world.second.clone()), "reload", None)
        .unwrap();
    assert_eq!(
        app.store
            .snapshot()
            .active_tab(world.second.as_str())
            .unwrap()
            .id,
        world.page
    );
}

#[test]
fn close_dismisses_an_open_bar_before_finishing_pin_capture() {
    let world = World::before_switch();
    let window = world.second.clone();
    world.act(Action::SetCommandBar {
        window: window.clone(),
        state: state::windows::CommandBarState {
            open: true,
            ..Default::default()
        },
    });
    let app = &world.app;
    let (revision, before) = app.store.current();
    assert!(before.windows[&window].chrome.command_bar.open);
    let request = app
        .bridge
        .lock()
        .pin_handoffs
        .begin(&before, &TabId::new("pin-b"), revision)
        .unwrap();
    app.run_command_at("closeTab", None, Some(window.clone()), None)
        .unwrap();
    app.commit_handoff(request, before);
    world.settle();
    let after = app.store.snapshot();
    assert!(!after.windows[&window].chrome.command_bar.open);
    assert_eq!(after.active_tab(window.as_str()).unwrap().id, world.plain);
    assert_eq!(
        after.active_tab(world.first.as_str()).unwrap().id,
        world.page
    );
    assert!(after.tabs[&world.page].page.has_page());
}
