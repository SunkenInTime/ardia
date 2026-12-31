use std::path::Path;
use std::sync::{Arc, Weak};

use mobile_store::bookmarks::{Bookmark, BookmarkKind};
use mobile_store::downloads::{DownloadCursor, DownloadRecord, DownloadState, DownloadsChange};
use mobile_store::history::{HistoryChange, Transition, VisitCursor, VisitInput, day_start};
use mobile_store::navigation::NavigationCommit;
use mobile_store::{
    AutoArchiveInterval, OpenRequest, Store, StoreEvent, TabAction, TabOrigin, TabPatch, TabSpaces,
};
use parking_lot::Mutex;

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

fn watched_store(dir: &Path) -> (Store, Arc<Mutex<Vec<StoreEvent>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let store = Store::open(dir, false, Arc::new(move |event| sink.lock().push(event))).unwrap();
    (store, seen)
}

fn open_in(store: &Store, url: &str, space: Option<&str>, now: i64) -> String {
    let request = OpenRequest {
        space_id: space.map(str::to_owned),
        ..OpenRequest::new(url, TabOrigin::Typed)
    };
    store
        .apply(TabAction::Open { request }, now)
        .unwrap()
        .opened
        .unwrap()
        .id
}

fn two_spaces(store: &Store, current: &str, now: i64) {
    store
        .set_spaces(
            TabSpaces {
                current: Some(current.to_owned()),
                default_id: Some("home".to_owned()),
                known: vec!["home".to_owned(), "work".to_owned()],
            },
            now,
        )
        .unwrap();
}

fn order(store: &Store) -> Vec<String> {
    let mut open = store.snapshot().open;
    open.sort_by(|a, b| a.position.total_cmp(&b.position));
    open.into_iter().map(|t| t.url).collect()
}

fn visit(url: &str, at: i64) -> VisitInput {
    VisitInput {
        url: url.to_owned(),
        title: url.to_owned(),
        transition: Transition::Link,
        space_id: None,
        visited_ms: at,
        is_private: false,
    }
}

fn download(id: &str, started_ms: i64) -> DownloadRecord {
    DownloadRecord {
        id: id.to_owned(),
        source_url: format!("https://files.example/{id}"),
        file_name: format!("{id}.zip"),
        mime_type: None,
        expected_bytes: Some(100),
        received_bytes: 40,
        state: DownloadState::Running,
        failure: None,
        started_ms,
        finished_ms: None,
    }
}

#[test]
fn several_tabs_move_to_a_space_in_one_revision_and_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    two_spaces(&store, "home", 0);
    let a = open_in(&store, "https://a.example/", Some("home"), 1);
    let b = open_in(&store, "https://b.example/", Some("home"), 2);
    let c = open_in(&store, "https://c.example/", Some("home"), 3);
    let before = store.snapshot().revision;
    let change = store
        .apply(
            TabAction::MoveTabsToSpace {
                ids: vec![c.clone(), a.clone(), "missing".to_owned()],
                space_id: Some("work".to_owned()),
            },
            4,
        )
        .unwrap();
    assert_eq!(change.revision, before + 1);
    let open = store.snapshot().open;
    let space_of = |id: &str| open.iter().find(|t| t.id == id).unwrap().space_id.clone();
    assert_eq!(space_of(&a).as_deref(), Some("work"));
    assert_eq!(space_of(&c).as_deref(), Some("work"));
    assert_eq!(space_of(&b).as_deref(), Some("home"));
    assert_eq!(
        order(&store),
        [
            "https://a.example/",
            "https://b.example/",
            "https://c.example/"
        ]
    );
    let again = store
        .apply(
            TabAction::MoveTabsToSpace {
                ids: vec![a, c],
                space_id: Some("work".to_owned()),
            },
            5,
        )
        .unwrap();
    assert_eq!(again.revision, change.revision);
    let hostile = store.apply(
        TabAction::MoveTabsToSpace {
            ids: vec![b],
            space_id: Some("work\u{7}".to_owned()),
        },
        6,
    );
    assert!(hostile.is_err());
}

