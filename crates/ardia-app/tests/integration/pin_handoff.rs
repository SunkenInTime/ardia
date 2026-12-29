use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ardia_app::control_scope::ControlScope;
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, EngineEvent, MockBrowserEngine};
use ardia_state::actions::Action;
use ardia_state::ids::IdGen;
use ardia_state::model::{PageKind, TabPage, TabPin};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::splits::SplitSide;
use ardia_state::tabs::Tab;
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{BrowserState, BrowserStore, TabId, WindowId};
use ardia_ui::UiHost;
use ardia_ui::host_data::HostTopics;
use ardia_ui::msg::Msg;
use ardia_ui::popovers::context_menu::{MenuEntry, find};
use ardia_ui::popovers::menu_items::tab_menu_full;
use ardia_ui::popovers::tab_menu_extras::TabExtras;

use crate::common::fresh_state;

pub(super) fn shared_pin_state() -> (BrowserState, WindowId, WindowId) {
    let mut s = fresh_state();
    let ids = IdGen::with_launch("seed");
    let w1 = s
        .apply(
            Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            },
            0,
            &ids,
        )
        .expect("a window opens")
        .window
        .expect("the new window");
    let profile = s.windows[&w1].profile_id.clone();
    let w2 = WindowId::new("w-second");
    let mut held = Tab::new(
        TabId::new("pin-a"),
        w1.clone(),
        profile.clone(),
        "https://mail.example.com/",
        10,
    );
    held.pin = Some(TabPin::TILE);
    held.title = "Mail".into();
    let mut copy = Tab::new(
        TabId::new("pin-b"),
        w2.clone(),
        profile.clone(),
        "https://mail.example.com/",
        0,
    );
    copy.pin = Some(TabPin::TILE);
    copy.pin_key = Some("pin-a".into());
    copy.page = TabPage::ASLEEP;
    let other = Tab::new(
        TabId::new("plain"),
        w2.clone(),
        profile.clone(),
        "https://x.example.com/",
        0,
    );
    let tabs = Arc::make_mut(&mut s.tabs);
    for t in [held, copy, other] {
        tabs.insert(t.id.clone(), Arc::new(t));
    }
    let mut first = (*s.windows[&w1]).clone();
    first.tab_ids.insert(0, TabId::new("pin-a"));
    first
        .active_tab_ids
        .insert(profile.clone(), TabId::new("pin-a"));
    let mut second = BrowserWindow::new(w2.clone(), WindowKind::Main, profile.clone(), 0);
    second.tab_ids = vec![TabId::new("pin-b"), TabId::new("plain")];
    second.active_tab_ids.insert(profile, TabId::new("plain"));
    let windows = Arc::make_mut(&mut s.windows);
    windows.insert(w1.clone(), Arc::new(first));
    windows.insert(w2.clone(), Arc::new(second));
    Arc::make_mut(&mut s.window_order).push(w2.clone());
    Arc::make_mut(&mut s.focus_order).push(w2.clone());
    (s, w1, w2)
}

fn pump(app: &AppCoordinator) {
    for _ in 0..16 {
        app.poll_parked();
        if app.pump().rounds == 0 && app.poll_parked() == 0 {
            break;
        }
    }
}

#[test]
fn activating_a_pinned_copy_moves_the_live_page_and_freezes_the_other_window() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let store = Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("pin")));
    let engine = Arc::new(MockBrowserEngine::started());
    let shared: Arc<dyn BrowserEngine> = engine.clone();
    let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
    let clicked = Instant::now();
    app.set_clock(move || clicked);
    app.set_waker(|| {});
    app.start();
    pump(&app);
    let live = app
        .engine_tab(&TabId::new("pin-a"))
        .expect("the pin has a page");
    assert!(app.engine_tab(&TabId::new("pin-b")).is_none());

    app.dispatch(Action::ActivateTab {
        tab: TabId::new("pin-b"),
    });
    pump(&app);

    let s = app.store().snapshot();
    assert_eq!(s.tabs[&TabId::new("pin-a")].window_id, w2);
    assert_eq!(
        s.active_tab(w2.as_str()).map(|t| t.id.as_str()),
        Some("pin-a")
    );
    assert_eq!(s.tabs[&TabId::new("pin-b")].window_id, w1);
    assert_eq!(
        s.tabs[&TabId::new("pin-b")].page.kind,
        PageKind::Frozen {
            holder: TabId::new("pin-a")
        }
    );
    assert_eq!(app.engine_tab(&TabId::new("pin-a")), Some(live));
    assert!(
        app.engine_tab(&TabId::new("pin-b")).is_none(),
        "a frozen copy never opens its own page"
    );
    assert!(app.frozen_picture(&w2).is_none());

    let window = app.engine_window(&w2).unwrap();
    let previous = app.engine_tab(&TabId::new("plain")).unwrap();
    assert_eq!(engine.active_tab(window), Some(live));
    app.set_clock(move || clicked + Duration::from_millis(35));
    engine.activate_tab(window, previous).unwrap();
    pump(&app);
    assert_eq!(
        app.store()
            .snapshot()
            .active_tab(w2.as_str())
            .map(|t| t.id.as_str()),
        Some("pin-a"),
        "a late selection must not undo the switch to the live pin"
    );
    assert_eq!(engine.active_tab(window), Some(live));
}

