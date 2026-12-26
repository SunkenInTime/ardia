use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ardia_app::CoordinatorConfig;
use ardia_engine::mock::MockCall;
use ardia_engine::{
    BrowserEngine, DownloadEvent, EngineEvent, EngineTabId, EventBus, MockBrowserEngine,
};
use ardia_state::DataDir;
use ardia_state::actions::Action;
use ardia_state::persistence::session::LoadOptions;
use ardia_state::{BrowserStore, Interest, Subscription, Topics};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::common::Harness;

const STATES: [&str; 3] = ["finished", "cancelled", "failed"];

fn guid(n: u32) -> String {
    format!("3f2504e0-4f89-41d3-9a0c-{n:012x}")
}

fn row(n: u32) -> Value {
    json!({
        "id": guid(n), "url": format!("https://files.example/{n}.bin"), "filename": format!("{n}.bin"),
        "path": format!("/home/me/Downloads/{n}.bin"), "state": STATES[n as usize % 3],
        "received": 1024.0, "total": 1024.0, "startTime": 1_795_614_276_481.391 + f64::from(n),
    })
}

fn launch(dir: &std::path::Path, history: &Arc<Mutex<Vec<Value>>>) -> Harness {
    launch_loading(dir, history, &Arc::new(AtomicBool::new(true)))
}

fn launch_loading(
    dir: &std::path::Path,
    history: &Arc<Mutex<Vec<Value>>>,
    loaded: &Arc<AtomicBool>,
) -> Harness {
    let engine = MockBrowserEngine::with_bus(EventBus::with_capacity(32));
    engine.run_with_args(&[]).expect("the mock starts");
    let listed = history.clone();
    let ready = loaded.clone();
    engine.set_service_handler("ac_downloads_list", move |_, _| {
        let history_loaded = ready.load(Ordering::SeqCst);
        Ok(json!({ "downloads": *listed.lock(), "historyLoaded": history_loaded }))
    });
    let kept = history.clone();
    engine.set_service_handler("ac_downloads_command", move |_, args| {
        kept.lock()
            .retain(|row| args["command"] != "remove" || row["id"] != args["id"]);
        Ok(json!({}))
    });
    let store = BrowserStore::open(DataDir::new(dir), LoadOptions::default())
        .expect("the store opens")
        .0;
    let config = CoordinatorConfig {
        data_dir: Some(dir.to_path_buf()),
        ..CoordinatorConfig::default()
    };
    Harness::started(store, engine, config)
}

fn settle(h: &Harness, done: impl Fn(&Harness) -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(h) {
        h.pump();
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        h.pump();
    }
}

fn lists(h: &Harness) -> usize {
    let listing = |call: &MockCall| matches!(call, MockCall::Service { name, .. } if name == "ac_downloads_list");
    h.engine.calls().iter().filter(|call| listing(call)).count()
}

fn listed(h: &Harness) -> Vec<String> {
    h.state()
        .downloads
        .items()
        .iter()
        .map(|d| d.id.to_string())
        .collect()
}

fn count_list_changes(h: &Harness) -> (Arc<AtomicUsize>, Subscription) {
    let changes = Arc::new(AtomicUsize::new(0));
    let counted = changes.clone();
    let counting = h
        .app
        .store()
        .subscribe(Interest::Topics(Topics::DOWNLOADS), move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
    (changes, counting)
}

fn relist_after_lost_events(h: &Harness) {
    let before = lists(h);
    let tab = EngineTabId::from_raw(9_990).expect("an id");
    for _ in 0..160 {
        h.engine.emit(EngineEvent::Unresponsive { tab });
    }
    settle(
        h,
        |h| lists(h) > before,
        "the loss never relisted the engine",
    );
}

#[test]
fn a_saved_list_never_doubles_its_downloads_or_brings_back_removed_ones_from_the_engine() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..6).map(row).collect::<Vec<_>>()));
    let kept: Vec<Value> = history.lock()[3..5].iter().rev().cloned().collect();
    std::fs::write(
        dir.path().join("downloads.json"),
        json!({ "version": 3, "downloads": kept }).to_string(),
    )
    .unwrap();
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| !h.state().downloads.engine_listed().is_empty(),
        "the listing was never marked",
    );
    assert_eq!(
        listed(&h),
        [guid(4), guid(3)],
        "the saved list, once, without the rows removed before"
    );
    relist_after_lost_events(&h);
    assert_eq!(
        listed(&h),
        [guid(4), guid(3)],
        "a relist doesn't change that either"
    );
    history.lock().push(row(7));
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| listed(h).len() == 3,
        "a download newer than the last listing never came",
    );
    assert_eq!(
        listed(&h),
        [guid(7), guid(4), guid(3)],
        "a download newer than the last listing comes"
    );
}

