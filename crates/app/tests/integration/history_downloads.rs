use std::sync::Arc;

use app::CoordinatorConfig;
use engine::mock::MockCall;
use engine::{BrowserEngine, DownloadEvent, DownloadItem, EngineEvent, MockBrowserEngine};
use state::actions::{Action, NewTab};
use ui::{ClearBrowsingData, UiHost};

use crate::common::{Harness, fresh_store};

fn on(engine: MockBrowserEngine) -> Harness {
    Harness::started(fresh_store("library"), engine, CoordinatorConfig::default())
}

impl Harness {
    fn active_url(&self) -> String {
        let state = self.app.store().snapshot();
        state
            .active_tab(self.window().as_str())
            .map(|tab| tab.url.clone())
            .unwrap_or_default()
    }

    fn history(&self) -> Vec<String> {
        self.app
            .store()
            .snapshot()
            .history_of(&self.profile())
            .map(|h| h.entries().map(|e| e.url.clone()).collect())
            .unwrap_or_default()
    }
}

#[test]
fn the_downloads_page_stays_inside_the_app() {
    let h = Harness::new("library");
    let window = h.window();
    h.app
        .dispatch_action(Action::NewTab {
            window,
            tab: NewTab {
                url: Some("ardia://downloads".into()),
                ..NewTab::default()
            },
        })
        .unwrap();
    h.pump();
    assert_eq!(h.active_url(), "ardia://downloads");
    let state = h.app.store().snapshot();
    let tab = state.active_tab(h.window().as_str()).unwrap();
    assert_eq!(tab.title, "Downloads");
    assert!(h.loads().iter().all(|url| !url.contains("downloads")));
}

#[test]
fn clear_browsing_data_opens_history_and_clears_through_the_engine() {
    let h = Harness::new("library");
    let profile = h.profile();
    for url in ["https://old.example/", "https://new.example/"] {
        h.app
            .dispatch_action(Action::RecordVisit {
                profile: profile.clone(),
                url: url.into(),
                title: url.into(),
                favicon: None,
            })
            .unwrap();
    }
    h.app.run_command("clearBrowsingData", None).unwrap();
    h.pump();
    assert_eq!(h.active_url(), "ardia://history");
    let started_at = state::store::now_ms();
    let reply = h.app.clear_browsing_data(
        profile.clone(),
        ClearBrowsingData {
            history: true,
            site_data: true,
            since: Some(started_at - 3_600_000),
            started_at,
        },
    );
    h.pump();
    let mut reply = reply;
    assert_eq!(reply.try_recv(), Ok(Some(true)));
    assert!(h.history().is_empty(), "the last hour's pages are gone");
    h.app
        .dispatch_action(Action::RecordVisit {
            profile: profile.clone(),
            url: "https://later.example/".into(),
            title: "Later".into(),
            favicon: None,
        })
        .unwrap();
    let reply = h.app.clear_browsing_data(
        profile,
        ClearBrowsingData {
            history: true,
            site_data: false,
            since: None,
            started_at: 0,
        },
    );
    h.pump();
    let mut reply = reply;
    assert_eq!(reply.try_recv(), Ok(Some(true)));
    assert_eq!(
        h.history(),
        vec!["https://later.example/".to_owned()],
        "pages visited after the clear started stay"
    );
}

#[test]
fn removing_many_pages_is_one_change() {
    let h = Harness::new("library");
    let profile = h.profile();
    for n in 0..5 {
        h.app
            .dispatch_action(Action::RecordVisit {
                profile: profile.clone(),
                url: format!("https://p{n}.example/"),
                title: String::new(),
                favicon: None,
            })
            .unwrap();
    }
    h.app
        .dispatch_action(Action::RemoveHistoryPages {
            profile,
            urls: vec!["https://p1.example/".into(), "https://p3.example/".into()],
        })
        .unwrap();
    let left = h.history();
    assert_eq!(left.len(), 3);
    assert!(!left.contains(&"https://p1.example/".to_owned()));
}