#[test]
fn reordering_within_a_space_uses_positions_between_neighbours() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let a = open_in(&store, "https://a.example/", None, 1);
    open_in(&store, "https://b.example/", None, 2);
    let c = open_in(&store, "https://c.example/", None, 3);
    store
        .apply(
            TabAction::Move {
                id: c.clone(),
                before: Some(a),
            },
            4,
        )
        .unwrap();
    assert_eq!(
        order(&store),
        [
            "https://c.example/",
            "https://a.example/",
            "https://b.example/"
        ]
    );
    store
        .apply(
            TabAction::Move {
                id: c,
                before: None,
            },
            5,
        )
        .unwrap();
    assert_eq!(
        order(&store),
        [
            "https://a.example/",
            "https://b.example/",
            "https://c.example/"
        ]
    );
}

#[test]
fn closed_tabs_list_newest_first_and_reopen_last_or_any() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let a = open_in(&store, "https://a.example/", None, 1);
    let b = open_in(&store, "https://b.example/", None, 2);
    let c = open_in(&store, "https://c.example/", None, 3);
    for (id, now) in [(&a, 10), (&b, 11), (&c, 12)] {
        store
            .apply(TabAction::Close { id: id.clone() }, now)
            .unwrap();
    }
    let closed: Vec<String> = store
        .recently_closed(10)
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(closed, [c.clone(), b.clone(), a.clone()]);
    assert_eq!(store.recently_closed(1).len(), 1);

    assert!(store.fetch_archived(&b).unwrap());
    store
        .apply(
            TabAction::RestoreArchived {
                id: b,
                selecting: true,
            },
            13,
        )
        .unwrap();
    let closed: Vec<String> = store
        .recently_closed(10)
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(closed, [c.clone(), a.clone()]);

    let reopened = store.apply(TabAction::ReopenLastClosed, 14).unwrap();
    assert_eq!(reopened.reopened, [c]);
    let reopened = store.apply(TabAction::ReopenLastClosed, 15).unwrap();
    assert_eq!(reopened.reopened, [a]);
    assert!(store.recently_closed(10).is_empty());
    assert_eq!(store.snapshot().open.len(), 3);
}

#[test]
fn close_all_is_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    for (i, url) in ["https://a.example/", "https://b.example/"]
        .iter()
        .enumerate()
    {
        open_in(&store, url, None, i64::try_from(i).unwrap());
    }
    store.apply(TabAction::CloseAll, 10).unwrap();
    assert!(store.snapshot().open.is_empty());
    assert_eq!(store.recently_closed(10).len(), 2);
    let reopened = store.apply(TabAction::ReopenLastClosed, 11).unwrap();
    assert_eq!(reopened.reopened.len(), 2);
    assert_eq!(order(&store), ["https://a.example/", "https://b.example/"]);
}

#[test]
fn the_archive_pages_by_space_and_the_default_space_keeps_unassigned_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    two_spaces(&store, "home", 0);
    let mut ids = Vec::new();
    for (i, (url, space)) in [
        ("https://home.example/", Some("home")),
        ("https://loose.example/", None),
        ("https://gone.example/", Some("retired")),
        ("https://work.example/", Some("work")),
    ]
    .into_iter()
    .enumerate()
    {
        let id = open_in(&store, url, space, 1);
        ids.push(id.clone());
        store
            .apply(
                TabAction::Archive {
                    ids: vec![id],
                    undoable: false,
                },
                100 + i64::try_from(i).unwrap(),
            )
            .unwrap();
    }
    let urls = |space: Option<&str>| -> Vec<String> {
        store
            .archive_page(None, "", space, 50)
            .unwrap()
            .into_iter()
            .map(|t| t.url)
            .collect()
    };
    assert_eq!(urls(Some("work")), ["https://work.example/"]);
    assert_eq!(
        urls(Some("home")),
        [
            "https://gone.example/",
            "https://loose.example/",
            "https://home.example/"
        ]
    );
    assert_eq!(urls(None).len(), 4);
    assert!(store.archive_page(None, "", Some("a\u{0}b"), 50).is_err());
}

