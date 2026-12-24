use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_app::control_scope::ControlScope;
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::{BrowserEngine, MockBrowserEngine};
use ardia_state::actions::Action;
use ardia_state::ids::IdGen;
use ardia_state::model::{PageKind, TabPage, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::tabs::Tab;
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{BrowserState, BrowserStore, TabId, WindowId};
use ardia_ui::UiHost;
use ardia_ui::msg::Msg;
use ardia_ui::popovers::context_menu::{MenuEntry, find};
use ardia_ui::popovers::menu_items::tab_menu;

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
    let entries = tab_menu(&s, &s.windows[window], tab);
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
