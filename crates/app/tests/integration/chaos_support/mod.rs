use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use app::{AppCoordinator, CoordinatorConfig};
use engine::MockBrowserEngine;
use state::actions::{Action, NewTab, Outcome};
use state::ids::IdGen;
use state::persistence::session::{LoadOptions, SessionData, session_from_doc};
use state::{BrowserState, BrowserStore, ProfileId, TabId, WindowId};

pub const NOW: i64 = 1_800_000_000_000;

pub struct Seed(u64);

impl Seed {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn index(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut draw = self.0;
        draw = (draw ^ (draw >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        draw = (draw ^ (draw >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((draw ^ (draw >> 31)) % count as u64) as usize
    }

    pub fn choose<'a, T>(&mut self, values: &'a [T]) -> &'a T {
        &values[self.index(values.len())]
    }
}

pub struct Fixture {
    pub app: Arc<AppCoordinator>,
    pub engine: Arc<MockBrowserEngine>,
}

impl Fixture {
    pub fn new(name: &str) -> Self {
        Self::from_session(SessionData::fresh(LoadOptions::default()), name)
    }

    pub fn from_session(session: SessionData, name: &str) -> Self {
        let time = AtomicI64::new(NOW);
        let store = Arc::new(BrowserStore::in_memory_with_clock(
            BrowserState::from_session(session, NOW),
            IdGen::with_launch(name),
            move || time.fetch_add(1, Ordering::Relaxed),
        ));
        let engine = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(
            store,
            engine.clone(),
            CoordinatorConfig {
                background: true,
                scratch: true,
                ..CoordinatorConfig::default()
            },
        );
        app.start();
        let fixture = Self { app, engine };
        fixture.settle();
        fixture
    }

    pub fn settle(&self) {
        let mut parked = usize::MAX;
        let mut quiet = 0;
        for _ in 0..6 {
            let rounds = self.app.pump().rounds;
            let waiting = self.app.poll_parked();
            if rounds == 0 && waiting == parked {
                quiet += 1;
                if quiet == 2 {
                    break;
                }
            } else {
                quiet = 0;
            }
            parked = waiting;
        }
        self.app.take_effects();
        self.engine.take_calls();
    }

    pub fn act(&self, action: Action) -> Outcome {
        let outcome = self
            .app
            .dispatch_action(action.clone())
            .unwrap_or_else(|error| panic!("{action:?}: {error}"));
        self.settle();
        outcome
    }

    pub fn state(&self) -> Arc<BrowserState> {
        self.app.store().snapshot()
    }

    pub fn open(&self, window: &WindowId, url: &str) -> TabId {
        self.act(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: Some(url.into()),
                ..NewTab::default()
            },
        })
        .tab
        .expect("opened tab")
    }

    pub fn profile(&self, index: usize) -> ProfileId {
        let id = ProfileId::new(format!("space-{index}"));
        self.act(Action::CreateProfileAs {
            id: id.clone(),
            name: format!("Space {index}"),
            color: None,
            icon: None,
        });
        id
    }

    pub fn switch(&self, window: &WindowId, profile: &ProfileId) {
        self.act(Action::SwitchProfile {
            window: window.clone(),
            profile: profile.clone(),
        });
    }
}

pub fn session_round_trip(state: &BrowserState) -> SessionData {
    let wire = serde_json::to_vec(&state.to_session_value()).unwrap();
    let doc = serde_json::from_slice(&wire).unwrap();
    let (session, dropped) = session_from_doc(doc, LoadOptions::default());
    assert_eq!(dropped, 0, "session decoder rejected records");
    session
}