#[test]
fn removed_pages_leave_the_engine_history_too() {
    let h = Harness::new("library");
    let profile = h.profile();
    h.app
        .dispatch_action(Action::RemoveHistoryPages {
            profile,
            urls: vec!["https://gone.example/".into()],
        })
        .unwrap();
    h.pump();
    assert!(h.engine.calls().iter().any(|call| matches!(call,
        MockCall::Service { name, args, .. }
            if name == "ac_history_delete_urls" && args["urls"][0] == "https://gone.example/")));
}

#[test]
fn open_when_done_is_used_up_when_the_download_ends() {
    let h = Harness::new("library");
    h.app
        .send(ui::HostCommand::ToggleOpenWhenDone("dl-1".into()));
    assert!(h.app.opens_when_done("dl-1"));
    let item = |state: &str| DownloadItem {
        id: "dl-1".into(),
        url: "https://files.example/a.zip".into(),
        filename: "a.zip".into(),
        path: String::new(),
        state: state.into(),
        ..DownloadItem::default()
    };
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("downloading")),
    }));
    h.pump();
    assert!(h.app.opens_when_done("dl-1"), "still waiting");
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("finished")),
    }));
    h.pump();
    assert!(!h.app.opens_when_done("dl-1"));
}

#[test]
fn a_finished_download_lost_in_an_overflow_is_shown_finished_after_the_engine_lists_it() {
    let engine = MockBrowserEngine::with_bus(engine::EventBus::with_capacity(32));
    engine.run_with_args(&[]).expect("the mock starts");
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let listed = finished.clone();
    let fail_once = std::sync::atomic::AtomicBool::new(true);
    engine.set_service_handler("ac_downloads_list", move |_, _| {
        if listed.load(std::sync::atomic::Ordering::SeqCst)
            && fail_once.swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(engine::EngineError::failed("transient listing failure"));
        }
        Ok(if listed.load(std::sync::atomic::Ordering::SeqCst) {
            serde_json::json!({ "downloads": [{ "id": "dl-9", "filename": "b.zip", "state": "finished" }] })
        } else {
            serde_json::json!({ "downloads": [] })
        })
    });
    let h = on(engine);
    let item = |state: &str| DownloadItem {
        id: "dl-9".into(),
        filename: "b.zip".into(),
        state: state.into(),
        ..DownloadItem::default()
    };
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("downloading")),
    }));
    h.pump();
    let shown = |h: &Harness| {
        h.app
            .store()
            .snapshot()
            .downloads
            .get("dl-9")
            .map(|d| d.state)
    };
    assert_eq!(
        shown(&h),
        Some(state::downloads::DownloadState::Downloading)
    );
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("finished")),
    }));
    let tab = engine::EngineTabId::from_raw(9_999).expect("an id");
    for _ in 0..160 {
        h.engine.emit(EngineEvent::Unresponsive { tab });
    }
    for n in 0..320 {
        h.engine.emit(EngineEvent::PageMessage {
            tab,
            message: engine::PageMessage {
                kind: "notification".into(),
                json: serde_json::json!({ "id": format!("n{n}") }).to_string(),
                frame_id: "1:1".into(),
                main_frame: true,
                origin: Some("https://files.example".into()),
            },
        });
    }
    finished.store(true, std::sync::atomic::Ordering::SeqCst);
    let lists_before = list_calls(&h);
    h.pump();
    h.pump();
    assert_eq!(list_calls(&h), lists_before + 2);
    assert_eq!(
        shown(&h),
        Some(state::downloads::DownloadState::Finished),
        "the finished change was pushed out of the refusal lane; the list after the loss brings it back"
    );
}

