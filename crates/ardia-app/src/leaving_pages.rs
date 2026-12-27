use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_engine::{BrowserEngine, EngineTabId, ViewToken};
use ardia_state::{TabId, WindowId};

use crate::coordinator::{AppCoordinator, LeaveState};

pub(crate) const LEAVING_GIVE_UP: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeavingPage {
    Chromium {
        page: EngineTabId,
        leave: Option<LeaveState>,
    },
    Webkit(u64),
}

struct Leaving {
    id: u64,
    tab: TabId,
    view: ViewToken,
    page: LeavingPage,
    until: Instant,
}

#[derive(Default)]
pub(crate) struct LeavingPages {
    on_screen: HashMap<WindowId, Vec<ViewToken>>,
    leaving: Vec<Leaving>,
    last: u64,
}

impl LeavingPages {
    fn on_screen(&self, view: ViewToken) -> bool {
        self.on_screen.values().any(|shown| shown.contains(&view))
    }

    fn keep(&mut self, tab: &TabId, view: ViewToken, page: LeavingPage, until: Instant) -> u64 {
        self.last += 1;
        self.leaving.push(Leaving {
            id: self.last,
            tab: tab.clone(),
            view,
            page,
            until,
        });
        self.last
    }

    fn show(&mut self, window: &WindowId, shown: Vec<ViewToken>) -> Vec<Leaving> {
        if shown.is_empty() {
            self.on_screen.remove(window);
        } else {
            self.on_screen.insert(window.clone(), shown);
        }
        let on_screen = &self.on_screen;
        self.leaving
            .extract_if(.., |left| {
                !on_screen.values().any(|shown| shown.contains(&left.view))
            })
            .collect()
    }

    fn give_up(&mut self, id: u64, now: Instant) -> Option<Result<Leaving, Duration>> {
        let at = self.leaving.iter().position(|left| left.id == id)?;
        let early = self.leaving[at].until.saturating_duration_since(now);
        Some(if early.is_zero() {
            Ok(self.leaving.remove(at))
        } else {
            Err(early)
        })
    }
}

impl AppCoordinator {
    fn waits_to_leave(&self, tab: &TabId, view: ViewToken) -> bool {
        if self.is_shutting_down() {
            return false;
        }
        let listed = self.store().snapshot().tab(tab.as_str()).is_some();
        let bridge = self.bridge.lock();
        let closing = bridge.tab_runtime.get(tab).is_some_and(|r| r.closing);
        (!listed || closing) && bridge.leaving_pages.on_screen(view)
    }

    fn keep_until_off_screen(&self, tab: &TabId, view: ViewToken, page: LeavingPage) {
        let until = self.clock_now() + LEAVING_GIVE_UP;
        let id = (self.bridge.lock().leaving_pages).keep(tab, view, page, until);
        ardia_telemetry::counts::count("closed_pages_kept_until_off_screen");
        self.give_up_in(id, LEAVING_GIVE_UP);
    }

    pub(crate) fn leave_chromium_page(
        &self,
        tab: &TabId,
        view: Option<ViewToken>,
        page: EngineTabId,
        leave: Option<LeaveState>,
        engine: &Arc<dyn BrowserEngine>,
    ) {
        if let Some(view) = view.filter(|view| self.waits_to_leave(tab, *view)) {
            self.keep_until_off_screen(tab, view, LeavingPage::Chromium { page, leave });
        } else {
            self.close_left_page(tab, page, leave, engine);
        }
    }

    pub(crate) fn leave_webkit_page(&self, tab: &TabId) {
        if let Some(view) = crate::webkit::page::view(tab).map(|view| view.token())
            && self.waits_to_leave(tab, view)
            && let Some(left) = crate::webkit::page::leave(tab)
        {
            self.keep_until_off_screen(tab, view, LeavingPage::Webkit(left));
        } else {
            crate::webkit::page::close(tab);
        }
    }

