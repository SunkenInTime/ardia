use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_app::control_scope::{ControlScope, Entered};
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, EngineTabId, EngineWindowId, MockBrowserEngine, TabCommand};
use ardia_state::actions::{Action, NewTab, Outcome};
use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, TabId, WindowId};

use crate::common::fresh_store;

const PAGE: &str = "https://mail.example.com/";
const NEAR: &str = "https://near.example.com/";
const OTHER: &str = "https://other.example.com/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Loose,
    PinnedTab,
    TopApp,
}

const KINDS: [Kind; 3] = [Kind::Loose, Kind::PinnedTab, Kind::TopApp];

struct Shared {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    windows: Vec<WindowId>,
    began: Instant,
    seconds: std::cell::Cell<u64>,
    _scope: Entered,
}

impl Shared {
    fn new(kind: Kind, windows: usize) -> Shared {
        let scope = ControlScope::isolated();
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let store = Arc::new(fresh_store("hand-over"));
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        let began = Instant::now();
        app.set_clock(move || began);
        app.set_waker(|| {});
        app.start();
        let mut shared = Shared {
            app,
            engine,
            windows: Vec::new(),
            began,
            seconds: std::cell::Cell::new(0),
            _scope: scope,
        };
        shared.pump();
        shared.windows = shared.state().window_order.to_vec();
        while shared.windows.len() < windows {
            let opened = shared.act(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            });
            shared.windows.push(opened.window.expect("a window"));
        }
        shared.act(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("shareTabsAcrossWindows", kind == Kind::Loose)
                .set("warnBeforeClosingLastTab", false),
            from_sync: false,
        });
        for url in [NEAR, OTHER, PAGE] {
            shared.act(Action::NewTab {
                window: shared.windows[0].clone(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            });
        }
        let pin = match kind {
            Kind::Loose => None,
            Kind::PinnedTab => Some(TabPin::Row),
            Kind::TopApp => Some(TabPin::TILE),
        };
        if pin.is_some() {
            let tab = shared.listed(0, PAGE);
            shared.act(Action::SetPin { tab, pin });
        }
        shared.click(0, PAGE);
        shared
    }

    fn state(&self) -> Arc<BrowserState> {
        self.app.store().snapshot()
    }

    fn pump(&self) {
        for _ in 0..16 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn act(&self, action: Action) -> Outcome {
        self.seconds.set(self.seconds.get() + 10);
        let now = self.began + Duration::from_secs(self.seconds.get());
        self.app.set_clock(move || now);
        let outcome = self.app.dispatch_action(action).expect("action");
        self.pump();
        outcome
    }

    fn listed(&self, window: usize, url: &str) -> TabId {
        let state = self.state();
        let window = state.window(self.windows[window].as_str());
        let mut tabs = window.expect("a window").tab_ids.iter();
        tabs.find(|id| state.tab(id.as_str()).is_some_and(|t| t.url == url))
            .unwrap_or_else(|| panic!("the window doesn't list {url}"))
            .clone()
    }

    fn click(&self, window: usize, url: &str) {
        let tab = self.listed(window, url);
        self.act(Action::ActivateTab { tab });
    }

    fn shown(&self, window: usize) -> String {
        let state = self.state();
        let tab = state.active_tab(self.windows[window].as_str());
        tab.expect("a shown tab").url.clone()
    }

    fn page(&self) -> EngineTabId {
        let state = self.state();
        let mut pages = state
            .tabs
            .values()
            .filter(|t| t.url == PAGE)
            .filter_map(|t| self.app.engine_tab(&t.id));
        let page = pages.next().expect("a live page");
        assert_eq!(pages.next(), None, "one page for every copy");
        page
    }

    fn native(&self, window: usize) -> EngineWindowId {
        let window = self.app.engine_window(&self.windows[window]);
        window.expect("an engine window")
    }

    fn on_screen(&self, window: usize) -> Option<EngineTabId> {
        self.engine.active_tab(self.native(window))
    }
}