#[test]
fn duplicating_a_frozen_pin_during_its_first_load_uses_the_holders_latest_request() {
    let _scope = ControlScope::isolated();
    let next = "https://mail.example.com/inbox";
    for background in [false, true] {
        for initial in ["", ardia_state::tabs::BLANK_ADDRESS] {
            let (state, w1, w2) = shared_pin_state();
            let it = Pictured::new(state, w1, w2);
            let holder = TabId::new("pin-a");
            let frozen = TabId::new("pin-b");
            it.act(Action::SelectTabAt {
                window: it.w2.clone(),
                index: Some(0),
            });
            it.assert_pictured(&it.w1, "selecting the pin in the second window");
            let page = it.app.engine_tab(&holder).unwrap();
            it.app
                .store()
                .dispatch(Action::Navigate {
                    tab: holder.clone(),
                    input: next.into(),
                })
                .unwrap();
            it.engine.start_over_unloaded(page, initial);
            let state = it.app.store().snapshot();
            assert_eq!(state.tabs[&holder].page.navigation(), Some(next));
            assert_eq!(state.tabs[&frozen].url, "https://mail.example.com/");
            assert_eq!(
                state.tabs[&frozen].page.kind,
                PageKind::Frozen {
                    holder: holder.clone()
                }
            );

            let copy = it
                .app
                .dispatch_action(Action::DuplicateTab {
                    tab: frozen,
                    background,
                })
                .unwrap()
                .tab
                .unwrap();
            pump(&it.app);
            let copied = it.app.engine_tab(&copy).unwrap();
            assert_eq!(it.engine.tab_info(copied).unwrap().committed_url, next);
            let state = it.app.store().snapshot();
            assert_eq!(state.tabs[&copy].window_id, it.w1);
            assert_eq!(state.tabs[&copy].url, next);
            assert_eq!(it.app.engine_tab(&holder), Some(page));
        }
    }
}

#[test]
fn a_copy_of_a_frozen_pin_clones_the_tab_holding_its_page() {
    let (state, w1, _) = shared_pin_state();
    let store = Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("pin")));
    let engine = Arc::new(MockBrowserEngine::started());
    let shared: Arc<dyn BrowserEngine> = engine.clone();
    let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
    app.set_waker(|| {});
    app.start();
    pump(&app);
    let live = app
        .engine_tab(&TabId::new("pin-a"))
        .expect("the pin has a page");
    engine
        .load_url(live, "https://mail.example.com/inbox", true)
        .expect("the pin moves on");
    pump(&app);
    app.dispatch(Action::ActivateTab {
        tab: TabId::new("pin-b"),
    });
    pump(&app);
    assert!(matches!(
        app.store().snapshot().tabs[&TabId::new("pin-b")].page.kind,
        PageKind::Frozen { .. }
    ));

    let copy = app
        .dispatch_action(Action::DuplicateTab {
            tab: TabId::new("pin-b"),
            background: true,
        })
        .expect("the copy is made")
        .tab
        .expect("the copy");
    pump(&app);

    let urls = |tab| {
        engine
            .navigation_entries(tab)
            .expect("its history")
            .into_iter()
            .map(|entry| entry.url)
            .collect::<Vec<_>>()
    };
    let copied = app.engine_tab(&copy).expect("the copy has a page");
    assert_eq!(urls(copied), urls(live));
    assert!(urls(copied).len() > 1, "the history comes along");
    assert_eq!(app.store().snapshot().tabs[&copy].window_id, w1);
}