#[test]
fn history_groups_by_local_day_and_pages_across_days() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let offset = -5 * HOUR;
    let monday = 20_000 * DAY - offset;
    for (url, at) in [
        ("https://a.example/", monday + HOUR),
        ("https://b.example/", monday + 2 * HOUR),
        ("https://c.example/", monday + DAY + HOUR),
        ("https://d.example/", monday + DAY + 2 * HOUR),
        ("https://e.example/", monday + 2 * DAY),
    ] {
        store.record_visit(&visit(url, at)).unwrap();
    }
    assert_eq!(day_start(monday + DAY - 1, offset), monday);
    assert_eq!(day_start(monday + DAY, offset), monday + DAY);

    let first = store.history_days(None, "", 3, offset).unwrap();
    let starts: Vec<i64> = first.days.iter().map(|d| d.day_start_ms).collect();
    assert_eq!(starts, [monday + 2 * DAY, monday + DAY]);
    assert_eq!(first.days[1].visits.len(), 2);
    let next = first.next.unwrap();

    let second = store.history_days(Some(next), "", 3, offset).unwrap();
    assert_eq!(second.days.len(), 1);
    assert_eq!(second.days[0].day_start_ms, monday);
    assert_eq!(second.days[0].visits.len(), 2);
    assert!(second.next.is_none());

    let found = store.history_days(None, "c.example", 10, offset).unwrap();
    assert_eq!(found.days.len(), 1);
    assert_eq!(found.days[0].visits[0].url, "https://c.example/");
}

#[test]
fn history_changes_carry_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    let first = store
        .record_visit(&visit("https://a.example/", 10))
        .unwrap()
        .unwrap();
    let second = store
        .record_visit(&visit("https://b.example/", 20))
        .unwrap()
        .unwrap();
    store
        .amend_visit(
            first.id,
            Some("https://a.example/next".to_owned()),
            Some("Renamed".to_owned()),
        )
        .unwrap();
    assert_eq!(store.delete_visits(vec![second.id, 999_999]).unwrap(), 1);
    store.delete_history_range(0, 5).unwrap();
    store.clear_history().unwrap();

    let changes: Vec<HistoryChange> = seen
        .lock()
        .iter()
        .filter_map(|e| match e {
            StoreEvent::HistoryChanged { change } => Some(change.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        changes[0],
        HistoryChange::Added {
            visit: first.clone()
        }
    );
    assert_eq!(
        changes[1],
        HistoryChange::Added {
            visit: second.clone()
        }
    );
    match &changes[2] {
        HistoryChange::Amended {
            visit,
            previous_url,
        } => {
            assert_eq!(visit.id, first.id);
            assert_eq!(visit.title, "Renamed");
            assert_eq!(visit.url, "https://a.example/next");
            assert_eq!(previous_url, "https://a.example/");
        }
        other => panic!("expected an amendment, got {other:?}"),
    }
    assert_eq!(
        changes[3],
        HistoryChange::RemovedVisits {
            ids: vec![second.id]
        }
    );
    assert_eq!(
        changes[4],
        HistoryChange::RemovedRange {
            from_ms: 0,
            to_ms: 5
        }
    );
    assert_eq!(changes[5], HistoryChange::Reset);
    assert!(store.history_page(None, "", 10).unwrap().is_empty());
    assert!(store.delete_visits(vec![0; 10_001]).is_err());
}

#[test]
fn downloads_page_newest_first_and_report_each_change() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    for (i, id) in ["d1", "d2", "d3"].iter().enumerate() {
        store
            .put_download(&download(id, 100 + i64::try_from(i).unwrap()))
            .unwrap();
    }
    store.put_download(&download("d0", 102)).unwrap();
    let first = store.downloads_page(None, 2).unwrap();
    let ids: Vec<&str> = first.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["d3", "d0"]);
    let last = first.last().unwrap();
    let cursor = DownloadCursor {
        started_ms: last.started_ms,
        id: last.id.clone(),
    };
    let rest = store.downloads_page(Some(&cursor), 10).unwrap();
    let ids: Vec<&str> = rest.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["d2", "d1"]);

    store.remove_downloads(vec!["d1".to_owned()]).unwrap();
    let changes: Vec<DownloadsChange> = seen
        .lock()
        .iter()
        .filter_map(|e| match e {
            StoreEvent::DownloadsChanged { change } => Some(change.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(changes.len(), 5);
    assert!(
        matches!(&changes[0], DownloadsChange::Put { record } if record.id == "d1" && record.received_bytes == 40)
    );
    assert_eq!(
        changes[4],
        DownloadsChange::Removed {
            ids: vec!["d1".to_owned()]
        }
    );
}

const SECRET: &str = "https://me:pass@files.example:8443/private/a.zip?token=1#part";
const SITE: &str = "https://files.example:8443";

fn put_as(store: &Store, id: &str, started_ms: i64, state: DownloadState, source_url: &str) {
    let record = DownloadRecord {
        source_url: source_url.to_owned(),
        state,
        ..download(id, started_ms)
    };
    store.put_download(&record).unwrap();
}

fn addresses(store: &Store) -> Vec<String> {
    let mut records = store.downloads(100).unwrap();
    records.reverse();
    records
        .into_iter()
        .map(|record| record.source_url)
        .collect()
}

fn download_resets(seen: &Mutex<Vec<StoreEvent>>) -> usize {
    let reset = StoreEvent::DownloadsChanged {
        change: DownloadsChange::Reset,
    };
    seen.lock().iter().filter(|event| **event == reset).count()
}

#[test]
fn clearing_all_history_blanks_every_download_address_and_keeps_the_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    put_as(&store, "d1", 1, DownloadState::Finished, SECRET);
    put_as(&store, "d2", 2, DownloadState::Failed, SECRET);
    store.clear_history().unwrap();
    assert_eq!(addresses(&store), ["", ""]);
    assert_eq!(download_resets(&seen), 1);
}

#[test]
fn clearing_a_range_blanks_only_the_downloads_started_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    for (id, started_ms) in [("d1", 9), ("d2", 10), ("d3", 19), ("d4", 20)] {
        put_as(&store, id, started_ms, DownloadState::Failed, SECRET);
    }
    store.delete_history_range(10, 20).unwrap();
    assert_eq!(addresses(&store), [SECRET, "", "", SECRET]);
    assert_eq!(download_resets(&seen), 1);
}

