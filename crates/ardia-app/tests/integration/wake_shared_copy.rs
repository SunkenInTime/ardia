use std::sync::Arc;

use ardia_app::control_scope::{ControlScope, Entered};
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, MockBrowserEngine, TabCommand};
use ardia_state::actions::Action;
use ardia_state::ids::IdGen;
use ardia_state::model::{TabPage, TabPin};
use ardia_state::settings::SettingsPatch;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserStore, TabId, WindowId};
use serde_json::{Value, json};

use crate::pin_handoff::shared_pin_state;

const LETTER: &str = "https://mail.example.com/letter";
const PAGE: &str = "pin-a";
const COPY: &str = "pin-b";

struct Pins {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    _scope: Entered,
}

impl Pins {
    fn open(as_row: bool, asleep: bool) -> Self {
        let scope = ControlScope::isolated();
        let (mut state, first, _) = shared_pin_state();
        let profile = state.windows[&first].profile_id.clone();
        let front = Tab::new(
            TabId::new("front"),
            first.clone(),
            profile.clone(),
            "https://y.example.com/",
            0,
        );
        let tabs = Arc::make_mut(&mut state.tabs);
        for id in [PAGE, COPY].map(TabId::new) {
            let mut pin = (*tabs[&id]).clone();
            if as_row {
                pin.pin = Some(TabPin::Row);
            }
            if asleep {
                pin.page = TabPage::ASLEEP;
            }
            tabs.insert(id, Arc::new(pin));
        }
        tabs.insert(front.id.clone(), Arc::new(front));
        let windows = Arc::make_mut(&mut state.windows);
        let mut window = (*windows[&first]).clone();
        window.tab_ids.push(TabId::new("front"));
        if asleep {
            window.active_tab_ids.insert(profile, TabId::new("front"));
        }
        windows.insert(first, Arc::new(window));
        let store = Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("wake")));
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        let pins = Self {
            app,
            engine,
            _scope: scope,
        };
        pins.act(Action::UpdateSettings {
            patch: SettingsPatch::new().set("cliControl", true),
            from_sync: false,
        });
        pins
    }

    fn pump(&self) {
        for _ in 0..16 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn act(&self, action: Action) {
        self.app.dispatch_action(action).expect("the action runs");
        self.pump();
    }

    fn wake(&self, tabs: &[&str]) -> Value {
        let ops = json!({ "ops": [{ "op": "tab.wake", "tabs": tabs }] });
        let answer = self
            .app
            .answer_control("apply", &ops)
            .expect("apply answers");
        self.pump();
        assert_eq!(answer["ok"], true, "{answer}");
        answer["results"][0]["outcomes"].clone()
    }

    fn tab(&self, id: &str) -> Arc<Tab> {
        self.app.store().snapshot().tabs[&TabId::new(id)].clone()
    }

    fn with_a_page(&self) -> Vec<&'static str> {
        [PAGE, COPY]
            .into_iter()
            .filter(|id| self.tab(id).page.has_page())
            .collect()
    }

    fn in_front(&self) -> Vec<(WindowId, Option<TabId>)> {
        let state = self.app.store().snapshot();
        let front = |id: &WindowId| state.active_tab(id.as_str()).map(|tab| tab.id.clone());
        state
            .window_order
            .iter()
            .map(|id| (id.clone(), front(id)))
            .collect()
    }

    fn loads(&self) -> usize {
        self.engine
            .take_calls()
            .iter()
            .filter(|call| {
                matches!(
                    call,
                    MockCall::Tab(_, TabCommand::LoadUrl { .. } | TabCommand::Reload)
                )
            })
            .count()
    }
}

#[test]
fn waking_a_copy_leaves_the_page_awake_in_another_window_alone() {
    for as_row in [false, true] {
        for in_view in [false, true] {
            let case = format!("row {as_row}, in view {in_view}");
            let pins = Pins::open(as_row, false);
            pins.act(Action::Navigate {
                tab: TabId::new(PAGE),
                input: LETTER.into(),
            });
            if in_view {
                pins.act(Action::ActivateTab {
                    tab: TabId::new(COPY),
                });
            }
            assert_eq!(pins.with_a_page(), [PAGE], "{case}");
            let home = pins.tab(COPY).window_id.clone();
            let shown = pins.in_front().contains(&(home, Some(TabId::new(COPY))));
            assert_eq!(shown, in_view, "{case}");
            let (page, copy, in_front) = (pins.tab(PAGE), pins.tab(COPY), pins.in_front());
            pins.loads();
            assert_eq!(pins.wake(&[COPY]), json!({ COPY: "already" }), "{case}");
            assert_eq!(pins.loads(), 0, "{case}");
            assert_eq!(pins.tab(PAGE).page, page.page, "{case}");
            assert_eq!(pins.tab(PAGE).url, LETTER, "{case}");
            assert_eq!(pins.tab(PAGE).window_id, page.window_id, "{case}");
            assert_eq!(pins.tab(COPY).window_id, copy.window_id, "{case}");
            assert_eq!(pins.in_front(), in_front, "{case}");
        }
    }
}

#[test]
fn waking_a_pin_that_sleeps_in_every_window_loads_one_page() {
    for as_row in [false, true] {
        for (first, second) in [(PAGE, COPY), (COPY, PAGE)] {
            let pins = Pins::open(as_row, true);
            assert!(pins.with_a_page().is_empty());
            let engine_tabs = pins.engine.live_tabs().len();
            pins.loads();
            let outcomes = pins.wake(&[first, second]);
            assert_eq!(outcomes, json!({ first: "loading", second: "already" }));
            assert_eq!(pins.with_a_page(), [first], "row {as_row}");
            let opened = pins.engine.live_tabs().len() - engine_tabs;
            assert_eq!((opened, pins.loads()), (1, 0), "row {as_row}");
        }
    }
}
