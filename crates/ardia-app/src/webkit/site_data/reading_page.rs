use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::{BrowserEngine, EngineTabId, EngineWindowId, OpenTab, Rect};

use crate::coordinator::AppCoordinator;
use crate::hidden_windows::{HiddenReservation, Purpose};

const OPEN_DEADLINE: Duration = Duration::from_millis(400);

pub(super) struct ReadingPage {
    app: Weak<AppCoordinator>,
    engine: Arc<dyn BrowserEngine>,
    window: EngineWindowId,
    pub(super) tab: EngineTabId,
    _held: HiddenReservation,
}

impl Drop for ReadingPage {
    fn drop(&mut self) {
        let _ = self.engine.close(self.tab);
        let (app, window) = (self.app.clone(), self.window);
        if let Some(app) = app.upgrade() {
            app.post(move |app| app.close_hidden(window));
        }
    }
}

pub(super) async fn open(app: Weak<AppCoordinator>, profile: &str) -> Option<ReadingPage> {
    let app = app.upgrade()?;
    let engine = app.engine()?;
    let owner = app
        .store()
        .snapshot()
        .profiles
        .values()
        .find(|listed| listed.engine_profile() == profile)
        .map(|listed| listed.id.clone())?;
    let id = app.engine_profile(&owner)?;
    let held = app
        .reserve_hidden(
            id,
            Purpose::SignIns,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            app.clock_now() + OPEN_DEADLINE,
            || {
                (app.engine_profile(&owner) == Some(id))
                    .then_some(())
                    .ok_or_else(|| "profile gone".to_owned())
            },
        )
        .await
        .inspect_err(|problem| log::debug!("no hidden page to read sign-ins from: {problem}"))
        .ok()?;
    let window = held.window;
    let tab = engine
        .open_tab(
            window,
            OpenTab {
                url: "about:blank".into(),
                profile: id,
                foreground: false,
                container: None,
            },
        )
        .inspect_err(|problem| log::debug!("no hidden page to read sign-ins from: {problem}"))
        .ok()?;
    app.hidden_tab_added(window, tab);
    Some(ReadingPage {
        app: app.weak(),
        engine,
        window,
        tab,
        _held: held,
    })
}
