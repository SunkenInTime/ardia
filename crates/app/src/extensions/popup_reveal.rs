use std::time::Duration;

use engine::EngineTabId;
use state::WindowId;
use ui::host_data::HostTopics;
use ui::popovers::extensions::POPUP_MIN;

use crate::coordinator::AppCoordinator;

const STARTING_SIZE_WAIT: Duration = Duration::from_millis(500);

pub(super) fn is_starting_size((width, height): (f32, f32)) -> bool {
    width <= POPUP_MIN.0 && height <= POPUP_MIN.1
}

impl AppCoordinator {
    pub(super) fn show_popup_after_wait(&self, window: WindowId, tab: EngineTabId) {
        let waited = window.clone();
        if !self.later_under(
            "ardia-popup-reveal",
            crate::counted::token(),
            STARTING_SIZE_WAIT,
            move |me| me.show_popup_at_starting_size(&waited, tab),
        ) {
            self.show_popup_at_starting_size(&window, tab);
        }
    }

    fn show_popup_at_starting_size(&self, window: &WindowId, tab: EngineTabId) {
        let revealed = self
            .bridge
            .lock()
            .popups
            .get_mut(window)
            .filter(|entry| entry.engine_tab == tab && !entry.sized)
            .map(|entry| entry.sized = true)
            .is_some();
        if revealed {
            self.signal.emit(HostTopics::EXTENSIONS);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::held_clock_tests::HeldClock;

    fn app() -> Arc<AppCoordinator> {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("popup-reveal"),
        ));
        AppCoordinator::new(
            store,
            Arc::new(engine::MockBrowserEngine::started()),
            crate::coordinator::CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        )
    }

    fn window() -> WindowId {
        WindowId::new("popup-window")
    }

    fn tab(raw: u64) -> EngineTabId {
        EngineTabId::from_raw(raw).unwrap()
    }

    fn open(app: &AppCoordinator, tab: EngineTabId) {
        let mut bridge = app.bridge.lock();
        bridge.popup_tabs.insert(tab, window());
        bridge.popups.insert(
            window(),
            crate::extensions::PopupEntry {
                profile: state::ProfileId::default_profile(),
                extension_id: "sample".into(),
                anchor: None,
                name: "Sample".into(),
                engine_tab: tab,
                opened_on: state::TabId::from("source"),
                size: (300.0, 200.0),
                content_scale: None,
                sized: false,
            },
        );
    }

    fn report(app: &AppCoordinator, tab: EngineTabId, width: f64, height: f64) {
        app.popup_resized(tab, width, height, None);
    }

    fn pass(app: &AppCoordinator, clock: &HeldClock, time: Duration) {
        clock.advance(time);
        app.pump();
    }

    fn shown(app: &AppCoordinator) -> Option<(f32, f32)> {
        let bridge = app.bridge.lock();
        let entry = &bridge.popups[&window()];
        entry.sized.then_some(entry.size)
    }

    #[test]
    fn a_popup_first_shows_at_the_size_its_page_asked_for() {
        let clock = HeldClock::for_posts();
        let app = app();
        open(&app, tab(7));
        report(&app, tab(7), 25.0, 25.0);
        assert_eq!(shown(&app), None, "the starting size is never on screen");
        pass(&app, &clock, Duration::from_millis(100));
        report(&app, tab(7), 384.0, 560.0);
        assert_eq!(shown(&app), Some((384.0, 560.0)));
        pass(&app, &clock, STARTING_SIZE_WAIT);
        assert_eq!(shown(&app), Some((384.0, 560.0)));
    }

    #[test]
    fn a_popup_that_starts_at_its_real_size_shows_without_a_wait() {
        let clock = HeldClock::for_posts();
        let app = app();
        for (raw, width, height) in [(7, 384.0, 560.0), (8, 25.0, 60.0), (9, 60.0, 25.0)] {
            open(&app, tab(raw));
            report(&app, tab(raw), width, height);
            assert_eq!(shown(&app), Some((width as f32, height as f32)));
        }
        assert_eq!(clock.waiting(), 0);
    }

    #[test]
    fn a_popup_that_really_is_that_small_opens_after_the_wait() {
        let clock = HeldClock::for_posts();
        let app = app();
        open(&app, tab(7));
        report(&app, tab(7), 25.0, 25.0);
        pass(&app, &clock, STARTING_SIZE_WAIT - Duration::from_nanos(1));
        assert_eq!(shown(&app), None);
        pass(&app, &clock, Duration::from_nanos(1));
        assert_eq!(shown(&app), Some((25.0, 25.0)));
    }

    #[test]
    fn a_popup_already_on_screen_stays_there_when_it_shrinks() {
        let clock = HeldClock::for_posts();
        let app = app();
        open(&app, tab(7));
        report(&app, tab(7), 384.0, 560.0);
        report(&app, tab(7), 25.0, 25.0);
        assert_eq!(shown(&app), Some((25.0, 25.0)));
        assert_eq!(clock.waiting(), 0);
    }

    #[test]
    fn a_wait_never_shows_the_popup_that_replaced_its_own_or_brings_a_closed_one_back() {
        let clock = HeldClock::for_posts();
        let app = app();
        open(&app, tab(7));
        report(&app, tab(7), 25.0, 25.0);
        pass(&app, &clock, Duration::from_millis(400));
        open(&app, tab(8));
        report(&app, tab(8), 25.0, 25.0);
        pass(&app, &clock, Duration::from_millis(400));
        assert_eq!(shown(&app), None, "the second popup has its own wait");
        pass(&app, &clock, Duration::from_millis(100));
        assert_eq!(shown(&app), Some((25.0, 25.0)));
        open(&app, tab(9));
        report(&app, tab(9), 25.0, 25.0);
        app.bridge.lock().popups.remove(&window());
        pass(&app, &clock, STARTING_SIZE_WAIT);
        assert!(app.bridge.lock().popups.is_empty());
    }

    #[test]
    fn a_popup_shows_at_once_when_the_wait_cannot_start() {
        let clock = HeldClock::for_posts();
        let app = app();
        open(&app, tab(7));
        clock.refuse_next();
        report(&app, tab(7), 25.0, 25.0);
        assert_eq!(shown(&app), Some((25.0, 25.0)));
    }
}