    fn give_up_in(&self, id: u64, delay: Duration) {
        let timed = self.later_under(
            "ardia-leaving-page",
            crate::counted::token(),
            delay,
            move |me| me.give_up_waiting(id),
        );
        if !timed {
            let far = self.clock_now() + LEAVING_GIVE_UP;
            let gone = self.bridge.lock().leaving_pages.give_up(id, far);
            if let Some(Ok(left)) = gone {
                self.close_leaving_page(left);
            }
        }
    }

    fn give_up_waiting(&self, id: u64) {
        let now = self.clock_now();
        let gone = self.bridge.lock().leaving_pages.give_up(id, now);
        match gone {
            Some(Ok(left)) => self.close_leaving_page(left),
            Some(Err(early)) => self.give_up_in(id, early),
            None => {}
        }
    }

    pub(crate) fn note_pages_on_screen(&self, window: &WindowId, shown: Vec<ViewToken>) {
        let gone = self.bridge.lock().leaving_pages.show(window, shown);
        if !gone.is_empty() {
            self.require_reconcile();
        }
        for left in gone {
            self.close_leaving_page(left);
        }
    }

    fn close_leaving_page(&self, left: Leaving) {
        match left.page {
            LeavingPage::Webkit(page) => crate::webkit::page::close_left(page),
            LeavingPage::Chromium { page, leave } => {
                if let Some(engine) = self.engine() {
                    self.close_left_page(&left.tab, page, leave, &engine);
                }
            }
        }
    }

    fn close_left_page(
        &self,
        tab: &TabId,
        page: EngineTabId,
        leave: Option<LeaveState>,
        engine: &Arc<dyn BrowserEngine>,
    ) {
        let closed = match leave {
            Some(LeaveState::Agreed { document }) => engine.close_agreed(page, document),
            Some(_) => engine.close_now(page),
            None => engine.close(page),
        };
        if let Err(problem) = closed
            && !problem.is_gone()
        {
            log::warn!("{tab}'s old page didn't close: {problem}");
        }
        self.schedule_memory_trim();
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::actions::Action;
    use ardia_ui::UiHost;

    use super::*;
    use crate::tab_lifecycle::tests::World;

    struct Closing {
        world: World,
        window: WindowId,
        page: EngineTabId,
        start: Instant,
    }

    impl Closing {
        fn new() -> Closing {
            let world = World::new(1);
            let start = Instant::now();
            world.app.set_clock(move || start);
            let window = world.app.store().snapshot().window_order[0].clone();
            let page = world.engine_tab(&world.front);
            let closing = Closing {
                world,
                window,
                page,
                start,
            };
            closing.show(&[closing.view(&closing.world.front)]);
            closing
        }

        fn view(&self, tab: &TabId) -> ViewToken {
            let page = self.world.engine_tab(tab);
            let view = self.world.engine.native_view_handle(page);
            let view = view.expect("a page has its view");
            let token = view.handle().token();
            self.world.app.keep_page_view(page, view);
            token
        }

        fn show(&self, views: &[ViewToken]) {
            let app = &self.world.app;
            app.pages_on_screen(&self.window, views.to_vec());
            self.world.pump();
        }

        fn close(&self, tab: &TabId) {
            let _ = self.world.app.dispatch_action(Action::CloseTabs {
                tabs: vec![tab.clone()],
                last_closes_window: false,
            });
            self.world.pump();
            assert!(self.world.app.engine_tab(tab).is_none());
            assert!(
                self.world
                    .app
                    .store()
                    .snapshot()
                    .tab(tab.as_str())
                    .is_none()
            );
        }

        fn lives(&self) -> bool {
            self.world
                .engine
                .tab_info(self.page)
                .is_ok_and(|info| !info.closed)
        }
    }

    #[test]
    fn reporting_a_page_switch_only_reconciles_when_other_work_requires_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let closing = Closing::new();
        let app = &closing.world.app;
        let old = closing.view(&closing.world.front);
        let new = closing.view(&closing.world.hidden[0]);
        for dirty in [false, true] {
            for views in [&[old, new][..], &[new], &[], &[old]] {
                let before = app.reconcile_runs();
                if dirty {
                    app.mark_dirty();
                }
                closing.show(views);
                let bridge = app.bridge.lock();
                let shown = bridge.leaving_pages.on_screen.get(&closing.window);
                assert_eq!(shown.map(Vec::as_slice).unwrap_or_default(), views);
                assert_eq!(app.reconcile_runs(), before + u64::from(dirty));
            }
        }
    }

