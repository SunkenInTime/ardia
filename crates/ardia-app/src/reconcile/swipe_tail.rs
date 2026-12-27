use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_engine::BrowserEngine;
use ardia_state::WindowId;
use ardia_state::actions::Action;
use ardia_ui::sidebar::pager;

use crate::coordinator::AppCoordinator;

const LONGEST_HOLD: Duration = Duration::from_millis(500);
const LOOK_AGAIN: Duration = Duration::from_millis(32);

#[derive(Debug)]
struct Held {
    generation: u64,
    window: WindowId,
    until: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct SwipeTail {
    held: Option<Held>,
    generation: u64,
}

impl SwipeTail {
    fn hold(&mut self, window: WindowId, now: Instant) -> Option<u64> {
        if let Some(held) = &mut self.held {
            held.window = window;
            return None;
        }
        self.generation += 1;
        self.held = Some(Held {
            generation: self.generation,
            window,
            until: now + LONGEST_HOLD,
        });
        Some(self.generation)
    }

    fn is_held(&self, generation: u64) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.generation == generation)
    }

    fn waits(&self, now: Instant, swiping: impl FnOnce(&WindowId) -> bool) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| now < held.until && swiping(&held.window))
    }

    fn release(&mut self) -> bool {
        self.held.take().is_some()
    }
}

impl AppCoordinator {
    pub(crate) fn window_swiped_by(&self, action: &Action) -> Option<WindowId> {
        match action {
            Action::SwitchProfile { window, .. }
                if self.on_main_thread()
                    && self.is_started()
                    && pager::swiping(window.as_str(), self.clock_now()) =>
            {
                Some(window.clone())
            }
            _ => None,
        }
    }

    pub(crate) fn reconcile_for_swipe(&self, window: WindowId) {
        let fresh = self.bridge.lock().swipe_tail.hold(window, self.clock_now());
        self.reconcile_in(false);
        let Some(generation) = fresh else {
            return;
        };
        let clock = self.clock();
        let me = self.weak();
        self.spawn(async move {
            loop {
                let slept = clock.sleep("ardia-profile-swipe-tail", LOOK_AGAIN).await;
                let Some(app) = me.upgrade() else {
                    return;
                };
                if !app.bridge.lock().swipe_tail.is_held(generation) {
                    return;
                }
                if slept.is_err() || !app.swipe_tail_waits() {
                    app.finish_swipe_tail();
                    return;
                }
            }
        });
    }

    pub(super) fn swipe_tail_waits(&self) -> bool {
        let now = self.clock_now();
        self.bridge
            .lock()
            .swipe_tail
            .waits(now, |window| pager::swiping(window.as_str(), now))
    }

    pub(super) fn release_swipe_tail(&self) -> bool {
        self.bridge.lock().swipe_tail.release()
    }

    fn finish_swipe_tail(&self) {
        if !self.release_swipe_tail() || self.is_shutting_down() {
            return;
        }
        if let Some(engine) = self.engine().filter(|engine| engine.is_started()) {
            self.apply_tab_settings(&self.shown_state(), &engine, false);
            self.apply_unhurried_settings(&engine);
        }
        self.password_app_profile_shown();
    }

    pub(super) fn apply_unhurried_settings(&self, engine: &Arc<dyn BrowserEngine>) {
        let state = self.shown_state();
        self.apply_video_upscaling(state.settings.video_upscaling, engine);
        self.apply_adaptive_dark(&state, engine);
        self.apply_pip_close_pauses_video(state.settings.pip_close_pauses_video, engine);
        self.apply_pip_glass(state.settings.liquid_glass_enabled(), engine);
        self.apply_pip_captions(&state.settings, engine.as_ref());
        self.sync_global_hotkey();
        self.apply_command_scroll_zoom(state.settings.command_scroll_zoom);
        self.apply_wheel_zoom(state.settings.command_scroll_zoom, engine);
        self.apply_mouse_gestures(state.settings.mouse_gestures);
        self.apply_middle_click_autoscroll(state.settings.middle_click_autoscroll);
    }
}

#[cfg(test)]
mod tests {
    use ardia_engine::mock::MockCall;
    use ardia_engine::{EngineEvent, EngineTabId, TabCommand};
    use ardia_state::actions::NewTab;
    use ardia_state::{ProfileId, TabId};
    use ardia_ui::sidebar::pager::{Phase, with_pager};

    use super::*;
    use crate::tab_lifecycle::tests::World;

