use std::time::Duration;

use engine::{EngineTabId, TabCommand};
use state::WindowId;

use crate::coordinator::AppCoordinator;

const ENGINE_LIMIT: u32 = ui::popovers::extensions::POPUP_MAX.1 as u32;
const RESIZE_REST: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PopupHeight {
    tab: EngineTabId,
    sent: u32,
    wanted: u32,
    waiting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Nothing,
    Send(u32),
    Wait(u32),
}

impl PopupHeight {
    fn new(tab: EngineTabId) -> Self {
        Self {
            tab,
            sent: ENGINE_LIMIT,
            wanted: ENGINE_LIMIT,
            waiting: false,
        }
    }

    fn ask(&mut self, height: u32, shown: bool) -> Next {
        self.wanted = height;
        if self.waiting || height == self.sent {
            Next::Nothing
        } else if shown {
            self.waiting = true;
            Next::Wait(height)
        } else {
            self.sent = height;
            Next::Send(height)
        }
    }

    fn rested(&mut self, seen: u32) -> Next {
        if self.wanted != seen {
            return Next::Wait(self.wanted);
        }
        self.waiting = false;
        if self.wanted == self.sent {
            return Next::Nothing;
        }
        self.sent = self.wanted;
        Next::Send(self.wanted)
    }
}

impl AppCoordinator {
    pub(crate) fn limit_popup_height(&self, window: &WindowId, height: u32) {
        let (tab, next) = {
            let mut bridge = self.bridge.lock();
            let Some((tab, shown)) = bridge
                .popups
                .get(window)
                .map(|popup| (popup.engine_tab, popup.sized))
            else {
                return;
            };
            let held = bridge
                .popup_heights
                .entry(window.clone())
                .or_insert_with(|| PopupHeight::new(tab));
            if held.tab != tab {
                *held = PopupHeight::new(tab);
            }
            (tab, held.ask(height, shown))
        };
        self.follow_popup_height(window, tab, next);
    }

    fn popup_height_rested(&self, window: &WindowId, tab: EngineTabId, seen: u32) {
        let next = {
            let mut bridge = self.bridge.lock();
            let shown = bridge.popups.get(window).map(|popup| popup.engine_tab);
            let Some(held) = bridge
                .popup_heights
                .get_mut(window)
                .filter(|held| held.tab == tab)
            else {
                return;
            };
            if shown != Some(tab) {
                bridge.popup_heights.remove(window);
                return;
            }
            held.rested(seen)
        };
        self.follow_popup_height(window, tab, next);
    }

