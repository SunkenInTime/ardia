use std::future::Future;
use std::pin::pin;
use std::task::{Context, Waker};

use ardia_mobile_store::wait_probe::without_waiting;
use ardia_mobile_store::{OpenRequest, TabAction, TabOrigin};

use crate::Core;
use crate::tests::config;

fn opening(url: &str) -> TabAction {
    TabAction::Open {
        request: OpenRequest {
            url: url.to_owned(),
            title: None,
            origin: TabOrigin::Typed,
            is_private: false,
            after: None,
            selecting: true,
            space_id: None,
            received: None,
            pinned_key: None,
        },
    }
}

fn restore(id: &str, selecting: bool) -> TabAction {
    TabAction::RestoreArchived {
        id: id.to_owned(),
        selecting,
    }
}

async fn core_with_an_archived_tab(dir: &std::path::Path) -> (std::sync::Arc<Core>, String) {
    let core = Core::open(config(dir, None)).await.unwrap();
    let tabs = core.tabs();
    let kept = tabs.apply(opening("https://kept.example/"), 1).unwrap();
    let id = kept.opened.unwrap().id;
    tabs.apply(opening("https://shown.example/"), 2).unwrap();
    let ids = vec![id.clone()];
    let undoable = false;
    tabs.apply(TabAction::Archive { ids, undoable }, 3).unwrap();
    core.close().await.unwrap();
    (Core::open(config(dir, None)).await.unwrap(), id)
}

fn urls(core: &Core) -> Vec<String> {
    let open = core.tabs().snapshot().open;
    open.into_iter().map(|tab| tab.url).collect()
}