fn choose_open_in_split_view(app: &AppCoordinator, window: &WindowId, tab: &TabId) {
    let s = app.store().snapshot();
    let entries = tab_menu_full(&s, &s.windows[window], tab, &[], &TabExtras::default());
    let Some(MenuEntry::Item(item)) = find(&entries, &["Open in Split View"]) else {
        panic!("the menu offers a split: {entries:?}");
    };
    for msg in item.msgs.clone() {
        match msg {
            Msg::Store(action) => app.dispatch(action),
            Msg::Command(id) if id == "openSplitPane" => app.dispatch(Action::OpenSplitPane {
                window: window.clone(),
                side: SplitSide::Right,
                url: None,
            }),
            other => panic!("an unexpected step: {other:?}"),
        }
    }
}

fn shared_row_app() -> (Arc<AppCoordinator>, WindowId, WindowId) {
    let (mut state, w1, w2) = shared_pin_state();
    let tabs = Arc::make_mut(&mut state.tabs);
    for id in ["pin-a", "pin-b"].map(TabId::new) {
        let mut row = (*tabs[&id]).clone();
        row.pin = Some(TabPin::Row);
        tabs.insert(id, Arc::new(row));
    }
    let store = Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("pin")));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(store, engine, CoordinatorConfig::default());
    app.set_waker(|| {});
    app.start();
    pump(&app);
    (app, w1, w2)
}

type ParkedTasks =
    std::rc::Rc<std::cell::RefCell<Vec<futures::future::LocalBoxFuture<'static, ()>>>>;

fn park_tasks(app: &AppCoordinator) -> ParkedTasks {
    let parked = ParkedTasks::default();
    let sink = parked.clone();
    app.attach_spawner(move |task| sink.borrow_mut().push(task));
    parked
}

fn finish_parked(app: &AppCoordinator, parked: &ParkedTasks) {
    for _ in 0..16 {
        let tasks = std::mem::take(&mut *parked.borrow_mut());
        if tasks.is_empty() {
            break;
        }
        for task in tasks {
            futures::executor::block_on(task);
        }
        pump(app);
    }
}

#[test]
fn open_in_split_view_splits_the_clicked_pin_when_another_window_holds_its_page() {
    let _scope = ControlScope::isolated();
    let (app, w1, w2) = shared_row_app();
    let live = app
        .engine_tab(&TabId::new("pin-a"))
        .expect("the first window shows the pin");

    let parked = park_tasks(&app);

    choose_open_in_split_view(&app, &w2, &TabId::new("pin-b"));
    assert!(
        app.store().snapshot().splits.is_empty(),
        "nothing is split while the page is still in the other window"
    );
    finish_parked(&app, &parked);

    let s = app.store().snapshot();
    assert!(
        s.split_of("plain").is_none(),
        "the tab that was in view stays as it was"
    );
    let split = s.split_of("pin-a").expect("the clicked pin is split");
    assert_eq!(split.window_id, w2);
    let panes = split.tab_ids();
    assert_eq!(panes.len(), 2);
    assert_eq!(panes[0], TabId::new("pin-a"));
    assert_eq!(
        s.active_tab(w2.as_str()).map(|t| t.id.clone()),
        Some(panes[1].clone()),
        "the empty pane is ready for typing"
    );
    assert_eq!(
        app.engine_tab(&TabId::new("pin-a")),
        Some(live),
        "the open page came along and wasn't loaded again"
    );
    assert_eq!(s.tabs[&TabId::new("pin-b")].window_id, w1);
}

#[test]
fn a_pin_isnt_split_after_all_when_another_tab_is_picked_first() {
    let _scope = ControlScope::isolated();
    let (app, _w1, w2) = shared_row_app();
    let parked = park_tasks(&app);
    let extra = app
        .dispatch_action(Action::NewTab {
            window: w2.clone(),
            tab: ardia_state::NewTab {
                url: Some("https://y.example.com/".into()),
                background: true,
                ..Default::default()
            },
        })
        .expect("a third tab")
        .tab
        .expect("the third tab");

    choose_open_in_split_view(&app, &w2, &TabId::new("pin-b"));
    app.dispatch(Action::ActivateTab { tab: extra.clone() });
    finish_parked(&app, &parked);

    let s = app.store().snapshot();
    assert!(s.splits.is_empty(), "nothing is split any more");
    assert_eq!(s.active_tab(w2.as_str()).map(|t| t.id.clone()), Some(extra));
}

