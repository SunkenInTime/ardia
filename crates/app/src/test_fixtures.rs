use state::ids::IdGen;
use state::persistence::session::{LoadOptions, SessionData};
use state::{BrowserState, BrowserStore};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) fn count_wakes_on_this_thread(app: &crate::AppCoordinator) -> Arc<AtomicUsize> {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    let test_thread = std::thread::current().id();
    app.set_waker(move || {
        if std::thread::current().id() == test_thread {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    wakes.store(0, Ordering::SeqCst);
    wakes
}

pub(crate) fn fresh_store(ids: IdGen) -> BrowserStore {
    BrowserStore::in_memory(
        BrowserState::from_session(
            SessionData::fresh(LoadOptions::default()),
            1_795_000_000_000,
        ),
        ids,
    )
}

pub(crate) fn settle(app: &crate::AppCoordinator) {
    for _ in 0..12 {
        app.poll_parked();
        if app.pump().rounds == 0 && app.poll_parked() == 0 {
            break;
        }
    }
}

pub(crate) fn link_brings_ardia_forward(
    app: &crate::AppCoordinator,
    engine: &engine::MockBrowserEngine,
    opener: engine::EngineTabId,
) -> bool {
    let page = engine::BrowserEngine::tab_info(engine, opener).expect("the opener is open");
    assert!(page.url.starts_with("https://"), "{opener} is a web page");
    let state = app.shown_state();
    let main = state
        .window_order
        .iter()
        .find(|id| {
            state
                .window(id.as_str())
                .is_some_and(|w| w.kind == state::windows::WindowKind::Main)
        })
        .cloned()
        .expect("a main window");
    let window = app.engine_window(&main).expect("an engine window");
    engine
        .simulate_link_tab(window, opener, "foreground_tab")
        .expect("a link tab");
    engine.emit(engine::EngineEvent::ShowRequested {
        window,
        active: true,
    });
    app.set_ardia_or_its_web_app_in_front(|| true);
    let _ = app.take_effects();
    for _ in 0..12 {
        if app.pump().rounds == 0 {
            break;
        }
    }
    app.take_effects().iter().any(
        |effect| matches!(effect, crate::ShellEffect::FocusWindow { window } if *window == main),
    )
}

const MOST_UPDATES_DELIVERED_AT_THE_END: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptIn {
    Missing,
    Taken,
    Used,
}

thread_local! {
    static OPT_IN: std::cell::Cell<OptIn> = const { std::cell::Cell::new(OptIn::Missing) };
}

pub(crate) fn app_starts() {
    if !gpui::test_is_running() {
        return;
    }
    assert!(
        OPT_IN.get() != OptIn::Missing,
        "a #[gpui::test] that starts the app calls AppThreads::may_wake_windows(cx) first, or one of the app's threads fails it at random"
    );
    OPT_IN.set(OptIn::Used);
}

#[must_use = "window updates left waiting are delivered when this is dropped"]
pub(crate) struct AppThreads(gpui::TestDispatcher);

impl AppThreads {
    pub(crate) fn may_wake_windows(cx: &gpui::TestAppContext) -> Self {
        cx.executor().allow_parking();
        cx.executor().forbid_parking();
        crate::calendar::keep_off_unless_running();
        OPT_IN.set(OptIn::Taken);
        Self(cx.dispatcher.clone())
    }

    fn without_an_app(cx: &gpui::TestAppContext) -> Self {
        let threads = Self::may_wake_windows(cx);
        OPT_IN.set(OptIn::Used);
        threads
    }

    fn deliver_waiting_updates(&self) -> Result<(), usize> {
        let waiting = || self.0.scheduler().pending_task_counts().0;
        for _ in 0..MOST_UPDATES_DELIVERED_AT_THE_END {
            if waiting() == 0 {
                return Ok(());
            }
            self.0.tick(false);
        }
        match waiting() {
            0 => Ok(()),
            left => Err(left),
        }
    }
}

struct OptInEnds;

impl Drop for OptInEnds {
    fn drop(&mut self) {
        OPT_IN.set(OptIn::Missing);
    }
}

impl Drop for AppThreads {
    fn drop(&mut self) {
        let _ends = OptInEnds;
        if std::thread::panicking() {
            return;
        }
        if let Err(waiting) = self.deliver_waiting_updates() {
            panic!("the test ended with {waiting} window updates still waiting");
        }
        assert!(
            OPT_IN.get() == OptIn::Used,
            "AppThreads::may_wake_windows turns GPUI's thread check off, so only a test that starts the app may call it"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::task::Poll;
    use std::thread::{self, ThreadId};

    use futures::channel::oneshot;
    use gpui::TestAppContext;
    use ui::host_data::{HostLink, HostSignal, HostTopics};

    use super::AppThreads;

    struct Listening {
        _link: HostLink,
        heard: Vec<(HostTopics, ThreadId)>,
    }

    impl gpui::Render for Listening {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    #[gpui::test]
    fn a_signal_from_an_app_thread_updates_the_window_on_its_own_thread(cx: &mut TestAppContext) {
        let _threads = AppThreads::without_an_app(cx);
        let signal = HostSignal::new();
        let window = cx.add_window(|window, cx| Listening {
            _link: HostLink::new(
                Some(&signal),
                HostTopics::PEOPLE,
                window,
                cx,
                |view: &mut Listening, topics, _, _| {
                    view.heard.push((topics, thread::current().id()))
                },
            ),
            heard: Vec::new(),
        });
        cx.run_until_parked();
        let heard = |cx: &mut TestAppContext| {
            window
                .update(cx, |view, _, _| view.heard.clone())
                .expect("the window is open")
        };
        thread::scope(|scope| {
            scope.spawn(|| signal.emit(HostTopics::PEOPLE));
        });
        assert!(heard(cx).is_empty(), "nothing runs on the sender's thread");
        cx.run_until_parked();
        let here = thread::current().id();
        assert_eq!(heard(cx), vec![(HostTopics::PEOPLE, here)]);
    }

    #[gpui::test(iterations = 20)]
    fn updates_from_an_app_thread_arrive_in_the_order_they_were_sent(cx: &mut TestAppContext) {
        let _threads = AppThreads::without_an_app(cx);
        let arrived = Rc::new(RefCell::new(Vec::new()));
        let senders: Vec<oneshot::Sender<()>> = (0..20)
            .map(|sent| {
                let (sender, receiver) = oneshot::channel();
                let arrived = Rc::clone(&arrived);
                cx.spawn(async move |_| {
                    receiver.await.expect("the sender outlives its message");
                    arrived.borrow_mut().push(sent);
                })
                .detach();
                sender
            })
            .collect();
        cx.run_until_parked();
        thread::spawn(move || {
            for sender in senders {
                sender.send(()).expect("the window still listens");
            }
        })
        .join()
        .expect("every message is sent");
        assert!(arrived.borrow().is_empty());
        cx.run_until_parked();
        assert_eq!(*arrived.borrow(), (0..20).collect::<Vec<_>>());
    }

    #[gpui::test]
    fn updates_left_at_the_end_are_delivered_or_reported(cx: &mut TestAppContext) {
        let threads = AppThreads::without_an_app(cx);
        let delivered = Rc::new(Cell::new(false));
        let seen = Rc::clone(&delivered);
        cx.spawn(async move |_| seen.set(true)).detach();
        assert_eq!(threads.deliver_waiting_updates(), Ok(()));
        assert!(delivered.get());

        let endless = Rc::new(Cell::new(true));
        let again = Rc::clone(&endless);
        cx.spawn(async move |_| {
            futures::future::poll_fn(|task| {
                if !again.get() {
                    return Poll::Ready(());
                }
                task.waker().wake_by_ref();
                Poll::Pending
            })
            .await;
        })
        .detach();
        assert_eq!(threads.deliver_waiting_updates(), Err(1));
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(threads)));
        endless.set(false);
        let message = ended.expect_err("the test can't pass with updates waiting");
        assert_eq!(
            message.downcast_ref::<String>().map(String::as_str),
            Some("the test ended with 1 window updates still waiting")
        );
    }

    fn failure(run: impl FnOnce()) -> String {
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
        let message = ended.expect_err("it fails");
        message
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                message
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_owned())
            })
            .expect("a message")
    }

    #[gpui::test]
    fn an_app_started_without_the_opt_in_fails_every_time(cx: &mut TestAppContext) {
        use crate::tab_lifecycle::tests::World;
        let _scope = crate::control_scope::ControlScope::isolated();
        let start = || drop(World::new(0));
        for _ in 0..2 {
            assert!(failure(start).contains("may_wake_windows(cx) first"));
        }
        let threads = AppThreads::may_wake_windows(cx);
        start();
        drop(threads);
        assert!(failure(start).contains("may_wake_windows(cx) first"));
    }

    #[gpui::test]
    fn an_app_started_by_the_last_updates_is_still_opted_in(cx: &mut TestAppContext) {
        use crate::tab_lifecycle::tests::World;
        let _scope = crate::control_scope::ControlScope::isolated();
        let threads = AppThreads::may_wake_windows(cx);
        let started = Rc::new(Cell::new(false));
        let seen = Rc::clone(&started);
        cx.spawn(async move |_| {
            drop(World::new(0));
            seen.set(true);
        })
        .detach();
        assert!(!started.get());
        drop(threads);
        assert!(started.get());
        assert!(failure(|| drop(World::new(0))).contains("may_wake_windows(cx) first"));
    }

    #[gpui::test]
    fn an_opt_in_that_starts_no_app_fails(cx: &mut TestAppContext) {
        let threads = AppThreads::may_wake_windows(cx);
        assert!(failure(|| drop(threads)).contains("only a test that starts the app"));
    }

    #[test]
    fn a_test_without_windows_starts_the_app_freely() {
        let _scope = crate::control_scope::ControlScope::isolated();
        assert!(!gpui::test_is_running());
        drop(crate::tab_lifecycle::tests::World::new(0));
    }
}
