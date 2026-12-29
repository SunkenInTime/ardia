use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use app::control_scope::{ControlScope, Entered};
use app::{AppCoordinator, CoordinatorConfig};
use engine::{BrowserEngine, EngineEvent, MockBrowserEngine, PipState};
use serde_json::json;
use state::actions::{Action, NewTab};
use state::ids::IdGen;
use state::model::Orientation;
use state::windows::WindowKind;
use state::{BrowserStore, TabId, WindowId};

use crate::common::fresh_state;

struct Harness {
    engine: Arc<MockBrowserEngine>,
    app: Arc<AppCoordinator>,
    _scope: Entered,
}

impl Harness {
    fn new() -> Self {
        let scope = ControlScope::isolated();
        let clock = AtomicI64::new(1_795_000_000_000);
        let store = Arc::new(BrowserStore::in_memory_with_clock(
            fresh_state(),
            IdGen::with_launch("strip-follow"),
            move || clock.fetch_add(1, Ordering::Relaxed),
        ));
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        let now = Instant::now();
        app.set_clock(move || now);
        app.set_waker(|| {});
        app.start();
        let h = Self {
            engine,
            app,
            _scope: scope,
        };
        h.pump();
        h
    }

    fn pump(&self) {
        crate::common::pump(&self.app);
    }

    fn window(&self) -> WindowId {
        let state = self.app.store().snapshot();
        state
            .window_order
            .iter()
            .find(|id| {
                state
                    .window(id.as_str())
                    .is_some_and(|w| w.kind == WindowKind::Main)
            })
            .cloned()
            .expect("a window")
    }