const SHOT: &str = "Page.captureScreenshot";

struct Pictured {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    w1: WindowId,
    w2: WindowId,
}

impl Pictured {
    fn new(state: BrowserState, w1: WindowId, w2: WindowId) -> Pictured {
        let engine = Arc::new(MockBrowserEngine::started());
        engine.set_devtools_handler(SHOT, |_, _| Ok(serde_json::json!({ "data": "AAAA" })));
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let store = Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("pin")));
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        pump(&app);
        Pictured {
            app,
            engine,
            w1,
            w2,
        }
    }

    fn act(&self, action: Action) {
        self.app.dispatch(action);
        pump(&self.app);
    }

    fn shots(&self) -> usize {
        let calls = self.engine.calls();
        calls
            .iter()
            .filter(|call| matches!(call, MockCall::DevTools(_, method, _) if method == SHOT))
            .count()
    }

    fn shows(&self, window: &WindowId) -> PageKind {
        let state = self.app.store().snapshot();
        state
            .active_tab(window.as_str())
            .expect("a tab")
            .page
            .kind
            .clone()
    }

    fn assert_pictured(&self, window: &WindowId, how: &str) {
        assert!(
            matches!(self.shows(window), PageKind::Frozen { .. }),
            "{how} leaves the window without the page"
        );
        assert!(
            self.app.frozen_picture(window).is_some(),
            "{how} leaves the window with a picture of it"
        );
    }
}

#[test]
fn the_window_that_gives_up_a_pinned_page_keeps_a_picture_however_it_was_taken() {
    let _scope = ControlScope::isolated();
    type Way = (&'static str, fn(WindowId) -> Action);
    let ways: [Way; 3] = [
        ("Ctrl+1", |window| Action::SelectTabAt {
            window,
            index: Some(0),
        }),
        ("the next tab", |window| Action::CycleTab {
            window,
            delta: 1,
        }),
        ("the previous tab", |window| Action::CycleTab {
            window,
            delta: -1,
        }),
    ];
    for (how, action) in ways {
        let (state, w1, w2) = shared_pin_state();
        let it = Pictured::new(state, w1, w2);
        assert_eq!(it.shots(), 0, "nothing needs a picture yet");
        it.act(action(it.w2.clone()));
        assert_eq!(it.shows(&it.w2), PageKind::Loaded, "{how} moves the page");
        it.assert_pictured(&it.w1, how);
        assert_eq!(it.shots(), 1, "{how} takes one picture");
    }
}

#[test]
fn a_key_moves_the_page_without_waiting_for_the_picture() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    let unanswered = park_tasks(&it.app);
    it.act(Action::SelectTabAt {
        window: it.w2.clone(),
        index: Some(0),
    });
    let now = it.app.store().snapshot();
    let active = now.active_tab(it.w2.as_str()).expect("a tab");
    assert_eq!(active.id.as_str(), "pin-a");
    assert_eq!(active.page.kind, PageKind::Loaded);
    assert!(it.app.frozen_picture(&it.w1).is_none());
    finish_parked(&it.app, &unanswered);
    it.assert_pictured(&it.w1, "Ctrl+1");
}

#[test]
fn a_page_that_was_back_for_a_moment_is_pictured_anew() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    let unanswered = park_tasks(&it.app);
    let select = |window: &WindowId| Action::SelectTabAt {
        window: window.clone(),
        index: Some(0),
    };
    it.act(select(&it.w2));
    it.app.dispatch(select(&it.w1));
    assert_eq!(it.shows(&it.w1), PageKind::Loaded);
    it.app.dispatch(select(&it.w2));
    pump(&it.app);
    finish_parked(&it.app, &unanswered);
    it.assert_pictured(&it.w1, "Ctrl+1");
    assert_eq!(it.shots(), 2, "the picture from the first time is not used");
}