#[test]
fn removed_and_cleared_downloads_leave_the_engine_too_so_the_next_launch_matches() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..6).map(row).collect::<Vec<_>>()));
    {
        let h = launch(dir.path(), &history);
        settle(
            &h,
            |h| listed(h).len() == 6,
            "the engine's history never reached the list",
        );
        h.app
            .dispatch_action(Action::RemoveDownload { id: guid(0) })
            .expect("removed");
        h.app
            .dispatch_action(Action::ClearDownloads { window: None })
            .expect("cleared");
        settle(
            &h,
            |_| history.lock().is_empty(),
            "the engine kept downloads the list let go of",
        );
        assert!(h.app.store().flush(Duration::from_secs(5)));
    }
    history.lock().push(row(9));
    let h = launch(dir.path(), &history);
    settle(&h, |h| !listed(h).is_empty(), "the new download never came");
    assert_eq!(
        listed(&h),
        [guid(9)],
        "only what was downloaded after the clear"
    );
}

#[test]
fn a_listing_before_the_engine_history_loads_never_hides_the_older_history() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(vec![row(5)]));
    let loaded = Arc::new(AtomicBool::new(false));
    let h = launch_loading(dir.path(), &history, &loaded);
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| listed(h) == [guid(5)],
        "this session's download never came",
    );
    assert!(
        h.state().downloads.engine_listed().is_empty(),
        "a listing before the history loads marks nothing"
    );
    history.lock().push(row(1));
    loaded.store(true, Ordering::SeqCst);
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| listed(h).len() == 2,
        "the history older than this session's download was hidden",
    );
    assert_eq!(listed(&h), [guid(5), guid(1)]);
    assert!(!h.state().downloads.engine_listed().is_empty());
}

#[test]
fn a_download_moved_to_the_trash_leaves_the_engine_unless_its_row_changed_first() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..3).map(row).collect::<Vec<_>>()));
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| listed(h).len() == 3,
        "the engine's history never reached the list",
    );
    let changed = ardia_ui::UiHost::conditional_dispatch(h.app.as_ref());
    assert!(!changed(
        Action::RemoveDownload { id: guid(1) },
        Box::new(|_| false)
    ));
    for _ in 0..8 {
        h.pump();
    }
    assert_eq!(
        history.lock().len(),
        3,
        "a row that changed stays in the engine"
    );
    let trashed = ardia_ui::UiHost::conditional_dispatch(h.app.as_ref());
    assert!(trashed(
        Action::RemoveDownload { id: guid(1) },
        Box::new(|state| state.downloads.get(&guid(1)).is_some())
    ));
    settle(
        &h,
        |_| history.lock().iter().all(|row| row["id"] != guid(1)),
        "the engine kept a download moved to the Trash",
    );
    assert_eq!(listed(&h), [guid(2), guid(0)]);
}

#[test]
fn an_empty_loaded_history_still_lets_a_later_download_through_a_saved_list() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("downloads.json"),
        json!({ "version": 3, "downloads": [] }).to_string(),
    )
    .unwrap();
    let history = Arc::new(Mutex::new(Vec::new()));
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| !h.state().downloads.engine_listed().is_empty(),
        "an empty loaded history was never marked",
    );
    history.lock().push(row(7));
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| listed(h) == [guid(7)],
        "a download after the empty listing was hidden as old history",
    );
}