    fn follow_popup_height(&self, window: &WindowId, tab: EngineTabId, next: Next) {
        match next {
            Next::Nothing => {}
            Next::Wait(seen) => {
                let window = window.clone();
                self.later_under(
                    "ardia-popup-height",
                    crate::counted::token(),
                    RESIZE_REST,
                    move |me| me.popup_height_rested(&window, tab, seen),
                );
            }
            Next::Send(height) => {
                if let Some(engine) = self.engine()
                    && let Err(problem) =
                        engine.tab_command(tab, TabCommand::SetPopupMaxHeight { height })
                {
                    log::debug!("the extension popup keeps its own height: {problem}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> PopupHeight {
        PopupHeight::new(EngineTabId::from_raw(7).unwrap())
    }

    fn app() -> std::sync::Arc<AppCoordinator> {
        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("popup-height"),
        ));
        AppCoordinator::new(
            store,
            std::sync::Arc::new(engine::MockBrowserEngine::started()),
            crate::coordinator::CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        )
    }

    fn show(app: &AppCoordinator, window: &WindowId, tab: EngineTabId, sized: bool) {
        app.bridge.lock().popups.insert(
            window.clone(),
            crate::extensions::PopupEntry {
                profile: state::ProfileId::default_profile(),
                extension_id: "sample".into(),
                anchor: None,
                name: "Sample".into(),
                engine_tab: tab,
                opened_on: state::TabId::from("source"),
                size: (350.0, 540.0),
                content_scale: None,
                sized,
            },
        );
    }

    #[test]
    fn an_engine_without_the_limit_keeps_the_popup_open_and_is_asked_once() {
        let app = app();
        let window = WindowId::new("popup-window");
        let tab = EngineTabId::from_raw(4242).unwrap();
        show(&app, &window, tab, false);
        let engine = app.engine().expect("the engine");
        assert!(
            engine
                .tab_command(tab, TabCommand::SetPopupMaxHeight { height: 380 })
                .is_err()
        );
        app.limit_popup_height(&window, 380);
        app.limit_popup_height(&window, 380);
        let bridge = app.bridge.lock();
        assert_eq!(bridge.popups[&window].size, (350.0, 540.0));
        assert_eq!(bridge.popup_heights[&window].sent, 380);
        assert!(!bridge.popup_heights[&window].waiting);
    }

    #[test]
    fn an_old_popups_timer_leaves_the_popup_that_replaced_it_alone() {
        let app = app();
        let window = WindowId::new("popup-window");
        let [old, new] = [4242, 4243].map(|id| EngineTabId::from_raw(id).unwrap());
        show(&app, &window, old, true);
        app.limit_popup_height(&window, 400);
        show(&app, &window, new, true);
        app.limit_popup_height(&window, 300);
        app.popup_height_rested(&window, old, 400);
        let held = app.bridge.lock().popup_heights.get(&window).copied();
        assert_eq!(
            held.map(|held| (held.tab, held.wanted, held.waiting)),
            Some((new, 300, true))
        );
        app.popup_height_rested(&window, new, 300);
        assert_eq!(app.bridge.lock().popup_heights[&window].sent, 300);
        app.bridge.lock().popups.remove(&window);
        app.popup_height_rested(&window, new, 300);
        assert!(!app.bridge.lock().popup_heights.contains_key(&window));
    }

    #[test]
    fn a_popup_with_room_for_the_whole_limit_never_reaches_the_engine() {
        let mut popup = held();
        assert_eq!(popup.ask(ENGINE_LIMIT, false), Next::Nothing);
        assert_eq!(popup.ask(ENGINE_LIMIT, true), Next::Nothing);
    }

    #[test]
    fn the_first_limit_is_sent_before_the_popup_shows() {
        let mut popup = held();
        assert_eq!(popup.ask(380, false), Next::Send(380));
        assert_eq!(popup.ask(380, true), Next::Nothing);
    }

    #[test]
    fn a_resize_sends_only_where_it_comes_to_rest() {
        let mut popup = held();
        assert_eq!(popup.ask(500, true), Next::Wait(500));
        for height in (300..500).rev() {
            assert_eq!(popup.ask(height, true), Next::Nothing);
        }
        assert_eq!(popup.rested(500), Next::Wait(300));
        assert_eq!(popup.rested(300), Next::Send(300));
        assert_eq!(popup.ask(300, true), Next::Nothing);
    }

    #[test]
    fn a_resize_that_ends_where_it_began_sends_nothing() {
        let mut popup = held();
        assert_eq!(popup.ask(400, true), Next::Wait(400));
        assert_eq!(popup.ask(ENGINE_LIMIT, true), Next::Nothing);
        assert_eq!(popup.rested(400), Next::Wait(ENGINE_LIMIT));
        assert_eq!(popup.rested(ENGINE_LIMIT), Next::Nothing);
    }

    #[test]
    fn every_order_of_steps_ends_with_the_engine_at_the_wanted_height() {
        const HEIGHTS: [u32; 3] = [200, 400, ENGINE_LIMIT];
        for steps in 0..5_usize.pow(6) {
            let mut popup = held();
            let (mut engine, mut timer, mut wanted) = (ENGINE_LIMIT, None, ENGINE_LIMIT);
            let mut follow = |next, timer: &mut Option<u32>| match next {
                Next::Nothing => {}
                Next::Send(height) => {
                    assert_ne!(engine, height, "the same height went out twice");
                    engine = height;
                }
                Next::Wait(seen) => assert_eq!(timer.replace(seen), None),
            };
            let mut left = steps;
            for step in 0..6 {
                let choice = left % 5;
                left /= 5;
                if let Some(height) = HEIGHTS.get(choice) {
                    wanted = *height;
                    follow(popup.ask(wanted, step > 0), &mut timer);
                } else if let Some(seen) = timer.take() {
                    follow(popup.rested(seen), &mut timer);
                }
            }
            for _ in 0..2 {
                if let Some(seen) = timer.take() {
                    follow(popup.rested(seen), &mut timer);
                }
            }
            assert_eq!((engine, timer), (wanted, None), "steps {steps}");
        }
    }
}