    #[test]
    fn held_work_always_runs_by_its_deadline_and_never_waits_without_a_swipe() {
        const STEPS: u32 = 7;
        let step = LONGEST_HOLD / 4;
        let start = Instant::now();
        let windows = [WindowId::from("one"), WindowId::from("two")];
        for mut code in 0..6u32.pow(STEPS) {
            let mut tail = SwipeTail::default();
            let mut now = start;
            let mut swiping = [false; 2];
            let mut held_since = None;
            let mut timers = Vec::new();
            for _ in 0..STEPS {
                match code % 6 {
                    event @ (0 | 1) => {
                        let which = event as usize;
                        swiping[which] = true;
                        let timer = tail.hold(windows[which].clone(), now);
                        assert_eq!(timer.is_some(), held_since.is_none());
                        timers.extend(timer);
                        held_since.get_or_insert(now);
                    }
                    2 => swiping[0] = false,
                    3 => swiping[1] = false,
                    4 => now += step,
                    _ => {
                        assert_eq!(tail.release(), held_since.take().is_some());
                    }
                }
                code /= 6;
                assert_eq!(
                    timers.iter().filter(|timer| tail.is_held(**timer)).count(),
                    usize::from(held_since.is_some()),
                    "each hold keeps only the timer it started"
                );
                let waits = tail.waits(now, |window| swiping[usize::from(*window == windows[1])]);
                if waits {
                    let since = held_since.expect("only held work waits");
                    assert!(now < since + LONGEST_HOLD, "a new swipe moved the deadline");
                    assert!(swiping.contains(&true));
                }
            }
        }
    }

    struct Swiped {
        world: World,
        window: WindowId,
        work: ProfileId,
        work_tab: TabId,
        start: Instant,
    }

    impl Swiped {
        fn new() -> Self {
            let world = World::new(1);
            let app = &world.app;
            let start = Instant::now();
            app.set_clock(move || start);
            let state = app.store().snapshot();
            let window = state.window_order[0].clone();
            let home = state.windows[&window].profile_id.clone();
            let work = app
                .dispatch_action(Action::CreateProfile {
                    name: "Work".into(),
                    color: None,
                    icon: None,
                })
                .unwrap()
                .profile
                .unwrap();
            let work_tab = app
                .dispatch_action(Action::NewTab {
                    window: window.clone(),
                    tab: NewTab {
                        url: Some("https://work.example/".into()),
                        profile: Some(work.clone()),
                        ..NewTab::default()
                    },
                })
                .unwrap()
                .tab
                .unwrap();
            world.pump();
            app.dispatch_action(Action::SwitchProfile {
                window: window.clone(),
                profile: home.clone(),
            })
            .unwrap();
            world.pump();
            for tab in [&world.hidden[0], &work_tab] {
                app.store()
                    .dispatch(Action::SetZoom {
                        tab: tab.clone(),
                        zoom: 1.5,
                    })
                    .unwrap();
            }
            with_pager(window.as_str(), |pager| {
                pager.sync(&home, Some(0), start);
            });
            Self {
                world,
                window,
                work,
                work_tab,
                start,
            }
        }

        fn slide(&self) {
            with_pager(self.window.as_str(), |pager| {
                pager.page_to(&self.work, 1, self.start, true);
            });
        }

        fn drag(&self) {
            with_pager(self.window.as_str(), |pager| {
                pager.swipe(Phase::Started, 0.0, 0.0, 200.0, 2, self.start);
                pager.swipe(Phase::Moved, -60.0, 0.0, 200.0, 2, self.start);
            });
            assert!(pager::active(self.window.as_str()));
        }

        fn switch(&self) {
            self.world
                .app
                .dispatch_action(Action::SwitchProfile {
                    window: self.window.clone(),
                    profile: self.work.clone(),
                })
                .unwrap();
        }

        fn at(&self, after: Duration) {
            let now = self.start + after;
            self.world.app.set_clock(move || now);
            self.world.app.poll_parked();
        }

        fn sent(&self, tab: EngineTabId, wanted: impl Fn(&TabCommand) -> bool) -> bool {
            self.world.engine.calls().iter().any(
                |call| matches!(call, MockCall::Tab(id, command) if *id == tab && wanted(command)),
            )
        }

        fn zoomed(&self, tab: EngineTabId) -> bool {
            self.sent(
                tab,
                |command| matches!(command, TabCommand::SetZoom { factor } if *factor == 1.5),
            )
        }

        fn hidden_zoomed(&self) -> bool {
            self.zoomed(self.world.engine_tab(&self.world.hidden[0]))
        }
    }

