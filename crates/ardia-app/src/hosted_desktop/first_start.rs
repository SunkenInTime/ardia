use std::cell::RefCell;
use std::sync::Arc;

use ardia_engine::{BrowserEngine, EngineEvent, EventSubscription};
use parking_lot::Mutex;

use crate::adopt::{Answer, Refusal, Unanswered};
use crate::instance::InstanceLock;

const CLEANUP_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

type RestOfTheStart = Box<dyn FnOnce() -> anyhow::Result<super::Booted>>;

struct Arrivals {
    kept: Arc<Mutex<Vec<EngineEvent>>>,
    _listening: EventSubscription,
}

impl Arrivals {
    fn until_the_app_listens(engine: &dyn BrowserEngine) -> Arrivals {
        let kept: Arc<Mutex<Vec<EngineEvent>>> = Arc::default();
        let listening = engine.subscribe();
        let (keeping, bus) = (kept.clone(), engine.events().clone());
        listening.set_tap(move |event| {
            if asks_for_pages(event) && bus.subscriber_count() == 1 {
                keeping.lock().push(event.clone());
            }
        });
        Arrivals {
            kept,
            _listening: listening,
        }
    }

    fn take(self) -> Vec<EngineEvent> {
        std::mem::take(&mut *self.kept.lock())
    }
}

struct Asking {
    instance: InstanceLock,
    engine: Arc<dyn BrowserEngine>,
    rest: Option<RestOfTheStart>,
    arrivals: Arrivals,
    app: Option<gpui::ApplicationHandle>,
    cleanup: Option<std::sync::mpsc::Receiver<()>>,
}

thread_local! {
    static ASKING: RefCell<Option<Asking>> = const { RefCell::new(None) };
}

pub(super) fn is_asking() -> bool {
    ASKING.with(|slot| slot.try_borrow().map(|slot| slot.is_some()).unwrap_or(true))
}

pub(super) fn engine() -> Option<Arc<dyn BrowserEngine>> {
    ASKING.with(|slot| {
        let slot = slot.try_borrow().ok()?;
        slot.as_ref().map(|asking| asking.engine.clone())
    })
}

pub(super) fn refused(refusal: &Refusal) -> anyhow::Error {
    crate::adopt::refuse_without_backup(refusal);
    anyhow::anyhow!("Ardia didn't start because it couldn't back up its earlier data: {refusal}")
}

pub(super) fn ask(
    engine: Arc<dyn BrowserEngine>,
    app: gpui::Application,
    instance: InstanceLock,
    unanswered: Unanswered,
    rest: RestOfTheStart,
) -> anyhow::Result<()> {
    let refusal = unanswered.refusal().clone();
    let arrivals = Arrivals::until_the_app_listens(engine.as_ref());
    ASKING.set(Some(Asking {
        instance,
        engine,
        rest: Some(rest),
        arrivals,
        app: None,
        cleanup: None,
    }));
    let app = app
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run_embedded(move |cx| {
            crate::shell::claim_identity(cx);
            unanswered.ask(cx, answered)
        });
    if app.update(|cx| cx.windows().is_empty()) {
        drop(ASKING.take());
        return Err(refused(&refusal));
    }
    ASKING.with_borrow_mut(|slot| {
        if let Some(asking) = slot {
            asking.app = Some(app);
        }
    });
    log::info!("asking whether to start without a backup of the earlier data");
    Ok(())
}

fn answered(answer: Answer, refusal: Refusal, cx: &mut gpui::App) {
    let opened = ASKING.with_borrow(|slot| slot.as_ref().is_some_and(|it| it.app.is_some()));
    if !opened {
        return;
    }
    match answer {
        Answer::Quit => {
            crate::adopt::note_start_refused(&refusal);
            let done = cleanup_the_quit_waits_for();
            let dropped = crate::counted::prepare_in_background(
                Some(cx.background_executor()),
                "ardia-drop-queued-links",
                move || {
                    crate::adopt::drop_queued_links(&refusal);
                    let _ = done.send(());
                },
            );
            crate::counted::spawn_in_app(cx, async move |_| {
                let _ = dropped.await;
                super::request_quit();
            })
            .detach();
        }
        Answer::ContinueWithoutBackup => {
            if let Err(problem) = go_on(cx) {
                log::error!("Ardia couldn't start without a backup: {problem:#}");
                super::request_quit();
            }
        }
    }
}