#[test]
fn a_download_that_ends_after_a_clear_does_not_bring_its_address_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    put_as(&store, "d1", 1, DownloadState::Running, SECRET);
    put_as(&store, "d2", 2, DownloadState::Running, SECRET);
    store.clear_history().unwrap();
    put_as(&store, "d1", 1, DownloadState::Finished, SECRET);
    put_as(&store, "d2", 2, DownloadState::Failed, SECRET);
    assert_eq!(addresses(&store), ["", ""]);
}

#[test]
fn removed_running_downloads_stay_off_the_list_after_progress_and_completion() {
    use DownloadState::{Cancelled, Failed, Finished, Running};

    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    for end in [Finished, Failed, Cancelled] {
        for clear_first in [true, false] {
            for progress in 0..=2 {
                let id = format!("active-{}-{clear_first}-{progress}", end.key());
                put_as(&store, &id, 10, Running, SECRET);
                if clear_first {
                    store.clear_history().unwrap();
                }
                assert_eq!(store.remove_downloads(vec![id.clone()]).unwrap(), 1);
                if !clear_first {
                    store.delete_history_range(10, 11).unwrap();
                }
                seen.lock().clear();
                for _ in 0..progress {
                    put_as(&store, &id, 10, Running, SECRET);
                }
                let update = DownloadRecord {
                    state: end,
                    source_url: SECRET.to_owned(),
                    ..download(&id, 10)
                };
                let result = store.put_download(&update).unwrap();
                assert!(result.source_url.is_empty(), "{id}");
                assert!(store.downloads(10).unwrap().is_empty(), "{id}");
                assert!(seen.lock().is_empty(), "{id}");
            }
        }
    }
    put_as(&store, "retry", 11, DownloadState::Failed, SECRET);
    assert_eq!(addresses(&store), [SECRET]);
}

#[test]
fn a_finished_download_keeps_only_its_site_and_a_failed_one_can_still_retry() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let blob = "blob:https://files.example/0f8f";
    put_as(&store, "d1", 1, DownloadState::Running, SECRET);
    put_as(&store, "d1", 1, DownloadState::Finished, SECRET);
    put_as(&store, "d2", 2, DownloadState::Finished, blob);
    put_as(&store, "d3", 3, DownloadState::Failed, SECRET);
    assert_eq!(addresses(&store), [SITE, "", SECRET]);
}