#[test]
fn a_saved_download_moved_elsewhere_keeps_its_destination_when_the_engine_lists_it() {
    let dir = tempfile::tempdir().expect("dir");
    let mut moved = row(3);
    moved["path"] = json!("/home/me/Moved/3.bin");
    std::fs::write(
        dir.path().join("downloads.json"),
        json!({ "version": 3, "downloads": [moved] }).to_string(),
    )
    .unwrap();
    let history = Arc::new(Mutex::new(vec![row(3)]));
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| !h.state().downloads.engine_listed().is_empty(),
        "the listing was never marked",
    );
    let shown = h
        .state()
        .downloads
        .get(&guid(3))
        .cloned()
        .expect("the saved row");
    assert_eq!(shown.path, "/home/me/Moved/3.bin");
}

#[test]
fn a_removal_the_engine_refuses_stays_removed_across_a_restart_and_is_sent_again() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(vec![row(0), row(1)]));
    let loaded = Arc::new(AtomicBool::new(false));
    let refusing = Arc::new(AtomicBool::new(true));
    let refuse_removals = |h: &Harness| {
        let (kept, refused) = (history.clone(), refusing.clone());
        h.engine
            .set_service_handler("ac_downloads_command", move |_, args| {
                if refused.load(Ordering::SeqCst) {
                    return Err(ardia_engine::EngineError::failed("profile not loaded"));
                }
                kept.lock().retain(|row| row["id"] != args["id"]);
                Ok(json!({}))
            });
    };
    {
        let h = launch_loading(dir.path(), &history, &loaded);
        refuse_removals(&h);
        settle(
            &h,
            |h| listed(h).len() == 2,
            "the engine's downloads never came",
        );
        h.app
            .dispatch_action(Action::RemoveDownload { id: guid(1) })
            .expect("removed");
        for _ in 0..8 {
            h.pump();
        }
        assert_eq!(history.lock().len(), 2, "the engine refused the removal");
        assert!(h.app.store().flush(Duration::from_secs(5)));
    }
    let h = launch_loading(dir.path(), &history, &loaded);
    refuse_removals(&h);
    settle(
        &h,
        |h| lists(h) > 0 && listed(h) == [guid(0)],
        "the refused removal came back",
    );
    refusing.store(false, Ordering::SeqCst);
    loaded.store(true, Ordering::SeqCst);
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| {
            history.lock().iter().all(|row| row["id"] != guid(1))
                && h.state().downloads.engine_removals().is_empty()
        },
        "the removal was never sent again once the engine could take it",
    );
    assert_eq!(listed(&h), [guid(0)]);
}

#[test]
fn a_clear_forgets_the_answered_removals_at_once_and_keeps_the_refused_and_unanswered_ones() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..5).map(row).collect::<Vec<_>>()));
    let (refused, stuck) = (guid(1), guid(2));
    let pending = |h: &Harness| -> Vec<String> {
        let removals = h.state().downloads.engine_removals().clone();
        removals.into_keys().collect()
    };
    {
        let h = launch(dir.path(), &history);
        settle(
            &h,
            |h| listed(h).len() == 5 && !h.state().downloads.engine_listed().is_empty(),
            "the engine's history never reached the list",
        );
        let (kept, refuses) = (history.clone(), refused.clone());
        h.engine
            .set_service_handler("ac_downloads_command", move |_, args| {
                if args["id"] == refuses.as_str() {
                    return Err(ardia_engine::EngineError::failed("profile not loaded"));
                }
                kept.lock().retain(|row| row["id"] != args["id"]);
                Ok(json!({}))
            });
        let waits = stuck.clone();
        h.engine.gate().hold(move |kind| {
            matches!(kind, ardia_engine::mock_gate::HeldKind::Service { name, args, .. }
                if name == "ac_downloads_command" && args["id"] == waits.as_str())
        });
        let (changes, _counting) = count_list_changes(&h);
        h.app
            .dispatch_action(Action::ClearDownloads { window: None })
            .expect("cleared");
        h.pump();
        assert!(listed(&h).is_empty());
        assert_eq!(pending(&h), [refused.clone(), stuck]);
        assert_eq!(
            changes.load(Ordering::SeqCst),
            2,
            "one change clears the rows and one forgets the three answered removals"
        );
        h.engine.gate().stop_holding();
        h.engine.gate().release_all();
        settle(
            &h,
            |h| pending(h) == [refused.clone()],
            "the late answer was never heard",
        );
        assert!(h.app.store().flush(Duration::from_secs(5)));
    }
    assert_eq!(history.lock().len(), 1, "the engine refused one removal");
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| history.lock().is_empty() && pending(h).is_empty(),
        "the refused removal was never sent again after a restart",
    );
    assert!(listed(&h).is_empty(), "the refused removal came back");
}