fn cleanup_the_quit_waits_for() -> std::sync::mpsc::Sender<()> {
    let (done, finished) = std::sync::mpsc::channel();
    ASKING.with_borrow_mut(|slot| {
        if let Some(asking) = slot {
            asking.cleanup = Some(finished);
        }
    });
    done
}

fn go_on(cx: &mut gpui::App) -> anyhow::Result<()> {
    let Some(rest) =
        ASKING.with_borrow_mut(|slot| slot.as_mut().and_then(|asking| asking.rest.take()))
    else {
        return Ok(());
    };
    let booted = rest()?;
    let Some(asking) = ASKING.take() else {
        return Ok(());
    };
    super::HOSTED.set(Some(super::Hosted {
        instance: asking.instance,
        coordinator: booted.coordinator.clone(),
        app: asking.app,
        kept: booted.kept,
        stops: booted.stops,
    }));
    crate::shell::install(
        cx,
        booted.coordinator,
        booted.wakes,
        crate::shell::ShellMode::Hosted,
    );
    for event in asking.arrivals.take() {
        asking.engine.events().publish(event);
    }
    Ok(())
}

fn asks_for_pages(event: &EngineEvent) -> bool {
    match event {
        EngineEvent::OpenUrls { .. } => true,
        EngineEvent::WindowRequested { private, urls, .. } => *private || !urls.is_empty(),
        _ => false,
    }
}