#[test]
fn opening_a_store_shortens_the_finished_addresses_an_older_build_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    put_as(&store, "d1", 1, DownloadState::Finished, SECRET);
    put_as(&store, "d2", 2, DownloadState::Failed, SECRET);
    store.close().unwrap();
    drop(store);
    let side = rusqlite::Connection::open(dir.path().join(mobile_store::DATABASE_FILE)).unwrap();
    side.execute("UPDATE downloads SET source_url = ?1", [SECRET])
        .unwrap();
    drop(side);
    let (reopened, _) = watched_store(dir.path());
    assert_eq!(addresses(&reopened), [SITE, SECRET]);
}

#[test]
fn a_visit_cursor_is_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let only = store
        .record_visit(&visit("https://a.example/", 10))
        .unwrap()
        .unwrap();
    let after = store
        .history_days(
            Some(VisitCursor {
                visited_ms: only.visited_ms,
                id: only.id,
            }),
            "",
            10,
            0,
        )
        .unwrap();
    assert!(after.days.is_empty());
}

#[test]
fn legacy_removals_keep_later_visits_across_reopen_even_if_nothing_matched() {
    let page = "https://later.example/";
    let receipt = "a".repeat(64);
    for count in [0_u64, 1] {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = watched_store(dir.path());
        if count == 1 {
            store.record_visit(&visit(page, 10)).unwrap();
        }
        let apply = |s: &Store| s.apply_legacy_removal(vec![page.into()], None, false, &receipt);
        assert_eq!(apply(&store).unwrap(), count);
        store.record_visit(&visit(page, 20)).unwrap();
        store.close().unwrap();
        drop(store);
        let (reopened, seen) = watched_store(dir.path());
        assert_eq!(apply(&reopened).unwrap(), 0);
        assert!(seen.lock().is_empty());
        assert_eq!(reopened.history_page(None, "", 10).unwrap().len(), 1);
        reopened.close().unwrap();
    }
}

#[test]
fn legacy_removals_are_scoped_and_roll_back_with_their_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    let page = "https://gone.example/";
    for space in [None, Some("home"), Some("work")] {
        let mut input = visit(page, 10);
        input.space_id = space.map(str::to_owned);
        store.record_visit(&input).unwrap();
    }
    seen.lock().clear();
    let apply = |include, receipt: &str| {
        store.apply_legacy_removal(vec![page.into()], Some("home".into()), include, receipt)
    };
    assert!(apply(true, "bad").is_err());
    let receipt = "a".repeat(64);
    let side = rusqlite::Connection::open(dir.path().join(mobile_store::DATABASE_FILE)).unwrap();
    side.execute_batch(
        "CREATE TRIGGER refuse_receipt BEFORE INSERT ON meta
         WHEN NEW.key GLOB 'legacy.expo.removal.*'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    assert!(apply(true, &receipt).is_err());
    assert!(seen.lock().is_empty());
    assert_eq!(store.history_page(None, "", 10).unwrap().len(), 3);
    side.execute_batch("DROP TRIGGER refuse_receipt;").unwrap();
    assert_eq!(apply(false, &receipt).unwrap(), 1);
    assert_eq!(apply(true, &"b".repeat(64)).unwrap(), 1);
    let remaining = store.history_page(None, "", 10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].space_id.as_deref(), Some("work"));
    assert_eq!(
        store.delete_history_urls(vec![page.into()], None).unwrap(),
        1
    );
}

