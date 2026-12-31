use std::io;
use std::time::Duration;

use crate::coordinator::AppCoordinator;

const TRY_AGAIN_AFTER: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct NoThread {
    timer: bool,
    #[cfg(test)]
    pub(super) refusals: u32,
    #[cfg(test)]
    refuses_timers: bool,
    #[cfg(test)]
    tries_after: Option<Duration>,
}

#[cfg(test)]
pub(super) fn is_refused(coordinator: &AppCoordinator) -> bool {
    let refusals = &mut coordinator.bridge.lock().sync_init.no_thread.refusals;
    let refused = *refusals > 0;
    *refusals = refusals.saturating_sub(1);
    refused
}

pub(super) fn gave_up(coordinator: &AppCoordinator, problem: &io::Error) {
    log::warn!("[sync] sync couldn't start in the background: {problem}");
    let (waits, has_timer) = {
        let mut bridge = coordinator.bridge.lock();
        let init = &mut bridge.sync_init;
        init.building = false;
        init.cold_start = None;
        let waits = !init.choices.is_empty() && !init.closed;
        let has_timer = init.no_thread.timer;
        init.no_thread.timer |= waits;
        (waits, has_timer)
    };
    if !waits {
        super::answer_waiters(coordinator, None);
    } else if !has_timer && !start_timer(coordinator) {
        coordinator.bridge.lock().sync_init.no_thread.timer = false;
        log::warn!("[sync] the sync settings are saved at the next sync start or the quit");
    }
}

fn start_timer(coordinator: &AppCoordinator) -> bool {
    let after = TRY_AGAIN_AFTER;
    #[cfg(test)]
    let after = {
        let no_thread = &coordinator.bridge.lock().sync_init.no_thread;
        if no_thread.refuses_timers {
            return false;
        }
        no_thread.tries_after.unwrap_or(after)
    };
    coordinator.later_under("sync start", crate::counted::token(), after, try_again)
}