pub(super) fn stop() {
    let Some(asking) = ASKING.take() else {
        return;
    };
    let Asking {
        instance,
        app,
        cleanup,
        ..
    } = asking;
    if cleanup.is_some_and(|cleanup| cleanup.recv_timeout(CLEANUP_LIMIT).is_err()) {
        log::warn!("the links another launch left weren't all dropped before Ardia quit");
    }
    if let Some(app) = app {
        app.update(|cx| {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
        });
    }
    drop(instance);
    log::info!("the engine is stopping: the question about the backup is closed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_engine::LinkActivation;

    #[test]
    fn a_link_reaches_either_the_question_or_the_app_and_never_both() {
        let engine = ardia_engine::MockBrowserEngine::started();
        let link = |url: &str| EngineEvent::OpenUrls {
            urls: vec![url.to_owned()],
            sender: None,
            activation: LinkActivation::default(),
            pointer: None,
        };
        let arrivals = Arrivals::until_the_app_listens(&engine);
        engine.events().publish(link("https://before.test/"));
        engine.events().publish(EngineEvent::DockReopen);
        let app = engine.subscribe();
        engine.events().publish(link("https://during.test/"));
        assert_eq!(app.drain(), [link("https://during.test/")]);
        let kept = arrivals.take();
        assert_eq!(kept, [link("https://before.test/")]);
        assert_eq!(engine.events().subscriber_count(), 1);
        for event in kept {
            engine.events().publish(event);
        }
        assert_eq!(app.drain(), [link("https://before.test/")]);
    }

    fn asking(
        data_dir: &std::path::Path,
        app: Option<gpui::ApplicationHandle>,
    ) -> Arc<ardia_engine::MockBrowserEngine> {
        let crate::instance::Claim::Ours(instance) = crate::instance::claim(data_dir).unwrap()
        else {
            panic!("the folder is new");
        };
        let engine = Arc::new(ardia_engine::MockBrowserEngine::started());
        ASKING.set(Some(Asking {
            instance,
            arrivals: Arrivals::until_the_app_listens(engine.as_ref()),
            engine: engine.clone(),
            rest: None,
            app,
            cleanup: None,
        }));
        engine
    }

    #[cfg(unix)]
    struct LeftLink {
        queue: std::path::PathBuf,
        refusal: Refusal,
    }

    #[cfg(unix)]
    impl LeftLink {
        fn new(data_dir: &std::path::Path) -> LeftLink {
            let queue = crate::instance::launch_queue(data_dir).unwrap();
            crate::instance::enqueue(&queue, &["https://left.test/".to_owned()]).unwrap();
            let left = LeftLink {
                queue,
                refusal: Refusal {
                    data_dir: data_dir.to_owned(),
                    reason: crate::adopt::Reason::NotSaved {
                        problem: "the disk is full".into(),
                    },
                    cleanup: None,
                },
            };
            assert_eq!(left.files(), 1);
            left
        }

        fn files(&self) -> usize {
            std::fs::read_dir(&self.queue).unwrap().count()
        }
    }

    #[cfg(unix)]
    impl Drop for LeftLink {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.queue);
        }
    }

    #[cfg(unix)]
    #[gpui::test]
    fn answering_quit_deletes_the_links_another_launch_left(cx: &mut gpui::TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let data_dir = folder.path().canonicalize().unwrap();
        let left = LeftLink::new(&data_dir);
        let engine = asking(&data_dir, Some(cx.application_handle()));
        cx.update(|cx| answered(Answer::Quit, left.refusal.clone(), cx));
        cx.run_until_parked();
        assert!(engine.calls().contains(&ardia_engine::mock::MockCall::Quit));
        stop();
        assert_eq!(left.files(), 0, "the link would open at the next start");
    }

    #[cfg(unix)]
    #[test]
    fn a_start_refused_without_a_question_deletes_the_links_another_launch_left() {
        let folder = tempfile::tempdir().unwrap();
        let left = LeftLink::new(&folder.path().canonicalize().unwrap());
        refused(&left.refusal);
        assert_eq!(left.files(), 0, "the link would open at the next start");
    }

    #[test]
    fn any_quit_waits_until_the_declined_links_are_gone() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let folder = tempfile::tempdir().unwrap();
        let data_dir = folder.path().canonicalize().unwrap();
        let claim = || crate::instance::claim(&data_dir).unwrap();
        asking(&data_dir, None);
        let gone = AtomicBool::new(false);
        let done = cleanup_the_quit_waits_for();
        let (quit_went_on, noticed) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (done, noticed) = (done, noticed);
                let waits = noticed.recv_timeout(std::time::Duration::from_millis(200));
                let taken = matches!(claim(), crate::instance::Claim::Taken { .. });
                gone.store(true, Ordering::SeqCst);
                done.send(()).unwrap();
                assert!(waits.is_err() && taken, "the quit went on too early");
            });
            stop();
            let waited = gone.load(Ordering::SeqCst);
            let _ = quit_went_on.send(());
            assert!(waited, "the quit didn't wait for the links");
        });
        assert!(matches!(claim(), crate::instance::Claim::Ours(_)));
    }

    #[test]
    fn a_link_opened_while_the_question_shows_is_kept_and_a_bare_second_launch_is_not() {
        let window = |private, urls: &[&str]| EngineEvent::WindowRequested {
            private,
            urls: urls.iter().map(|url| (*url).to_owned()).collect(),
            activation: LinkActivation::default(),
        };
        assert!(asks_for_pages(&window(false, &["https://a.test/"])));
        assert!(asks_for_pages(&window(true, &[])));
        assert!(!asks_for_pages(&window(false, &[])));
        assert!(!asks_for_pages(&EngineEvent::Started));
        assert!(asks_for_pages(&EngineEvent::OpenUrls {
            urls: vec!["https://a.test/".into()],
            sender: None,
            activation: LinkActivation::default(),
            pointer: None,
        }));
    }
}