    #[test]
    fn a_closed_page_lives_until_its_window_shows_a_frame_without_it() {
        let closing = Closing::new();
        closing.close(&closing.world.front);
        assert!(closing.lives(), "the window still shows the closed page");
        closing.show(&[closing.view(&closing.world.hidden[0])]);
        assert!(!closing.lives());
        assert!(
            closing
                .world
                .app
                .bridge
                .lock()
                .leaving_pages
                .leaving
                .is_empty()
        );
    }

    #[test]
    fn a_tab_undo_clear_brings_back_lets_its_old_page_go_with_the_first_frame_of_the_new_one() {
        let mut closing = Closing::new();
        let tab = closing.world.hidden[0].clone();
        closing.page = closing.world.engine_tab(&tab);
        let old = closing.view(&tab);
        closing.show(&[old]);
        let act = |action: Action| {
            let done = closing.world.app.dispatch_action(action);
            done.expect("the window takes it");
            closing.world.pump();
        };
        let window = closing.window.clone();
        act(Action::ClearUnpinned {
            window: window.clone(),
        });
        assert!(closing.world.app.engine_tab(&tab).is_none());
        assert!(closing.lives(), "the window still shows the cleared page");
        act(Action::UndoClear { window });
        act(Action::ActivateTab { tab: tab.clone() });
        assert_ne!(closing.world.engine_tab(&tab), closing.page);
        let new = closing.view(&tab);
        closing.show(&[old, new]);
        assert!(closing.lives(), "either page can be on screen");
        closing.show(&[new]);
        assert!(!closing.lives(), "the same tab shows its new page now");
        assert!(closing.world.app.engine_tab(&tab).is_some());
    }

    #[test]
    fn a_page_that_asked_before_it_closed_also_waits_for_its_window() {
        let closing = Closing::new();
        {
            let mut bridge = closing.world.app.bridge.lock();
            bridge
                .leave_states
                .insert(closing.page, crate::coordinator::LeaveState::Confirmed);
            bridge.runtime_mut(&closing.world.front).closing = true;
        }
        let engine = closing.world.app.engine().expect("an engine");
        closing
            .world
            .app
            .retire_engine_tab(&closing.world.front, closing.page, &engine);
        assert!(closing.lives(), "its tab is still in the window");
        closing.show(&[]);
        assert!(!closing.lives());
    }

    #[test]
    fn a_page_replaced_in_a_tab_that_stays_open_closes_at_once() {
        let closing = Closing::new();
        let engine = closing.world.app.engine().expect("an engine");
        closing
            .world
            .app
            .retire_engine_tab(&closing.world.front, closing.page, &engine);
        assert!(!closing.lives());
    }

    #[test]
    fn a_page_using_the_camera_microphone_or_screen_closes_at_once() {
        for access in [
            [true, false, false],
            [false, true, false],
            [false, false, true],
        ] {
            let closing = Closing::new();
            let [camera, microphone, screen] = access;
            let mut bridge = closing.world.app.bridge.lock();
            bridge.runtime_mut(&closing.world.front).media_access =
                Some(ardia_engine::MediaAccess {
                    camera,
                    microphone,
                    screen,
                });
            drop(bridge);
            closing.close(&closing.world.front);
            assert!(!closing.lives(), "{access:?}");
        }
    }

    #[test]
    fn a_page_out_of_sight_closes_at_once() {
        let mut closing = Closing::new();
        let hidden = closing.world.hidden[0].clone();
        closing.page = closing.world.engine_tab(&hidden);
        closing.close(&hidden);
        assert!(!closing.lives());
    }