    fn open(&self, window: &WindowId, url: &str) -> TabId {
        let tab = self
            .app
            .dispatch_action(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .unwrap()
            .tab
            .unwrap();
        self.pump();
        tab
    }

    fn select(&self, tab: &TabId) {
        self.app
            .dispatch_action(Action::ActivateTab { tab: tab.clone() })
            .unwrap();
    }

    fn active(&self, window: &WindowId) -> TabId {
        self.app
            .store()
            .snapshot()
            .active_tab(window.as_str())
            .map(|t| t.id.clone())
            .expect("an active tab")
    }

    fn chromium_selects(&self, window: &WindowId, tab: &TabId) {
        self.queue_selection(window, tab);
        self.pump();
    }

    fn queue_selection(&self, window: &WindowId, tab: &TabId) {
        self.engine
            .activate_tab(
                self.app.engine_window(window).unwrap(),
                self.app.engine_tab(tab).unwrap(),
            )
            .unwrap();
    }
}

#[test]
fn a_tab_chromium_selects_by_itself_is_selected_in_ardia() {
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    assert_eq!(h.active(&window), b);
    h.chromium_selects(&window, &a);
    assert_eq!(
        h.active(&window),
        a,
        "an extension or Chromium chose the tab, so the sidebar follows"
    );
    assert_eq!(
        h.engine.active_tab(h.app.engine_window(&window).unwrap()),
        h.app.engine_tab(&a)
    );
}

#[test]
fn ardias_own_quick_switches_never_bounce_back() {
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let c = h.open(&window, "https://c.example/");
    h.select(&a);
    h.pump();
    h.select(&b);
    h.select(&c);
    h.pump();
    assert_eq!(
        h.active(&window),
        c,
        "late echoes of the app's own switches stay echoes"
    );
}

#[test]
fn a_late_selection_after_the_click_echo_cannot_undo_the_click() {
    let h = Harness::new();
    let window = h.window();
    let b = h.open(&window, "https://b.example/");
    let a = h.open(&window, "https://a.example/");
    let clicked = Instant::now();
    h.app.set_clock(move || clicked);
    h.select(&b);
    h.pump();
    let engine_window = h.app.engine_window(&window).unwrap();
    for elapsed in [35, 250] {
        h.app
            .set_clock(move || clicked + Duration::from_millis(elapsed));
        if elapsed == 250 {
            h.queue_selection(&window, &a);
            h.queue_selection(&window, &b);
        }
        h.chromium_selects(&window, &a);
        assert_eq!(h.active(&window), b, "the sidebar at {elapsed} ms");
        assert_eq!(
            h.engine.active_tab(engine_window),
            h.app.engine_tab(&b),
            "the engine at {elapsed} ms"
        );
    }
    h.app
        .set_clock(move || clicked + Duration::from_millis(251));
    h.chromium_selects(&window, &a);
    assert_eq!(h.active(&window), a, "the original click has expired");
    assert_eq!(h.engine.active_tab(engine_window), h.app.engine_tab(&a));
}

#[test]
fn a_click_still_allows_another_click_a_third_tab_and_pip_back_to_tab() {
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let c = h.open(&window, "https://c.example/");
    h.select(&b);
    h.pump();
    h.select(&c);
    h.pump();
    assert_eq!(h.active(&window), c);
    h.chromium_selects(&window, &a);
    assert_eq!(h.active(&window), a);
    h.engine.emit(EngineEvent::PipChanged {
        tab: h.app.engine_tab(&a).unwrap(),
        state: PipState {
            active: true,
            ..PipState::default()
        },
    });
    h.pump();
    h.select(&b);
    h.pump();
    h.chromium_selects(&window, &a);
    assert_eq!(h.active(&window), a, "Back to Tab");
}

#[test]
fn chromium_can_focus_the_other_visible_pane_right_after_a_click() {
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    h.app
        .dispatch_action(Action::SplitTabs {
            tabs: vec![a.clone(), b.clone()],
            orientation: Orientation::Horizontal,
        })
        .unwrap();
    h.select(&a);
    h.pump();
    h.select(&b);
    h.pump();
    h.chromium_selects(&window, &a);
    assert_eq!(h.active(&window), a);
}

#[test]
fn a_newer_sidebar_click_beats_an_older_chromium_selection() {
    let h = Harness::new();
    let window = h.window();
    let _a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let c = h.open(&window, "https://c.example/");
    let a = h.open(&window, "https://a2.example/");
    assert_eq!(h.active(&window), a);
    h.engine
        .activate_tab(
            h.app.engine_window(&window).unwrap(),
            h.app.engine_tab(&c).unwrap(),
        )
        .unwrap();
    h.select(&b);
    h.pump();
    assert_eq!(
        h.active(&window),
        b,
        "Chromium's older choice of C doesn't undo the click on B"
    );
    assert_eq!(
        h.engine.active_tab(h.app.engine_window(&window).unwrap()),
        h.app.engine_tab(&b)
    );
}

#[test]
fn chromiums_pick_after_a_close_leaves_ardias_own_pick_in_place() {
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let _b = h.open(&window, "https://b.example/");
    let c = h.open(&window, "https://c.example/");
    h.select(&a);
    h.pump();
    h.select(&c);
    h.pump();
    h.app
        .dispatch_action(Action::CloseTabs {
            tabs: vec![c],
            last_closes_window: false,
        })
        .unwrap();
    h.pump();
    let picked = h.active(&window);
    assert_eq!(
        picked, a,
        "Ardia's After closing a tab pick stays, though Chromium picked the last tab"
    );
    let engine_window = h.app.engine_window(&window).unwrap();
    assert_eq!(
        h.engine.active_tab(engine_window),
        h.app.engine_tab(&picked),
        "Chromium shows the tab Ardia picked"
    );
}

#[test]
fn chromium_selecting_the_tab_just_left_is_counted_as_a_bounce() {
    let scope = telemetry::scope::isolated();
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("telemetry.json"),
        json!({"version": 2, "sharing": true, "installId": "11111111-2222-4333-8444-555555555571", "decidedAt": 1, "askDoneAt": 1, "epoch": "strip-follow"}).to_string(),
    )
    .expect("doc");
    let _client = telemetry::client::start(telemetry::Config {
        data_dir: dir.path().to_path_buf(),
        info: telemetry::AppInfo {
            isolated: true,
            ..telemetry::AppInfo::default()
        },
        url: None,
        poster: None,
        continuing: true,
        launch_props: serde_json::Map::new(),
    });
    let on = telemetry::consent_now();
    assert!(on.is_some());
    let h = Harness::new();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let _ = telemetry::counts::take(on.as_ref());
    h.select(&a);
    h.pump();
    h.select(&b);
    h.pump();
    h.chromium_selects(&window, &a);
    let taken = telemetry::counts::take(on.as_ref());
    let field = |name: &str| {
        taken
            .get(name)
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    };
    assert_eq!(field("strip_bounces_back"), 1, "{taken:?}");
    assert_eq!(field("strip_bounces_back_activate"), 1);
    assert_eq!(field("strip_bounces_elsewhere"), 0);
    telemetry::client::stop();
    drop(scope);
}