#[test]
fn every_window_keeps_showing_the_tab_whose_page_another_window_took() {
    for kind in KINDS {
        for windows in [2, 3] {
            let shared = Shared::new(kind, windows);
            let live = shared.page();
            let mut visited = vec![0];
            for window in (0..windows).cycle().skip(1).take(windows * 2) {
                shared.click(window, PAGE);
                visited.push(window);
                assert_eq!(
                    shared.page(),
                    live,
                    "{kind:?}: the page moves, it isn't remade"
                );
                assert_eq!(
                    shared.on_screen(window),
                    Some(live),
                    "{kind:?}, {visited:?}"
                );
                for seen in &visited {
                    assert_eq!(shared.shown(*seen), PAGE, "{kind:?}, {visited:?}: {seen}");
                }
            }
        }
    }
}

#[test]
fn a_page_that_comes_back_to_a_window_with_nothing_else_is_shown_again() {
    for kind in KINDS {
        let shared = Shared::new(kind, 2);
        let state = shared.state();
        let page = shared.listed(0, PAGE);
        let first = state.window(shared.windows[0].as_str()).expect("a window");
        let others = first.tab_ids.iter().filter(|id| **id != page).cloned();
        shared.act(Action::CloseTabs {
            tabs: others.collect(),
            last_closes_window: false,
        });
        let live = shared.page();
        assert_eq!(shared.on_screen(0), Some(live));
        shared.click(1, PAGE);
        assert_eq!(shared.on_screen(1), Some(live), "{kind:?}");
        shared.click(0, PAGE);
        assert_eq!(shared.shown(0), PAGE);
        assert_eq!(shared.on_screen(0), Some(live), "{kind:?}: back on screen");
    }
}

#[test]
fn a_neighbour_the_person_or_an_extension_picks_is_followed() {
    for kind in KINDS {
        let shared = Shared::new(kind, 2);
        for url in [NEAR, OTHER, PAGE] {
            shared.click(0, url);
        }
        let near = shared.listed(0, NEAR);
        let other = shared.app.engine_tab(&shared.listed(0, OTHER));
        shared.click(1, PAGE);
        shared.click(0, NEAR);
        assert_eq!(shared.shown(0), NEAR, "{kind:?}: a click");
        assert_eq!(
            shared.on_screen(0),
            shared.app.engine_tab(&near),
            "{kind:?}"
        );
        let other = other.expect("a page");
        let later = shared.began + Duration::from_secs(shared.seconds.get() + 10);
        shared.app.set_clock(move || later);
        let picked = shared.engine.activate_tab(shared.native(0), other);
        picked.expect("the extension's pick");
        shared.pump();
        assert_eq!(shared.shown(0), OTHER, "{kind:?}: an extension's pick");
        assert_eq!(shared.shown(1), PAGE);
    }
}

#[test]
fn a_page_moving_to_any_window_never_leaves_the_screen() {
    for kind in KINDS {
        let shared = Shared::new(kind, 3);
        for window in [1, 2, 0, 2, 1, 0] {
            let live = shared.page();
            shared.engine.take_calls();
            shared.click(window, PAGE);
            assert_eq!(shared.on_screen(window), Some(live), "{kind:?}");
            let calls = shared.engine.take_calls();
            let left = MockCall::Tab(live, TabCommand::ExitExclusiveAccess);
            assert!(!calls.contains(&left), "{kind:?}: left full screen");
            assert!(!calls.contains(&MockCall::EnterPip(live)), "{kind:?}");
        }
        shared.click(0, NEAR);
        let left = MockCall::Tab(shared.page(), TabCommand::ExitExclusiveAccess);
        assert!(
            shared.engine.take_calls().contains(&left),
            "{kind:?}: a page that is really hidden still leaves full screen"
        );
    }
}