#[test]
fn a_relist_sends_the_refused_removals_again_and_forgets_them_at_once() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..5).map(row).collect::<Vec<_>>()));
    let h = launch(dir.path(), &history);
    settle(
        &h,
        |h| listed(h).len() == 5 && !h.state().downloads.engine_listed().is_empty(),
        "the engine's history never reached the list",
    );
    let refusing = Arc::new(AtomicBool::new(true));
    let (kept, refused) = (history.clone(), refusing.clone());
    h.engine
        .set_service_handler("ac_downloads_command", move |_, args| {
            if refused.load(Ordering::SeqCst) {
                return Err(ardia_engine::EngineError::failed("profile not loaded"));
            }
            kept.lock().retain(|row| row["id"] != args["id"]);
            Ok(json!({}))
        });
    h.app
        .dispatch_action(Action::ClearDownloads { window: None })
        .expect("cleared");
    h.pump();
    assert_eq!(h.state().downloads.engine_removals().len(), 5);
    refusing.store(false, Ordering::SeqCst);
    let (changes, _counting) = count_list_changes(&h);
    relist_after_lost_events(&h);
    settle(
        &h,
        |h| h.state().downloads.engine_removals().is_empty(),
        "the refused removals were never sent again",
    );
    assert!(history.lock().is_empty() && listed(&h).is_empty());
    assert_eq!(
        changes.load(Ordering::SeqCst),
        1,
        "the five answered removals are forgotten together"
    );
}

#[test]
fn a_listing_asked_for_before_a_removal_never_forgets_that_removal() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(vec![row(0)]));
    let h = launch(dir.path(), &history);
    h.engine
        .set_service_handler("ac_downloads_command", |_, _| {
            Err(ardia_engine::EngineError::failed("profile not loaded"))
        });
    settle(
        &h,
        |h| listed(h) == [guid(0)] && !h.state().downloads.engine_listed().is_empty(),
        "the engine's history never reached the list",
    );
    let profile = h
        .state()
        .downloads
        .get(&guid(0))
        .and_then(|d| d.profile.clone());
    h.engine.gate().hold(|kind| {
        matches!(kind, ardia_engine::mock_gate::HeldKind::Service { name, .. } if name == "ac_downloads_list")
    });
    let tab = EngineTabId::from_raw(9_990).expect("an id");
    for _ in 0..160 {
        h.engine.emit(EngineEvent::Unresponsive { tab });
    }
    settle(
        &h,
        |h| !h.engine.gate().held().is_empty(),
        "the listing was never asked for",
    );
    let mut later = row(5);
    later["profile"] = json!(profile);
    h.app
        .dispatch_action(Action::UpsertDownload {
            download: Box::new(serde_json::from_value(later).expect("a download")),
        })
        .expect("finished");
    h.app
        .dispatch_action(Action::RemoveDownload { id: guid(5) })
        .expect("removed");
    for _ in 0..8 {
        h.pump();
    }
    assert!(h.state().downloads.engine_removals().contains_key(&guid(5)));
    h.engine.gate().stop_holding();
    h.engine.gate().release_all();
    settle(
        &h,
        |h| h.engine.gate().held().is_empty(),
        "the listing never answered",
    );
    for _ in 0..40 {
        h.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        h.state().downloads.engine_removals().contains_key(&guid(5)),
        "a listing asked for before the removal can't say the engine let it go"
    );
}

fn show_downloads(h: &Harness, shown: bool) {
    let popover = shown.then_some(ardia_state::windows::Popover::Downloads);
    h.app
        .dispatch_action(Action::SetPopover {
            window: h.window(),
            popover,
        })
        .expect("the panel toggles");
    h.pump();
}