    #[test]
    fn a_swipe_shows_its_profile_at_once_and_leaves_hidden_tabs_for_after_it_settles() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        swiped.slide();
        swiped.switch();
        let app = &swiped.world.app;
        assert_eq!(
            app.store().snapshot().windows[&swiped.window].profile_id,
            swiped.work
        );
        assert_eq!(
            app.bridge.lock().window_profiles.get(&swiped.window),
            Some(&swiped.work),
            "the engine shows the profile before the dispatch returns"
        );
        assert!(
            swiped.zoomed(swiped.world.engine_tab(&swiped.work_tab)),
            "the page on screen gets its settings at once"
        );
        assert!(!swiped.hidden_zoomed());
        swiped.world.pump();
        swiped.at(LOOK_AGAIN);
        assert!(
            !swiped.hidden_zoomed(),
            "engine events during the slide keep the work waiting"
        );
        swiped.at(Duration::from_secs(1));
        assert!(swiped.hidden_zoomed());
        assert!(!app.release_swipe_tail());
    }

    #[test]
    fn a_hidden_tab_that_reaches_a_muted_site_during_a_swipe_is_muted_at_once() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        let app = &swiped.world.app;
        app.dispatch_action(Action::SetSiteMuted {
            tab: swiped.world.front.clone(),
            muted: true,
        })
        .unwrap();
        swiped.world.pump();
        let page = swiped.world.engine_tab(&swiped.world.hidden[0]);
        let muted = || {
            swiped.sent(page, |command| {
                matches!(command, TabCommand::SetMuted { muted: true })
            })
        };
        app.store()
            .dispatch(Action::SetZoom {
                tab: swiped.world.hidden[0].clone(),
                zoom: 0.75,
            })
            .unwrap();
        let shrunk = || {
            swiped.sent(
                page,
                |command| matches!(command, TabCommand::SetZoom { factor } if *factor == 0.75),
            )
        };
        swiped.slide();
        swiped.switch();
        assert!(!muted());
        swiped.world.engine.emit(EngineEvent::UrlChanged {
            tab: page,
            url: "https://www.front.example/watch".into(),
        });
        swiped.world.pump();
        assert!(app.swipe_tail_waits(), "the swipe is still settling");
        assert!(muted(), "a muted site never plays while the sidebar slides");
        assert!(!shrunk(), "what nobody can see or hear still waits");
        swiped.at(Duration::from_secs(1));
        assert!(shrunk());
    }

    #[test]
    fn a_swipe_that_never_settles_holds_the_work_no_longer_than_its_limit() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        swiped.drag();
        swiped.switch();
        swiped.at(LONGEST_HOLD - Duration::from_millis(1));
        assert!(!swiped.hidden_zoomed());
        swiped.at(LONGEST_HOLD + LOOK_AGAIN);
        assert!(pager::active(swiped.window.as_str()));
        assert!(swiped.hidden_zoomed());
    }

    #[test]
    fn the_next_action_after_a_swipe_finds_nothing_left_waiting() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        swiped.slide();
        swiped.switch();
        assert!(!swiped.hidden_zoomed());
        let opened = swiped
            .world
            .app
            .dispatch_action(Action::NewTab {
                window: swiped.window.clone(),
                tab: NewTab::default(),
            })
            .unwrap()
            .tab
            .unwrap();
        let state = swiped.world.app.store().snapshot();
        assert_eq!(state.tab(opened.as_str()).unwrap().profile_id, swiped.work);
        assert!(swiped.hidden_zoomed());
        assert!(!swiped.world.app.release_swipe_tail());
    }

    #[test]
    fn a_timer_ends_with_its_own_hold_even_when_a_new_swipe_holds_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        swiped.slide();
        swiped.switch();
        let app = &swiped.world.app;
        let one_timer = app.poll_parked();
        for _ in 0..3 {
            assert!(app.release_swipe_tail());
            app.reconcile_for_swipe(swiped.window.clone());
        }
        assert_eq!(app.poll_parked(), one_timer + 3, "none has woken yet");
        swiped.at(LOOK_AGAIN);
        assert_eq!(app.poll_parked(), one_timer);
        assert!(app.swipe_tail_waits(), "the newest hold still waits");
        swiped.at(Duration::from_secs(1));
        assert!(app.poll_parked() < one_timer);
        assert!(swiped.hidden_zoomed());
    }

    #[test]
    fn a_switch_without_a_swipe_leaves_nothing_for_later() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let swiped = Swiped::new();
        swiped.switch();
        assert!(swiped.hidden_zoomed());
        assert!(!swiped.world.app.release_swipe_tail());
    }
}