#[test]
fn deleting_a_site_takes_every_page_the_row_calls_by_that_name() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    let of_site = [
        "https://news.example/",
        "https://news.example/a?b=c#d",
        "https://www.news.example/a",
        "http://news.example/a",
        "https://news.example:8443/a",
        "https://NEWS.example/upper",
        "https://me:secret@news.example/signed-in",
        "https://news.example./dot",
        "https://www.www.news.example/twice",
        r"https://news.example\@evil.example/backslash",
    ];
    let others = [
        "https://mail.news.example/",
        "https://news.example.evil.example/",
        "https://badnews.example/",
        "https://news.example@evil.example/",
        r"https://evil.example\@news.example/",
        "https://evil.example/news.example/",
        "https://evil.example/?u=https://news.example/",
        "https://news%example/",
        "https://news.example ",
        "https://news_example/",
    ];
    for start in of_site {
        for (at, url) in (1..).zip(of_site.iter().chain(&others)) {
            for space in [None, Some("work")] {
                let mut input = visit(url, at);
                input.space_id = space.map(str::to_owned);
                store.record_visit(&input).unwrap().unwrap();
            }
        }
        seen.lock().clear();
        let removed = store.delete_history_site(start.to_owned()).unwrap();
        assert_eq!(removed, 2 * of_site.len() as u64, "from {start}");
        let left = store.history_page(None, "", 100).unwrap();
        assert_eq!(left.len(), 2 * others.len(), "from {start}");
        assert!(left.iter().all(|visit| others.contains(&&*visit.url)));
        let gone = store.take_gone_pages().unwrap();
        for space in [None, Some("work")] {
            assert!(of_site.iter().all(|url| gone.covers(url, space)));
            assert!(!others.iter().any(|url| gone.covers(url, space)));
        }
        let events = std::mem::take(&mut *seen.lock());
        let [
            StoreEvent::HistoryChanged {
                change: HistoryChange::RemovedUrls { urls },
            },
        ] = events.as_slice()
        else {
            panic!("from {start}: {events:?}");
        };
        let mut told: Vec<&str> = urls.iter().map(String::as_str).collect();
        let mut expected = of_site.to_vec();
        told.sort_unstable();
        expected.sort_unstable();
        assert_eq!(told, expected);
        store.clear_history().unwrap();
        store.take_gone_pages().unwrap();
    }
}

#[test]
fn a_site_with_more_pages_than_an_event_lists_goes_in_one_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let (store, seen) = watched_store(dir.path());
    for page in 0..1001 {
        let url = format!("https://news.example/{page}");
        store.record_visit(&visit(&url, page)).unwrap().unwrap();
    }
    store
        .record_visit(&visit("https://other.example/", 1))
        .unwrap();
    seen.lock().clear();
    let removed = store.delete_history_site("https://news.example/0".to_owned());
    assert_eq!(removed.unwrap(), 1001);
    let change = HistoryChange::Reset;
    assert_eq!(*seen.lock(), [StoreEvent::HistoryChanged { change }]);
    assert_eq!(store.history_page(None, "", 10).unwrap().len(), 1);
}

#[test]
fn only_rows_the_phone_still_shows_list_an_icon() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let with_icon = |url: &str, is_private: bool| {
        let request = OpenRequest {
            is_private,
            ..OpenRequest::new(url, TabOrigin::Typed)
        };
        let id = store
            .apply(TabAction::Open { request }, 1)
            .unwrap()
            .opened
            .unwrap()
            .id;
        let patch = TabPatch {
            favicon_url: Some(format!("{url}icon.png")),
            ..TabPatch::default()
        };
        let update = TabAction::Update {
            id: id.clone(),
            patch,
        };
        store.apply(update, 1).unwrap();
        id
    };
    with_icon("https://open.example:8443/", false);
    with_icon("https://private.example/", true);
    let closed = with_icon("https://closed.example/", false);
    store.apply(TabAction::Close { id: closed }, 2).unwrap();
    let bookmark = Bookmark {
        id: "kept".to_owned(),
        parent_id: None,
        space_id: None,
        kind: BookmarkKind::Bookmark,
        title: String::new(),
        url: Some("http://bookmarked.example?from=here".to_owned()),
        position: 0.0,
        updated_ms: 1,
    };
    store.replace_bookmarks(None, vec![bookmark]).unwrap();
    store
        .add_to_reading_list("https://reading.example/later", "", 1)
        .unwrap();
    for page in ["https://visited.example/a", "https://visited.example/b"] {
        store.record_visit(&visit(page, 1)).unwrap();
    }
    let gone = store
        .record_visit(&visit("https://gone.example/secret", 1))
        .unwrap()
        .unwrap();
    let shown = || {
        let mut shown = Vec::new();
        store
            .for_each_shown_page(|url, icon| shown.push((url.to_owned(), icon.is_some())))
            .unwrap();
        shown.sort();
        shown
    };
    let gone_row = ("https://gone.example/secret".to_owned(), false);
    assert!(shown().contains(&gone_row));

    store.delete_visits(vec![gone.id]).unwrap();
    let rows = [
        ("http://bookmarked.example?from=here", false),
        ("https://closed.example/", true),
        ("https://open.example:8443/", true),
        ("https://reading.example/later", false),
        ("https://visited.example/a", false),
        ("https://visited.example/b", false),
    ];
    assert_eq!(shown(), rows.map(|(url, icon)| (url.to_owned(), icon)));
}