#[test]
fn opening_downloads_asks_the_engine_again_for_downloads_the_app_missed() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(Vec::new()));
    let loaded = Arc::new(AtomicBool::new(false));
    let h = launch_loading(dir.path(), &history, &loaded);
    settle(&h, |h| lists(h) > 0, "never listed");
    assert!(
        listed(&h).is_empty(),
        "the launch answer came before the history loaded"
    );
    *history.lock() = (0..6).map(row).collect();
    loaded.store(true, Ordering::SeqCst);
    let asked = lists(&h);
    show_downloads(&h, true);
    settle(
        &h,
        |h| listed(h).len() == 6,
        "opening Downloads never asked again",
    );
    assert_eq!(lists(&h), asked + 1);
    h.pump();
    assert_eq!(lists(&h), asked + 1, "an open panel asks once");
    show_downloads(&h, false);
    history.lock().push(row(6));
    show_downloads(&h, true);
    settle(&h, |h| listed(h).len() == 7, "reopening never asked again");
}

#[test]
fn opening_the_downloads_page_asks_the_engine_again() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(Vec::new()));
    let h = launch(dir.path(), &history);
    settle(&h, |h| lists(h) > 0, "never listed");
    *history.lock() = (0..3).map(row).collect();
    h.app
        .dispatch_action(Action::NewTab {
            window: h.window(),
            tab: ardia_state::actions::NewTab {
                url: Some("ardia://downloads".into()),
                ..ardia_state::actions::NewTab::default()
            },
        })
        .expect("the page opens");
    settle(
        &h,
        |h| listed(h).len() == 3,
        "the downloads page never asked again",
    );
    history.lock().push(row(3));
    show_downloads(&h, true);
    settle(
        &h,
        |h| listed(h).len() == 4,
        "the panel opened beside the page never asked again",
    );
}

fn addresses(h: &Harness) -> Vec<(String, bool)> {
    h.state()
        .downloads
        .items()
        .iter()
        .map(|d| (d.id.to_string(), !d.url.is_empty()))
        .collect()
}

fn clear_history_since(h: &Harness, since: Option<i64>) {
    assert!(clear_answers(h, since, false), "the clear failed");
}