#[test]
fn a_download_the_user_cleared_stays_cleared_when_the_engine_lists_again_after_a_loss() {
    let engine = MockBrowserEngine::with_bus(engine::EventBus::with_capacity(32));
    engine.run_with_args(&[]).expect("the mock starts");
    let listing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let lists = listing.clone();
    engine.set_service_handler("ac_downloads_list", move |_, _| {
        Ok(if lists.load(std::sync::atomic::Ordering::SeqCst) {
            serde_json::json!({ "downloads": [{ "id": "dl-gone", "filename": "c.zip", "state": "finished" }] })
        } else {
            serde_json::json!({ "downloads": [] })
        })
    });
    let h = on(engine);
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(DownloadItem {
            id: "dl-gone".into(),
            filename: "c.zip".into(),
            state: "finished".into(),
            ..DownloadItem::default()
        }),
    }));
    h.pump();
    assert!(h.app.store().snapshot().downloads.get("dl-gone").is_some());
    h.app
        .dispatch_action(Action::RemoveDownload {
            id: "dl-gone".into(),
        })
        .expect("removed");
    h.pump();
    listing.store(true, std::sync::atomic::Ordering::SeqCst);
    let lists_before = list_calls(&h);
    let tab = engine::EngineTabId::from_raw(9_998).expect("an id");
    for _ in 0..160 {
        h.engine.emit(EngineEvent::Unresponsive { tab });
    }
    h.pump();
    h.pump();
    assert!(
        list_calls(&h) > lists_before,
        "the loss made the app list the engine's downloads again"
    );
    assert!(
        h.app.store().snapshot().downloads.get("dl-gone").is_none(),
        "a download the user cleared doesn't come back from the engine's list"
    );
}

fn overflow(h: &Harness, raw: u64) {
    let tab = engine::EngineTabId::from_raw(raw).expect("an id");
    for _ in 0..160 {
        h.engine.emit(EngineEvent::Unresponsive { tab });
    }
}

#[test]
fn a_download_whose_every_event_was_lost_appears_when_the_engine_lists_it_after_a_loss() {
    let engine = MockBrowserEngine::with_bus(engine::EventBus::with_capacity(32));
    engine.run_with_args(&[]).expect("the mock starts");
    let listing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let lists = listing.clone();
    engine.set_service_handler("ac_downloads_list", move |_, _| {
        Ok(if lists.load(std::sync::atomic::Ordering::SeqCst) {
            serde_json::json!({ "downloads": [{ "id": "dl-new", "filename": "d.zip", "state": "finished" }] })
        } else {
            serde_json::json!({ "downloads": [] })
        })
    });
    let h = on(engine);
    h.pump();
    listing.store(true, std::sync::atomic::Ordering::SeqCst);
    overflow(&h, 9_997);
    h.pump();
    h.pump();
    assert!(
        h.app.store().snapshot().downloads.get("dl-new").is_some(),
        "a download the app never saw, and the user never removed, comes back from the engine's list"
    );
}

#[test]
fn a_listing_read_before_a_download_finished_never_turns_it_back_to_downloading() {
    let engine = MockBrowserEngine::with_bus(engine::EventBus::with_capacity(32));
    engine.run_with_args(&[]).expect("the mock starts");
    engine.set_service_handler("ac_downloads_list", |_, _| {
        Ok(serde_json::json!({ "downloads": [{ "id": "dl-5", "filename": "e.zip", "state": "downloading" }] }))
    });
    let h = on(engine);
    let item = |state: &str| DownloadItem {
        id: "dl-5".into(),
        filename: "e.zip".into(),
        state: state.into(),
        ..DownloadItem::default()
    };
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("downloading")),
    }));
    h.pump();
    h.engine.gate().hold(|kind| {
        matches!(kind, engine::mock_gate::HeldKind::Service { name, .. } if name == "ac_downloads_list")
    });
    overflow(&h, 9_996);
    h.pump();
    assert!(
        !h.engine.gate().held().is_empty(),
        "the list after the loss is out"
    );
    h.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
        profile: None,
        item: Box::new(item("finished")),
    }));
    h.pump();
    h.engine.gate().stop_holding();
    h.engine.gate().release_all();
    h.pump();
    h.pump();
    assert_eq!(
        h.app
            .store()
            .snapshot()
            .downloads
            .get("dl-5")
            .map(|d| d.state),
        Some(state::downloads::DownloadState::Finished),
        "the older listing's downloading row doesn't replace the finished one"
    );
}

fn list_calls(h: &Harness) -> usize {
    h.engine
        .calls()
        .iter()
        .filter(
            |call| matches!(call, MockCall::Service { name, .. } if name == "ac_downloads_list"),
        )
        .count()
}