#[test]
fn a_deleted_space_waits_for_queued_writes_before_saving_its_receipt() {
    use mobile_store::{StoreError, history};
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    let ready = Arc::new(AtomicBool::new(false));
    let can_write = Arc::clone(&ready);
    let work = VisitInput {
        space_id: Some("work".to_owned()),
        ..visit("https://work.example/", 1)
    };
    let queued = history::build_visit(1, &work).unwrap();
    let writer = store.database().writer();
    writer
        .enqueue(move |tx| {
            if !can_write.load(Ordering::Acquire) {
                return Err(StoreError::Busy);
            }
            history::insert_visit(tx, &queued)
        })
        .unwrap();
    let id = open_in(&store, "https://work.example/", Some("work"), 2);
    let clear = || store.clear_deleted_space("work", None, "first", Some("home"), 3);
    assert_eq!(clear(), Err(StoreError::Busy));
    assert_eq!(store.snapshot().open[0].id, id);
    ready.store(true, Ordering::Release);
    clear().unwrap();
    store.close().unwrap();
    let (store, _) = watched_store(dir.path());
    assert_eq!(store.history_page(None, "", 10).unwrap(), Vec::new());
    assert_eq!(store.snapshot().open, Vec::new());
    assert!(store.fetch_archived(&id).unwrap());
}

#[test]
fn a_deleted_space_invalidates_a_previous_archive_of_the_same_tab() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    two_spaces(&store, "work", 0);
    let id = open_in(&store, "https://old.example/", Some("work"), 1);
    store.apply(TabAction::Close { id: id.clone() }, 2).unwrap();
    assert!(store.fetch_archived(&id).unwrap());
    store.apply(TabAction::ReopenLastClosed, 3).unwrap();
    let patch = TabPatch {
        url: Some("https://new.example/".to_owned()),
        ..TabPatch::default()
    };
    store
        .apply(
            TabAction::Update {
                id: id.clone(),
                patch,
            },
            4,
        )
        .unwrap();
    store
        .clear_deleted_space("work", None, "first", Some("home"), 5)
        .unwrap();
    let restore = || TabAction::RestoreArchived {
        id: id.clone(),
        selecting: true,
    };
    assert_eq!(
        store.apply(restore(), 6).unwrap().reopened,
        Vec::<String>::new()
    );
    assert!(store.fetch_archived(&id).unwrap());
    store.apply(restore(), 7).unwrap();
    assert_eq!(store.snapshot().open[0].url, "https://new.example/");
}

#[test]
fn a_deleted_space_loses_its_history_once_and_its_tabs_wait_in_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = watched_store(dir.path());
    two_spaces(&store, "work", 0);
    let home = open_in(&store, "https://home.example/", Some("home"), 1);
    let loose = open_in(&store, "https://loose.example/", None, 2);
    let closed = open_in(&store, "https://closed.example/", Some("work"), 3);
    store.apply(TabAction::Close { id: closed }, 4).unwrap();
    let work = open_in(&store, "https://work.example/", Some("work"), 5);
    for (space, at) in [(None, 1), (Some("home"), 2), (Some("work"), 3)] {
        let space_id = space.map(str::to_owned);
        store
            .record_visit(&VisitInput {
                space_id,
                ..visit("https://seen.example/", at)
            })
            .unwrap();
    }
    let clear = |store: &Store, before: Option<&str>, receipt: &str| {
        store
            .clear_deleted_space("work", before, receipt, Some("home"), 10)
            .unwrap();
    };
    let spaces_visited = |store: &Store| -> Vec<Option<String>> {
        let page = store.history_page(None, "", 10).unwrap();
        page.into_iter().map(|visit| visit.space_id).collect()
    };
    let archived = |store: &Store| -> Vec<String> {
        let page = store.archive_page(None, "", None, 10).unwrap();
        page.into_iter().map(|tab| tab.url).collect()
    };

    clear(&store, None, "first");
    let shown = store.snapshot();
    let open: Vec<&String> = shown.open.iter().map(|tab| &tab.id).collect();
    assert_eq!(open, [&home, &loose]);
    assert_eq!(shown.spaces.current.as_deref(), Some("home"));
    assert_eq!(shown.spaces.known, ["home"]);
    assert_eq!(shown.selected_id.as_ref(), Some(&loose));
    assert_eq!(spaces_visited(&store), [Some("home".to_owned()), None]);
    let gone = store.take_gone_pages().unwrap();
    assert!(gone.covers("https://seen.example/", Some("work")));
    assert!(!gone.covers("https://seen.example/", Some("home")));
    assert_eq!(
        archived(&store),
        ["https://work.example/", "https://closed.example/"]
    );

    assert!(store.fetch_archived(&work).unwrap());
    let restore = TabAction::RestoreArchived {
        id: work.clone(),
        selecting: true,
    };
    let restored = store.apply(restore, 11).unwrap().reopened;
    assert_eq!(restored, std::slice::from_ref(&work));
    let later = VisitInput {
        space_id: Some("work".to_owned()),
        ..visit("https://later.example/", 12)
    };
    store.record_visit(&later).unwrap();
    store.close().unwrap();
    let (store, _) = watched_store(dir.path());
    clear(&store, None, "first");
    assert!(store.snapshot().open.iter().any(|tab| tab.id == work));
    assert_eq!(spaces_visited(&store).len(), 3);
    clear(&store, Some("first"), "second");
    assert!(!store.snapshot().open.iter().any(|tab| tab.id == work));
    assert_eq!(spaces_visited(&store).len(), 2);
}

