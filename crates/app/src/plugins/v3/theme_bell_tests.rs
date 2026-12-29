use std::cell::Cell;
use std::future::Future;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::task::{Context, Poll};
use std::time::Duration;

use state::Action;
use state::windows::WindowKind;
use ui::UiHost as _;

use super::{ThemeBell, install_ui, ring_on_theme_changes, watch_theme};
use crate::coordinator::AppCoordinator;

fn counting_watch(
    cx: &mut gpui::TestAppContext,
    stop_after: Option<usize>,
) -> (Arc<ThemeBell>, Rc<Cell<usize>>) {
    let bell = Arc::new(ThemeBell::new());
    let pushes = Rc::new(Cell::new(0));
    cx.update({
        let bell = Arc::clone(&bell);
        let pushes = Rc::clone(&pushes);
        move |cx| {
            watch_theme(cx, bell, move |_| {
                pushes.set(pushes.get() + 1);
                if stop_after.is_some_and(|limit| pushes.get() >= limit) {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
        }
    });
    cx.run_until_parked();
    (bell, pushes)
}

fn no_timer_armed(cx: &gpui::TestAppContext) -> bool {
    !cx.executor()
        .dispatcher()
        .as_test()
        .unwrap()
        .advance_clock_to_next_timer()
}

fn test_coordinator() -> Arc<AppCoordinator> {
    let store = Arc::new(state::BrowserStore::in_memory(
        state::BrowserState::from_session(
            state::persistence::session::SessionData::fresh(
                state::persistence::session::LoadOptions::default(),
            ),
            1_795_000_000_000,
        ),
        state::ids::IdGen::with_launch("themebell"),
    ));
    let engine: Arc<dyn engine::BrowserEngine> = Arc::new(engine::MockBrowserEngine::started());
    AppCoordinator::new(store, engine, crate::CoordinatorConfig::default())
}

#[gpui::test]
fn the_installed_theme_watch_arms_no_timer_and_ends_only_when_plugins_retire(
    cx: &mut gpui::TestAppContext,
) {
    let data = tempfile::tempdir().unwrap();
    let app = test_coordinator();
    *app.plugins_v3.lock() = Some(super::create(&app, data.path(), true));
    cx.update(|cx| install_ui(cx, &app));
    cx.run_until_parked();
    let watching = Arc::strong_count(app.theme_bell());
    assert!(
        watching > 1,
        "the installed watch holds the coordinator's bell"
    );

    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert!(
        no_timer_armed(cx),
        "an idle installed theme watch keeps a timer armed"
    );

    app.hold_for_quit();
    app.theme_stale();
    cx.run_until_parked();
    assert_eq!(
        Arc::strong_count(app.theme_bell()),
        watching,
        "the theme watch stopped while a quit could still be cancelled"
    );

    app.retire_plugins_v3();
    cx.run_until_parked();
    assert_eq!(
        Arc::strong_count(app.theme_bell()),
        1,
        "the theme watch and its store subscription outlived the plugins"
    );
}

#[gpui::test]
fn rings_coalesce_into_one_push(cx: &mut gpui::TestAppContext) {
    let (bell, pushes) = counting_watch(cx, None);
    assert_eq!(pushes.get(), 1, "the first theme goes out without a ring");

    bell.ring();
    bell.ring();
    bell.ring();
    cx.run_until_parked();
    assert_eq!(pushes.get(), 2, "rings before the watch runs push once");

    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(pushes.get(), 2, "an idle theme watch woke the browser");
    assert!(no_timer_armed(cx));
}

#[gpui::test]
fn a_watch_that_breaks_ignores_later_rings(cx: &mut gpui::TestAppContext) {
    let (bell, pushes) = counting_watch(cx, Some(2));
    bell.ring();
    cx.run_until_parked();
    assert_eq!(pushes.get(), 2);

    bell.ring();
    cx.run_until_parked();
    assert_eq!(pushes.get(), 2, "a stopped theme watch pushed again");
}

struct Woken(std::sync::Mutex<Sender<()>>);

impl futures::task::ArcWake for Woken {
    fn wake_by_ref(woken: &Arc<Self>) {
        let _ = woken.0.lock().unwrap().send(());
    }
}

#[test]
fn a_ring_from_a_store_thread_wakes_a_parked_watch() {
    let bell = Arc::new(ThemeBell::new());
    assert!(bell.take_ring());
    let (woke, heard) = channel();
    let waker = futures::task::waker(Arc::new(Woken(std::sync::Mutex::new(woke))));
    let mut task = Context::from_waker(&waker);
    let mut rung = std::pin::pin!(bell.rung());
    assert!(
        rung.as_mut().poll(&mut task).is_pending(),
        "the watch parks until a ring"
    );

    let ringer = {
        let bell = Arc::clone(&bell);
        std::thread::spawn(move || bell.ring())
    };
    heard
        .recv_timeout(Duration::from_secs(10))
        .expect("a ring from another thread woke the parked watch");
    ringer.join().unwrap();
    assert_eq!(rung.as_mut().poll(&mut task), Poll::Ready(()));
}

fn work_profile(store: &state::BrowserStore) -> state::ProfileId {
    store
        .dispatch(Action::CreateProfile {
            name: "Work".to_owned(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap()
}

fn rings_on_switch(kind: WindowKind) -> bool {
    let host = ui::MockUiHost::fresh();
    let store = host.store();
    let switched = host
        .open_window(kind, Some("https://example.com/"))
        .expect("the switched window");
    host.open_window(WindowKind::Incognito, Some("https://example.org/"))
        .expect("an incognito window in front");
    let profile = work_profile(store);
    let state = store.snapshot();
    assert_ne!(
        state.focus_order.first(),
        Some(&switched),
        "the switched window isn't the first in focus order"
    );
    let bell = Arc::new(ThemeBell::new());
    let _watch = ring_on_theme_changes(store, &bell);
    assert!(bell.take_ring());
    store
        .dispatch(Action::SwitchProfile {
            window: switched,
            profile,
        })
        .expect("the window switches profile");
    bell.take_ring()
}

#[test]
fn a_profile_switch_behind_another_window_rings_the_theme_bell() {
    assert!(
        rings_on_switch(WindowKind::Main),
        "a main window behind an incognito one switched profile without a ring"
    );
}

#[test]
fn a_little_ardia_profile_switch_rings_the_theme_bell() {
    assert!(
        rings_on_switch(WindowKind::LittleArdia),
        "Little Ardia switched profile in place without a ring"
    );
}

#[test]
fn a_config_theme_reload_rings_the_theme_bell() {
    let _isolated = crate::config_theme::isolated_base_theme();
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::create_dir_all(config.join("themes")).unwrap();
    std::fs::write(
        config.join("themes").join("nord.json"),
        r##"{"light":{"toastFill":"rgb(1,2,3)"},"dark":{"toastFill":"rgb(4,5,6)"}}"##,
    )
    .unwrap();
    std::fs::write(
        config.join(crate::config_theme::CONFIG_FILE),
        r#"{"theme":"nord"}"#,
    )
    .unwrap();
    let app = test_coordinator();
    assert!(app.theme_bell().take_ring());

    let theme = crate::config_theme::wired(&app, config);
    assert!(theme.reconcile(), "the custom theme applied");
    assert!(
        app.theme_bell().take_ring(),
        "a custom theme reload didn't ring the theme bell"
    );
}