#[test]
fn the_window_is_drawn_again_once_its_picture_is_there() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    let told = Arc::new(AtomicBool::new(false));
    let (app, window, seen) = (Arc::downgrade(&it.app), it.w1.clone(), told.clone());
    let signal = it.app.host_signal().expect("the app's signal");
    let _listening = signal.subscribe(HostTopics::PAGE, move |_| {
        if app
            .upgrade()
            .is_some_and(|app| app.frozen_picture(&window).is_some())
        {
            seen.store(true, Ordering::Relaxed);
        }
    });
    it.act(Action::SelectTabAt {
        window: it.w2.clone(),
        index: Some(0),
    });
    it.assert_pictured(&it.w1, "Ctrl+1");
    assert!(told.load(Ordering::Relaxed));
}

#[test]
fn closing_the_window_without_the_page_takes_no_picture() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    it.act(Action::CloseWindow {
        window: it.w2.clone(),
    });
    assert_eq!(it.shows(&it.w1), PageKind::Loaded);
    assert_eq!(it.shots(), 0);
}

#[test]
fn a_window_that_comes_back_to_a_page_held_elsewhere_shows_a_picture() {
    let _scope = ControlScope::isolated();
    let (mut state, w1, w2) = shared_pin_state();
    let home = state.windows[&w2].profile_id.clone();
    let work = state
        .apply(
            Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            },
            0,
            &IdGen::with_launch("work"),
        )
        .expect("a second profile")
        .profile
        .expect("its id");
    let windows = Arc::make_mut(&mut state.windows);
    let mut second = (*windows[&w2]).clone();
    second
        .active_tab_ids
        .insert(home.clone(), TabId::new("pin-b"));
    second.profile_id = work;
    windows.insert(w2.clone(), Arc::new(second));
    let it = Pictured::new(state, w1, w2);
    let before = it.shots();
    it.act(Action::SwitchProfile {
        window: it.w2.clone(),
        profile: home,
    });
    it.assert_pictured(&it.w2, "a profile switch");
    assert_eq!(it.shots(), before + 1);
}

#[test]
fn both_windows_showing_the_same_pin_at_launch_get_the_page_or_its_picture() {
    let _scope = ControlScope::isolated();
    let (mut state, w1, w2) = shared_pin_state();
    let profile = state.windows[&w2].profile_id.clone();
    let windows = Arc::make_mut(&mut state.windows);
    let mut second = (*windows[&w2]).clone();
    second.active_tab_ids.insert(profile, TabId::new("pin-b"));
    windows.insert(w2.clone(), Arc::new(second));
    let doc = serde_json::from_str(&state.session_json()).expect("a session");
    let (saved, _) = session_from_doc(doc, LoadOptions::default());
    let state = BrowserState::from_session(saved, 1);
    assert!(state.tabs.values().all(|t| !t.page.has_page()));
    let it = Pictured::new(state, w1, w2);
    let kinds = [it.shows(&it.w1), it.shows(&it.w2)];
    let pictured = if matches!(kinds[0], PageKind::Frozen { .. }) {
        &it.w1
    } else {
        &it.w2
    };
    it.assert_pictured(pictured, "a launch");
}

#[test]
fn a_page_that_couldnt_be_pictured_is_tried_again_when_it_has_loaded() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    it.engine.set_devtools_handler(SHOT, |_, _| {
        Err(ardia_engine::EngineError::failed("nothing painted"))
    });
    it.act(Action::SelectTabAt {
        window: it.w2.clone(),
        index: Some(0),
    });
    pump(&it.app);
    assert_eq!(it.shots(), 1, "a failure isn't repeated by itself");
    assert!(it.app.frozen_picture(&it.w1).is_none());

    it.engine
        .set_devtools_handler(SHOT, |_, _| Ok(serde_json::json!({ "data": "AAAA" })));
    let tab = it.app.engine_tab(&TabId::new("pin-a")).expect("its page");
    for loading in [true, false] {
        it.engine.emit(EngineEvent::LoadingChanged { tab, loading });
    }
    pump(&it.app);
    it.assert_pictured(&it.w1, "a reload");
}

#[test]
fn switching_tabs_without_a_shared_page_takes_no_picture() {
    let _scope = ControlScope::isolated();
    let (state, w1, w2) = shared_pin_state();
    let it = Pictured::new(state, w1, w2);
    it.act(Action::NewTab {
        window: it.w2.clone(),
        tab: ardia_state::NewTab {
            url: Some("https://y.example.com/".into()),
            ..Default::default()
        },
    });
    for index in [1, 2, 1, 2] {
        it.act(Action::SelectTabAt {
            window: it.w2.clone(),
            index: Some(index),
        });
    }
    assert_eq!(it.shots(), 0);
}