#[test]
fn a_page_committed_just_before_its_space_is_cleared_leaves_no_visit() {
    let dir = tempfile::tempdir().unwrap();
    let clears = Arc::new(Mutex::new(Weak::<Store>::new()));
    let next = Arc::clone(&clears);
    let listener = Arc::new(move |event| {
        if !matches!(event, StoreEvent::TabsChanged { .. }) {
            return;
        }
        let store = std::mem::take(&mut *next.lock()).upgrade();
        if let Some(store) = store {
            store
                .clear_deleted_space("work", None, "first", Some("home"), 3)
                .unwrap();
        }
    });
    let store = Arc::new(Store::open(dir.path(), false, listener).unwrap());
    let tab_id = open_in(&store, "https://work.example/", Some("work"), 1);
    *clears.lock() = Arc::downgrade(&store);
    store
        .commit_navigation(NavigationCommit {
            tab_id,
            navigation_id: 1,
            url: "https://work.example/next".to_owned(),
            title: String::new(),
            favicon_url: None,
            transition: Transition::Link,
            can_go_back: true,
            can_go_forward: false,
            committed_ms: 2,
        })
        .unwrap();
    assert_eq!(store.snapshot().open, Vec::new());
    assert_eq!(store.history_page(None, "", 10).unwrap(), Vec::new());
}

#[test]
fn a_tab_read_after_switching_spaces_stays_open_and_current_after_a_relaunch() {
    for incognito in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = watched_store(dir.path());
        two_spaces(&store, "home", 0);
        let work = open_in(&store, "https://work.example/", Some("work"), 9 * HOUR);
        open_in(&store, "https://home.example/", Some("home"), 10 * HOUR);
        if incognito {
            let request = OpenRequest {
                is_private: true,
                ..OpenRequest::new("https://incognito.example/", TabOrigin::Typed)
            };
            store
                .apply(TabAction::Open { request }, 10 * HOUR + HOUR / 2)
                .unwrap();
        }
        two_spaces(&store, "work", 11 * HOUR);
        if incognito {
            store.apply(TabAction::CloseAllPrivate, 11 * HOUR).unwrap();
        }
        assert_eq!(store.snapshot().selected_id, Some(work.clone()));
        drop(store);

        let (relaunched, _) = watched_store(dir.path());
        let selected = relaunched.snapshot().selected_id;
        let archive = TabAction::RunAutoArchive {
            interval: AutoArchiveInterval::OneHour,
            in_use: Vec::new(),
        };
        relaunched.apply(archive, 11 * HOUR + HOUR / 12).unwrap();
        let still_open = relaunched.snapshot().open.iter().any(|tab| tab.id == work);
        assert_eq!(
            (selected, still_open),
            (Some(work), true),
            "incognito: {incognito}"
        );
    }
}
