use std::time::{Duration, Instant};

use crate::coordinator::AppCoordinator;
use crate::quit_steps::Step;
use crate::quit_stops::Stops;
use crate::shutdown_watchdog::{self, during};

pub(super) fn quit_limits(sync_wait: Duration) -> (Instant, Instant) {
    limits_from(Instant::now(), sync_wait, shutdown_watchdog::deadline())
}

fn limits_from(now: Instant, sync_wait: Duration, quit_by: Option<Instant>) -> (Instant, Instant) {
    let quit_by = quit_by.unwrap_or(now + crate::boot::QUIT_DRAIN.total);
    ((now + sync_wait).min(quit_by), quit_by)
}

impl AppCoordinator {
    pub fn stop_extras_by(&self, deadline: Instant) -> bool {
        let Some(app) = self.weak().upgrade() else {
            return false;
        };
        let scope = crate::control_scope::ControlScope::current();
        let mut stops = Stops::new();
        stops.stop_on_a_thread("ardia-quit-extras", move || {
            let ended = scope.run(|| app.stop_extras_here(deadline));
            drop(app);
            ended
        });
        let ended = stops.ended_by(deadline) || self.extras_stop.finished_by(deadline);
        if !ended {
            log::warn!(
                "the quit goes on while plugins, folder watchers or the control socket may still be stopping"
            );
        }
        ended
    }

    pub(crate) fn stop_extras_here(&self, deadline: Instant) -> bool {
        self.extras_stop.stop_by(deadline, || {
            during(Step::Extras, || {
                let mut stops = Stops::new();
                crate::config_theme::stop(&mut stops);
                let scripts = self.user_scripts.lock().take();
                if let Some(scripts) = scripts {
                    scripts.stop_for_quit(&mut stops);
                }
                let following = self.omnibox_cache.lock().take();
                if let Some((changes, suggestions)) = following {
                    drop(changes);
                    stops.wait_for(suggestions);
                }
                let plugins_ended = self.retire_plugins_v3_by(deadline);
                self.plugin_ui.disconnect();
                let socket_ended = self.stop_control_socket_by(deadline);
                plugins_ended && socket_ended && stops.ended_by(deadline)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn every_limit_ends_with_the_quit() {
        let now = Instant::now();
        let after = |seconds| now + Duration::from_secs(seconds);
        let limits = |quit_by| limits_from(now, Duration::from_secs(3), quit_by);
        assert_eq!(
            limits(None),
            (after(3), now + crate::boot::QUIT_DRAIN.total)
        );
        assert_eq!(limits(Some(after(8))), (after(3), after(8)));
        assert_eq!(limits(Some(after(1))), (after(1), after(1)));
        assert_eq!(limits(Some(now)), (now, now));
    }

    #[test]
    fn a_quit_out_of_time_never_waits_for_an_extra_that_is_still_stopping() {
        let engine: Arc<dyn ardia_engine::BrowserEngine> =
            Arc::new(ardia_engine::MockBrowserEngine::started());
        let store = Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_state::BrowserState::default(),
            ardia_state::ids::IdGen::with_launch("extras"),
        ));
        let app = AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
        let far = Instant::now() + Duration::from_secs(60);
        assert!(app.stop_extras_by(far), "nothing is running");
        let stuck = app.user_scripts.lock();
        let (stopped, answer) = std::sync::mpsc::sync_channel(1);
        let quitting = Arc::clone(&app);
        std::thread::spawn(move || {
            let limit = Instant::now() + Duration::from_millis(100);
            let _ = stopped.send(quitting.stop_extras_by(limit));
        });
        let answer = answer.recv_timeout(Duration::from_secs(20));
        drop(stuck);
        assert_eq!(answer, Ok(false), "the quit waits without a limit");
        assert!(app.stop_extras_by(far));
        assert!(!app.extras_stop.stop_by(far, || false));
        assert!(
            !app.stop_extras_by(far),
            "a later stop forgets what is left"
        );
    }
}