    #[test]
    fn a_closed_page_goes_even_when_its_window_never_draws_again() {
        let closing = Closing::new();
        closing.close(&closing.world.front);
        let app = &closing.world.app;
        let id = app.bridge.lock().leaving_pages.last;
        let start = closing.start;
        app.set_clock(move || start + LEAVING_GIVE_UP / 2);
        app.give_up_waiting(id);
        assert!(closing.lives(), "half the time is left");
        app.set_clock(move || start + LEAVING_GIVE_UP);
        app.give_up_waiting(id);
        assert!(!closing.lives());
    }

    #[test]
    fn a_window_that_goes_away_takes_its_closed_pages_along() {
        let closing = Closing::new();
        closing.close(&closing.world.front);
        closing
            .world
            .app
            .unregister_gpui_window(closing.window.clone());
        closing.world.pump();
        assert!(!closing.lives());
    }

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Show(usize, Option<usize>),
        Close(usize),
        Reopen(usize),
        Wait,
        GiveUp(u64),
    }

    fn free_address(open: &[Option<u64>], book: &LeavingPages) -> u64 {
        let taken = |at: &u64| {
            let left = book.leaving.iter().any(|left| left.view.get() == *at);
            left || open.contains(&Some(*at))
        };
        (1..).find(|at| !taken(at)).expect("an address is free")
    }

    #[test]
    fn no_order_of_events_closes_a_page_a_window_shows_or_keeps_one_nobody_shows() {
        const LENGTH: u32 = 5;
        let steps: Vec<Step> = (0..2)
            .flat_map(|window| [None, Some(0), Some(1)].map(|tab| Step::Show(window, tab)))
            .chain([0, 1].map(Step::Close))
            .chain([0, 1].map(Step::Reopen))
            .chain([Step::Wait])
            .chain([1, 2].map(Step::GiveUp))
            .collect();
        let tab = |index: usize| TabId::new(format!("t{index}"));
        let window = |index: usize| WindowId::new(format!("w{index}"));
        let view = |at: u64| ViewToken::from_raw(at).expect("addresses count from one");
        let start = Instant::now();
        for number in 0..steps.len().pow(LENGTH) {
            let mut book = LeavingPages::default();
            let mut open = [Some(1), Some(2)];
            let mut screens: [Option<u64>; 2] = [None, None];
            let mut now = start;
            let mut rest = number;
            let mut path = Vec::new();
            for _ in 0..LENGTH {
                let step = steps[rest % steps.len()];
                rest /= steps.len();
                path.push(step);
                match step {
                    Step::Show(at, shown) => {
                        screens[at] = shown.and_then(|index| open[index]);
                        let shown = screens[at].map(view).into_iter().collect();
                        for left in book.show(&window(at), shown) {
                            assert!(!screens.contains(&Some(left.view.get())), "{path:?}");
                        }
                    }
                    Step::Close(index) => {
                        let Some(at) = open[index].take() else {
                            continue;
                        };
                        let shown = screens.contains(&Some(at));
                        assert_eq!(book.on_screen(view(at)), shown, "{path:?}");
                        if shown {
                            let until = now + LEAVING_GIVE_UP;
                            book.keep(&tab(index), view(at), LeavingPage::Webkit(0), until);
                        }
                    }
                    Step::Reopen(index) => {
                        if open[index].is_none() {
                            open[index] = Some(free_address(&open, &book));
                        }
                    }
                    Step::Wait => now += LEAVING_GIVE_UP,
                    Step::GiveUp(id) => {
                        let until = book.leaving.iter().find(|left| left.id == id);
                        let until = until.map(|left| left.until);
                        let gone = matches!(book.give_up(id, now), Some(Ok(_)));
                        assert_eq!(gone, until.is_some_and(|until| until <= now), "{path:?}");
                    }
                }
                for left in &book.leaving {
                    let at = Some(left.view.get());
                    assert!(screens.contains(&at), "{path:?}");
                    assert!(!open.contains(&at), "an open page never leaves: {path:?}");
                }
            }
            now += LEAVING_GIVE_UP;
            for id in 1..=book.last {
                book.give_up(id, now);
            }
            assert!(book.leaving.is_empty(), "{path:?}");
        }
    }
}