fn clear_answers(h: &Harness, since: Option<i64>, site_data: bool) -> bool {
    let mut reply = ardia_ui::UiHost::clear_browsing_data(
        h.app.as_ref(),
        h.profile(),
        ardia_ui::ClearBrowsingData {
            history: true,
            site_data,
            since,
            started_at: ardia_state::store::now_ms(),
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let answer = loop {
        h.pump();
        match reply.try_recv() {
            Ok(Some(cleared)) => break cleared,
            Ok(None) => assert!(Instant::now() < deadline, "the clear never ended"),
            Err(gone) => panic!("the clear was dropped: {gone}"),
        }
    };
    for _ in 0..4 {
        h.pump();
    }
    answer
}

#[test]
fn a_clear_the_engine_refuses_keeps_history_closed_tabs_and_download_addresses() {
    use ardia_engine::BrowsingDataKind::{Cache, Downloads, History, SiteData};
    let page = "https://kept.example/";
    for (name, refused, history_stays) in [
        ("history", [History, Downloads], true),
        ("site data", [SiteData, Cache], false),
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let rows = Arc::new(Mutex::new((0..2).map(row).collect::<Vec<_>>()));
        let h = launch(dir.path(), &rows);
        settle(&h, |h| listed(h).len() == 2, "the history never came");
        let tab = h
            .app
            .dispatch_action(ardia_state::actions::Action::NewTab {
                window: h.window(),
                tab: ardia_state::actions::NewTab {
                    url: Some(page.into()),
                    ..ardia_state::actions::NewTab::default()
                },
            })
            .expect("the page opens")
            .tab
            .expect("a tab");
        h.app
            .dispatch_action(ardia_state::actions::Action::RecordVisit {
                profile: h.profile(),
                url: page.into(),
                title: String::new(),
                favicon: None,
            })
            .expect("a visit");
        h.app
            .dispatch_action(ardia_state::actions::Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            })
            .expect("the tab closes");
        h.pump();
        let visited = || {
            let state = h.state();
            let visits = state.history_of(&h.profile());
            visits.is_some_and(|all| all.entries().any(|visit| visit.url == page))
        };
        let closed = || h.state().closed.tabs.len();
        let with_address = || addresses(&h).iter().filter(|(_, has)| *has).count();
        assert_eq!(
            (visited(), closed(), with_address()),
            (true, 1, 2),
            "{name}"
        );
        h.engine.keep_data(&refused);
        assert!(!clear_answers(&h, None, true), "{name}: it says it failed");
        let expected = if history_stays {
            (true, 1, 2)
        } else {
            (false, 0, 0)
        };
        assert_eq!((visited(), closed(), with_address()), expected, "{name}");
        assert_eq!(rows.lock().len(), if history_stays { 2 } else { 0 });
        h.engine.keep_data(&[]);
        assert!(clear_answers(&h, None, true), "{name}: another try works");
        assert_eq!(
            (visited(), closed(), with_address()),
            (false, 0, 0),
            "{name}"
        );
        assert_eq!(listed(&h).len(), 2, "{name}: the rows stay");
    }
}

#[test]
fn a_download_the_engine_forgot_before_it_refused_keeps_its_row_without_an_address() {
    let dir = tempfile::tempdir().expect("dir");
    let rows = Arc::new(Mutex::new((0..2).map(row).collect::<Vec<_>>()));
    let h = launch(dir.path(), &rows);
    settle(&h, |h| listed(h).len() == 2, "the history never came");
    h.engine.forget_downloads_then_refuse(&[&guid(1)]);
    assert!(!clear_answers(&h, None, false));
    let mut left = addresses(&h);
    left.sort();
    let mut expected = [(guid(0), true), (guid(1), false)];
    expected.sort();
    assert_eq!(left, expected);
}

#[test]
fn a_download_that_ends_during_a_refused_clear_keeps_its_row_when_its_record_goes_late() {
    let dir = tempfile::tempdir().expect("dir");
    let mut running = row(6);
    running["state"] = json!("downloading");
    let history = Arc::new(Mutex::new(vec![row(0), running]));
    let h = launch(dir.path(), &history);
    settle(&h, |h| listed(h).len() == 2, "the downloads never came");
    let (engine, records) = (Arc::downgrade(&h.engine), history);
    h.engine
        .set_service_handler("ac_downloads_list", move |_, _| {
            let ended = records.lock()[1]["state"] == "downloading";
            if ended {
                *records.lock() = vec![row(0), row(6)];
                let engine = engine.upgrade().expect("the engine");
                engine.emit(EngineEvent::Download(DownloadEvent::Changed {
                    profile: Some("/mock/Default".into()),
                    item: Box::new(serde_json::from_value(row(6)).expect("an item")),
                }));
            }
            Ok(json!({ "downloads": *records.lock(), "historyLoaded": true }))
        });
    let gate = h.engine.gate();
    gate.hold_services(&["ac_downloads_command"]);
    h.engine.forget_downloads_then_refuse(&["none of them"]);
    assert!(!clear_answers(&h, None, false));
    assert_eq!(gate.held().len(), 1, "Ardia asked for the ended one itself");
    h.engine.emit(EngineEvent::Download(DownloadEvent::Removed {
        profile: Some("/mock/Default".into()),
        id: guid(6),
        off_the_record: false,
    }));
    gate.stop_holding();
    gate.release_all();
    for _ in 0..4 {
        h.pump();
    }
    let mut left = addresses(&h);
    left.sort();
    assert_eq!(left, [(guid(0), true), (guid(6), false)]);
}

fn saved_list(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("downloads.json")).expect("the saved list")
}

#[test]
fn clearing_history_forgets_download_addresses_in_both_lists_and_keeps_the_rows() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new((0..4).map(row).collect::<Vec<_>>()));
    let expected = [
        (guid(3), false),
        (guid(2), false),
        (guid(1), true),
        (guid(0), true),
    ];
    {
        let h = launch(dir.path(), &history);
        settle(&h, |h| listed(h).len() == 4, "the history never came");
        clear_history_since(&h, Some(1_795_614_276_483));
        assert_eq!(addresses(&h), expected);
        assert_eq!(
            *history.lock(),
            [row(0), row(1)],
            "the engine keeps only what started before the chosen time"
        );
        relist_after_lost_events(&h);
        assert_eq!(addresses(&h), expected, "a relist changes nothing");
        assert!(h.app.store().flush(Duration::from_secs(5)));
    }
    let saved = saved_list(dir.path());
    assert!(saved.contains("files.example/1.bin"));
    assert!(!saved.contains("files.example/2.bin"), "{saved}");
    let h = launch(dir.path(), &history);
    settle(&h, |h| lists(h) > 0, "never listed");
    assert_eq!(addresses(&h), expected, "the next launch shows the same");
}

