use super::MockBrowserEngine;
use crate::events::EngineEvent;
use crate::policy::{NewBrowserWindow, window_for_new_browser};
use crate::types::{EngineProfileId, EngineWindowId, NewBrowserKind, Rect};

impl MockBrowserEngine {
    pub fn simulate_new_browser(
        &self,
        profile: Option<EngineProfileId>,
        kind: NewBrowserKind,
    ) -> Option<EngineWindowId> {
        self.simulate_new_browser_at(profile, kind, None)
    }

    pub fn simulate_new_browser_at(
        &self,
        profile: Option<EngineProfileId>,
        kind: NewBrowserKind,
        frame: Option<Rect>,
    ) -> Option<EngineWindowId> {
        let policy = self.policy.read().clone();
        let decision = window_for_new_browser(&*policy, profile, kind, frame.is_some());
        let window = match decision {
            NewBrowserWindow::Refuse => return None,
            NewBrowserWindow::Use(window) => {
                return self
                    .state
                    .lock()
                    .windows
                    .get(&window)
                    .filter(|w| !w.closed)
                    .map(|_| window);
            }
            NewBrowserWindow::Create => self
                .state
                .lock()
                .add_window(frame.unwrap_or(Rect::new(0.0, 0.0, 1360.0, 860.0))),
        };
        self.bus.publish(EngineEvent::WindowCreatedByEngine {
            window,
            profile,
            kind,
            frame,
        });
        Some(window)
    }
}