fn try_again(coordinator: &AppCoordinator) {
    let (waits, closed) = {
        let mut bridge = coordinator.bridge.lock();
        let init = &mut bridge.sync_init;
        init.no_thread.timer = false;
        (!init.choices.is_empty(), init.closed)
    };
    if closed {
        super::answer_waiters(coordinator, None);
    } else if waits {
        super::warm(coordinator);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use ui::sync_api::{SyncAction, SyncAnswer, SyncReply};

    use super::super::{ChoiceAck, SyncChoice, action, choose_then, engine, running, shutdown_by};
    use super::*;

    const GIVE_UP: Duration = Duration::from_secs(60);

    fn app(data: &std::path::Path, refusals: u32) -> Arc<AppCoordinator> {
        let ids = state::IdGen::with_launch("no-thread");
        let app = AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(ids)),
            Arc::new(::engine::MockBrowserEngine::started()),
            crate::CoordinatorConfig {
                data_dir: Some(data.to_owned()),
                scratch: true,
                ..Default::default()
            },
        );
        app.bridge.lock().sync_init.no_thread.refusals = refusals;
        app
    }

    fn turn_history_off(app: &AppCoordinator) -> Receiver<bool> {
        let (tell, told) = channel();
        let ack = ChoiceAck::new(move |landed| tell.send(landed).unwrap());
        choose_then(app, SyncChoice::Type("history".into(), false), Some(ack));
        told
    }

    fn saved_as_off(data: &std::path::Path) -> bool {
        let (doc, problem) = crate::sync_engine::commits::head_or_legacy_doc(data);
        assert_eq!(problem, None);
        doc.types.get("history") == Some(&false)
    }

    fn waits(app: &AppCoordinator) -> (usize, bool) {
        let bridge = app.bridge.lock();
        let init = &bridge.sync_init;
        (init.choices.len(), init.no_thread.timer)
    }

    #[test]
    fn a_choice_without_a_thread_waits_unsaved_until_a_later_try_saves_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let data = tempfile::tempdir().unwrap();
        let app = app(data.path(), 2);
        let told = turn_history_off(&app);
        for _ in 0..2 {
            assert_eq!(waits(&app), (1, true));
            assert!(!saved_as_off(data.path()), "saved by the caller");
            assert!(told.try_recv().is_err());
            try_again(&app);
        }
        let until = Instant::now() + GIVE_UP;
        while running(&app).is_none() {
            assert!(Instant::now() < until, "sync never starts");
            app.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(told.recv_timeout(GIVE_UP), Ok(true));
        assert!(saved_as_off(data.path()));
        assert_eq!(waits(&app), (0, false));
        shutdown_by(&app, Instant::now() + GIVE_UP);
    }

    #[test]
    fn a_choice_that_never_gets_a_thread_is_saved_by_the_quit() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let data = tempfile::tempdir().unwrap();
        let app = app(data.path(), u32::MAX);
        let told = turn_history_off(&app);
        assert!(shutdown_by(&app, Instant::now() + GIVE_UP).succeeded);
        assert_eq!(told.try_recv(), Ok(true));
        assert!(saved_as_off(data.path()));
        try_again(&app);
        assert_eq!(waits(&app), (0, false));
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        HistoryOff,
        Stop,
        ThreadsComeBack,
        TimersFail,
        TimersWork,
        TimerFires,
        SomeoneAsksForSync,
    }

    const STEPS: [Step; 7] = [
        Step::HistoryOff,
        Step::Stop,
        Step::ThreadsComeBack,
        Step::TimersFail,
        Step::TimersWork,
        Step::TimerFires,
        Step::SomeoneAsksForSync,
    ];

    struct Launch {
        data: tempfile::TempDir,
        _folder: tempfile::TempDir,
        app: Arc<AppCoordinator>,
        settings: Vec<Receiver<bool>>,
        stops: Vec<SyncReply>,
        history_off: bool,
    }

    type State = (bool, bool, bool, bool, bool, bool);

    impl Launch {
        fn with_sync_on() -> Self {
            let data = tempfile::tempdir().unwrap();
            let folder = tempfile::tempdir().unwrap();
            let doc = serde_json::json!({"v": 1, "enabled": true, "folder": folder.path(), "deviceId": "dev-1"});
            std::fs::write(data.path().join("sync.json"), doc.to_string()).unwrap();
            let app = app(data.path(), u32::MAX);
            app.bridge.lock().sync_init.no_thread.tries_after = Some(GIVE_UP * 60);
            Self {
                data,
                _folder: folder,
                app,
                settings: Vec::new(),
                stops: Vec::new(),
                history_off: false,
            }
        }

        fn turn_history_off(&mut self) {
            let (tell, told) = channel();
            let ack = ChoiceAck::new(move |landed| tell.send(landed).unwrap());
            choose_then(
                &self.app,
                SyncChoice::Type("history".into(), false),
                Some(ack),
            );
            self.settings.push(told);
            self.history_off = true;
        }

        fn take(&mut self, step: Step) {
            let edit = |edit: &dyn Fn(&mut NoThread)| {
                edit(&mut self.app.bridge.lock().sync_init.no_thread);
            };
            match step {
                Step::HistoryOff => self.turn_history_off(),
                Step::Stop => {
                    let stop = SyncAction::Stop { delete_data: false };
                    self.stops.push(action(&self.app, stop));
                }
                Step::ThreadsComeBack => edit(&|no_thread| no_thread.refusals = 0),
                Step::TimersFail => edit(&|no_thread| no_thread.refuses_timers = true),
                Step::TimersWork => edit(&|no_thread| no_thread.refuses_timers = false),
                Step::TimerFires => {
                    if waits(&self.app).1 {
                        try_again(&self.app);
                    }
                }
                Step::SomeoneAsksForSync => {
                    engine(&self.app);
                }
            }
            if self.app.bridge.lock().sync_init.building() {
                self.finish_starting();
            }
        }

        fn pump_until<T>(&self, what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
            let until = Instant::now() + GIVE_UP;
            loop {
                self.app.pump();
                if let Some(ready) = ready() {
                    return ready;
                }
                assert!(Instant::now() < until, "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn finish_starting(&mut self) {
            self.pump_until("sync never starts", || running(&self.app));
            for told in std::mem::take(&mut self.settings) {
                assert!(self.pump_until("a setting is never answered", || told.try_recv().ok()));
            }
            for mut stop in std::mem::take(&mut self.stops) {
                let answer = self.pump_until("the stop is never answered", || {
                    stop.try_recv().expect("the stop was dropped")
                });
                assert!(matches!(answer, SyncAnswer::Done), "{answer:?}");
            }
        }

        fn state(&self, stopped: bool) -> State {
            let bridge = self.app.bridge.lock();
            let no_thread = &bridge.sync_init.no_thread;
            (
                self.history_off,
                stopped,
                no_thread.refusals > 0,
                no_thread.refuses_timers,
                no_thread.timer,
                bridge.sync_engine.is_some(),
            )
        }

        fn quit_keeps(self, stopped: bool, steps: &[Step]) {
            assert!(shutdown_by(&self.app, Instant::now() + GIVE_UP).succeeded);
            let (doc, problem) = crate::sync_engine::commits::head_or_legacy_doc(self.data.path());
            assert_eq!(problem, None, "{steps:?}");
            assert_eq!(doc.enabled, !stopped, "{steps:?}");
            if self.history_off {
                assert_eq!(doc.types.get("history"), Some(&false), "{steps:?}");
            }
        }
    }

    #[test]
    fn deleting_sync_data_without_a_thread_never_saves_a_local_stop() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let launch = Launch::with_sync_on();
        let mut reply = action(&launch.app, SyncAction::Stop { delete_data: true });
        let answer = launch.pump_until("delete is never answered", || reply.try_recv().unwrap());
        assert!(matches!(answer, SyncAnswer::Failed(_)));
        assert_eq!(waits(&launch.app), (0, false));
        launch.quit_keeps(false, &[]);
    }

    fn after(steps: &[Step]) -> (Launch, bool) {
        let mut launch = Launch::with_sync_on();
        for step in steps {
            launch.take(*step);
        }
        (launch, steps.contains(&Step::Stop))
    }

    fn quit_after(steps: &[Step]) -> State {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (launch, stopped) = after(steps);
        let state = launch.state(stopped);
        let (history_off, stopped, _, refuses_timers, timer, runs) = state;
        assert!(!timer || history_off || stopped, "nothing waits: {steps:?}");
        let changed = matches!(steps.last(), Some(Step::HistoryOff | Step::Stop));
        assert!(
            runs || timer || refuses_timers || !changed,
            "nobody tries again: {steps:?}"
        );
        launch.quit_keeps(stopped, steps);
        state
    }

    fn quit_after_a_late_start(steps: &[Step]) {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (mut launch, stopped) = after(steps);
        launch.take(Step::ThreadsComeBack);
        launch.take(Step::TimerFires);
        launch.take(Step::SomeoneAsksForSync);
        assert!(running(&launch.app).is_some(), "{steps:?}");
        launch.quit_keeps(stopped, steps);
    }

    fn eight_at_once<T: Send>(paths: &[Vec<Step>], run: impl Fn(&[Step]) -> T + Sync) -> Vec<T> {
        let run = &run;
        let some = |paths: &[Vec<Step>]| -> Vec<T> {
            std::thread::scope(|scope| {
                let mut started = Vec::new();
                for steps in paths {
                    started.push(scope.spawn(move || run(steps)));
                }
                let ended = started.into_iter().map(|one| one.join().unwrap());
                ended.collect()
            })
        };
        paths.chunks(8).flat_map(some).collect()
    }

    #[test]
    fn no_order_of_failures_and_tries_loses_a_setting_or_a_stop() {
        let mut seen = std::collections::HashSet::new();
        let mut paths = vec![Vec::new()];
        while !paths.is_empty() {
            let states = eight_at_once(&paths, quit_after);
            let new: Vec<(Vec<Step>, State)> = std::iter::zip(paths, states)
                .filter(|(_, state)| seen.insert(*state))
                .collect();
            let starts_late: Vec<Vec<Step>> = new
                .into_iter()
                .filter(|(_, (.., runs))| !runs)
                .map(|(steps, _)| steps)
                .collect();
            eight_at_once(&starts_late, quit_after_a_late_start);
            paths = starts_late
                .iter()
                .flat_map(|steps| STEPS.map(|step| [steps.as_slice(), &[step]].concat()))
                .collect();
        }
        assert!(seen.len() > 20, "only {} states", seen.len());
    }

    #[test]
    fn the_timer_starts_sync_by_itself_and_a_stop_still_counts() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let mut launch = Launch::with_sync_on();
        {
            let mut bridge = launch.app.bridge.lock();
            let no_thread = &mut bridge.sync_init.no_thread;
            no_thread.tries_after = Some(Duration::from_millis(5));
            no_thread.refusals = 3;
        }
        launch.turn_history_off();
        let stop = SyncAction::Stop { delete_data: false };
        launch.stops.push(action(&launch.app, stop));
        launch.finish_starting();
        launch.quit_keeps(true, &[]);
    }
}