#[test]
fn a_running_download_loses_its_address_at_once_and_its_engine_record_when_it_ends() {
    let dir = tempfile::tempdir().expect("dir");
    let mut running = row(0);
    running["state"] = json!("downloading");
    let history = Arc::new(Mutex::new(vec![running.clone()]));
    let h = launch(dir.path(), &history);
    settle(&h, |h| listed(h).len() == 1, "the download never came");
    clear_history_since(&h, None);
    assert_eq!(addresses(&h), [(guid(0), false)]);
    assert_eq!(history.lock().len(), 1, "a running download keeps running");
    let report = |state: &str| {
        let mut item = running.clone();
        item["state"] = json!(state);
        *history.lock() = vec![item.clone()];
        h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
            profile: Some("/mock/Default".into()),
            item: Box::new(serde_json::from_value(item).expect("an item")),
        }));
        for _ in 0..4 {
            h.pump();
        }
    };
    report("downloading");
    assert_eq!(addresses(&h), [(guid(0), false)]);
    assert_eq!(history.lock().len(), 1);
    report("finished");
    settle(
        &h,
        |_| history.lock().is_empty(),
        "the engine kept the address of a download that ended",
    );
    h.engine.emit(EngineEvent::Download(DownloadEvent::Removed {
        profile: Some("/mock/Default".into()),
        id: guid(0),
        off_the_record: false,
    }));
    for _ in 0..4 {
        h.pump();
    }
    assert_eq!(addresses(&h), [(guid(0), false)], "the row stays");
    assert!(h.state().downloads.engine_removals().is_empty());
}

#[test]
fn downloads_that_end_while_the_engine_clears_keep_their_rows_without_their_addresses() {
    let dir = tempfile::tempdir().expect("dir");
    let mut running = row(6);
    running["state"] = json!("downloading");
    let history = Arc::new(Mutex::new(vec![row(0), running]));
    let h = launch(dir.path(), &history);
    settle(&h, |h| listed(h).len() == 2, "the downloads never came");
    assert!(
        h.state()
            .downloads
            .get(&guid(6))
            .is_some_and(|d| d.is_active())
    );
    let (engine, records) = (Arc::downgrade(&h.engine), history.clone());
    h.engine
        .set_service_handler("ac_downloads_list", move |_, _| {
            if records
                .lock()
                .iter()
                .any(|row| row["state"] == "downloading")
            {
                *records.lock() = vec![row(0), row(6), row(7)];
                let engine = engine.upgrade().expect("the engine");
                for ended in [row(6), row(7)] {
                    engine.emit(EngineEvent::Download(DownloadEvent::Changed {
                        profile: Some("/mock/Default".into()),
                        item: Box::new(serde_json::from_value(ended).expect("an item")),
                    }));
                }
            }
            Ok(json!({ "downloads": *records.lock(), "historyLoaded": true }))
        });
    clear_history_since(&h, None);
    assert!(history.lock().is_empty());
    let kept = [(guid(7), false), (guid(6), false), (guid(0), false)];
    assert_eq!(addresses(&h), kept);
    assert!(h.state().downloads.items().iter().all(|d| !d.is_active()));
}

#[test]
fn a_list_asked_before_the_clear_brings_no_address_back_after_it() {
    let dir = tempfile::tempdir().expect("dir");
    let history = Arc::new(Mutex::new(vec![row(0)]));
    let h = launch(dir.path(), &history);
    settle(&h, |h| listed(h).len() == 1, "the download never came");
    history.lock().push(row(7));
    h.engine.gate().hold_services(&["ac_downloads_list"]);
    relist_after_lost_events(&h);
    assert_eq!(h.engine.gate().held().len(), 1);
    clear_history_since(&h, None);
    h.engine.gate().stop_holding();
    h.engine.gate().release_all();
    settle(&h, |h| listed(h).len() == 2, "the held list never came");
    assert_eq!(addresses(&h), [(guid(7), false), (guid(0), false)]);
    assert!(history.lock().is_empty());
}