fn hold_the_disk(core: &Core) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let writer = core.inner.store.database().writer();
    writer.post(move |_| released.recv().unwrap());
    release
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restoring_an_archived_tab_never_waits_on_the_calling_thread() {
    let dir = tempfile::tempdir().unwrap();
    let (core, id) = core_with_an_archived_tab(dir.path()).await;
    let tabs = core.tabs();
    let release = hold_the_disk(&core);
    let mut fetching = pin!(tabs.fetch_archived(id.clone()));
    let mut waker = Context::from_waker(Waker::noop());
    let first = without_waiting(|| fetching.as_mut().poll(&mut waker));
    assert!(first.is_pending(), "answered before the disk did");
    let early = without_waiting(|| tabs.apply(restore(&id, true), 4)).unwrap();
    assert_eq!(early.reopened_ids, Vec::<String>::new());
    without_waiting(|| tabs.apply(opening("https://meanwhile.example/"), 5)).unwrap();
    release.send(()).unwrap();
    assert!(fetching.await.unwrap());

    let restored = without_waiting(|| tabs.apply(restore(&id, true), 6)).unwrap();
    assert_eq!(restored.reopened_ids, std::slice::from_ref(&id));
    assert_eq!(restored.selected_id, Some(id.clone()));
    assert_eq!(urls(&core).len(), 3);
    assert!(!tabs.fetch_archived(id).await.unwrap());
    core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_restored_behind_the_person_moves_neither_tab_nor_space() {
    let dir = tempfile::tempdir().unwrap();
    let (core, id) = core_with_an_archived_tab(dir.path()).await;
    let tabs = core.tabs();
    let before = tabs.snapshot();
    assert!(tabs.fetch_archived(id.clone()).await.unwrap());
    let restored = tabs.apply(restore(&id, false), 4).unwrap();
    assert_eq!(restored.reopened_ids, [id]);
    let after = tabs.snapshot();
    assert_eq!(after.selected_id, before.selected_id);
    assert_eq!(after.spaces, before.spaces);
    assert_eq!(after.open.len(), before.open.len() + 1);
    core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_deleted_while_it_was_fetched_never_comes_back() {
    for forget in [TabAction::ClearArchive, TabAction::ForgetAll] {
        for deleted_during_the_fetch in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (core, id) = core_with_an_archived_tab(dir.path()).await;
            let tabs = core.tabs();
            if deleted_during_the_fetch {
                let release = hold_the_disk(&core);
                let mut fetching = pin!(tabs.fetch_archived(id.clone()));
                let mut waker = Context::from_waker(Waker::noop());
                assert!(fetching.as_mut().poll(&mut waker).is_pending());
                tabs.apply(forget.clone(), 4).unwrap();
                release.send(()).unwrap();
                assert!(!fetching.await.unwrap());
            } else {
                assert!(tabs.fetch_archived(id.clone()).await.unwrap());
                tabs.apply(forget.clone(), 4).unwrap();
            }
            let late = tabs.apply(restore(&id, true), 5).unwrap();
            assert_eq!(late.reopened_ids, Vec::<String>::new());
            assert!(!urls(&core).contains(&"https://kept.example/".to_owned()));
            core.close().await.unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_restored_behind_the_person_never_changes_what_the_next_launch_shows() {
    for on_screen in ["regular", "private", "nothing"] {
        let dir = tempfile::tempdir().unwrap();
        let (core, id) = core_with_an_archived_tab(dir.path()).await;
        let tabs = core.tabs();
        let shown = tabs.snapshot().selected_id.unwrap();
        tabs.apply(opening("https://later.example/"), 10).unwrap();
        let select = |id: &str| TabAction::Select {
            id: Some(id.to_owned()),
        };
        tabs.apply(select(&shown), 20).unwrap();
        match on_screen {
            "private" => {
                let mut private = opening("https://private.example/");
                if let TabAction::Open { request } = &mut private {
                    request.is_private = true;
                }
                tabs.apply(private, 30).unwrap();
            }
            "nothing" => {
                tabs.apply(TabAction::Select { id: None }, 30).unwrap();
            }
            _ => {}
        }
        assert!(tabs.fetch_archived(id.clone()).await.unwrap());
        tabs.apply(restore(&id, false), 40).unwrap();
        let first = tabs.deck_order().remove(0).id;
        let before = Some(first).filter(|first| first != &id);
        let to_the_front = TabAction::Move {
            id: id.clone(),
            before,
        };
        tabs.apply(to_the_front, 41).unwrap();
        let open = tabs.snapshot().open;
        let restored_at = open.iter().find(|tab| tab.id == id).unwrap().last_active_ms;
        core.close().await.unwrap();

        let core = Core::open(config(dir.path(), None)).await.unwrap();
        let selected = core.tabs().snapshot().selected_id;
        assert_eq!(selected, Some(shown), "{on_screen}: the next launch");
        assert_eq!(restored_at, 39, "{on_screen}: when it was last used");
        core.close().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_restored_with_nothing_else_open_is_what_the_next_launch_shows() {
    let dir = tempfile::tempdir().unwrap();
    let (core, id) = core_with_an_archived_tab(dir.path()).await;
    let tabs = core.tabs();
    let id_of_shown = tabs.snapshot().selected_id.unwrap();
    tabs.apply(TabAction::Close { id: id_of_shown }, 10)
        .unwrap();
    assert!(tabs.fetch_archived(id.clone()).await.unwrap());
    tabs.apply(restore(&id, false), 40).unwrap();
    assert_eq!(tabs.snapshot().selected_id, None);
    core.close().await.unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    assert_eq!(core.tabs().snapshot().selected_id, Some(id));
    core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_in_one_step_reads_the_tab_first_and_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let (core, id) = core_with_an_archived_tab(dir.path()).await;
    let tabs = core.tabs();
    assert!(tabs.fetch_archived_waiting(id.clone()).unwrap());
    let restored = tabs.apply(restore(&id, true), 4).unwrap();
    assert_eq!(restored.reopened_ids, std::slice::from_ref(&id));
    assert_eq!(restored.selected_id, Some(id.clone()));
    assert!(!tabs.fetch_archived_waiting(id).unwrap());
    core.close().await.unwrap();
}
