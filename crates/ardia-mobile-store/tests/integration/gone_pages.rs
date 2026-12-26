use std::sync::Arc;

use ardia_mobile_store::history::{HISTORY_RETENTION_MS, Transition, VisitInput};
use ardia_mobile_store::navigation::NavigationCommit;
use ardia_mobile_store::{OpenRequest, Store, TabAction, TabOrigin};

const PAGE: &str = "https://a.example/";

fn visited(store: &Store, url: &str, space: Option<&str>, visited_ms: i64) -> i64 {
    let visit = VisitInput {
        url: url.to_owned(),
        title: String::new(),
        transition: Transition::Link,
        space_id: space.map(str::to_owned),
        visited_ms,
        is_private: false,
    };
    store.record_visit(&visit).unwrap().unwrap().id
}

fn covers(store: &Store) -> bool {
    store.take_gone_pages().unwrap().covers(PAGE, None)
}

#[test]
fn every_deletion_says_which_pages_are_gone_and_says_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    let urls = || vec![PAGE.to_owned()];
    let deletions: [(&str, &dyn Fn(i64)); 7] = [
        ("one visit", &|id| {
            store.delete_visits(vec![id]).unwrap();
        }),
        ("an address", &|_| {
            store.delete_history_urls(urls(), None).unwrap();
        }),
        ("a site, from another of its pages", &|_| {
            let page = format!("{PAGE}other");
            store.delete_history_site(page).unwrap();
        }),
        ("another computer", &|_| {
            let space = Some(Some("work".to_owned()));
            store.delete_history_urls(urls(), space).unwrap();
            store.delete_history_urls(urls(), Some(None)).unwrap();
        }),
        ("another computer, from the old app", &|_| {
            let receipt = "a".repeat(64);
            let space = Some("work".to_owned());
            store
                .apply_legacy_removal(urls(), space, true, &receipt)
                .unwrap();
        }),
        ("a time range", &|_| {
            store.delete_history_range(0, 100).unwrap();
        }),
        ("everything", &|_| {
            store.clear_history().unwrap();
        }),
    ];
    for (what, delete) in deletions {
        let id = visited(&store, PAGE, None, 5);
        assert!(!covers(&store), "before {what}");
        delete(id);
        assert!(covers(&store), "after {what}");
        assert!(
            store.take_gone_pages().unwrap().is_empty(),
            "{what}, asked again"
        );
    }
}

#[test]
fn the_daily_clean_up_and_a_repeated_removal_take_no_page() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    visited(&store, PAGE, None, 1);
    assert_eq!(store.prune_history(HISTORY_RETENTION_MS + 2).unwrap(), 1);
    assert!(store.take_gone_pages().unwrap().is_empty());

    let receipt = "b".repeat(64);
    let remove = || store.apply_legacy_removal(vec![PAGE.to_owned()], None, false, &receipt);
    remove().unwrap();
    assert!(covers(&store));
    visited(&store, PAGE, None, 2);
    assert_eq!(remove().unwrap(), 0);
    assert!(store.take_gone_pages().unwrap().is_empty());
}

#[test]
fn a_page_deleted_in_one_space_stays_in_the_space_that_still_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    let here = visited(&store, PAGE, Some("home"), 1);
    visited(&store, PAGE, Some("work"), 2);
    store.delete_visits(vec![here]).unwrap();
    let gone = store.take_gone_pages().unwrap();
    assert!(gone.covers(PAGE, Some("home")));
    assert!(!gone.covers(PAGE, Some("work")));

    let here = visited(&store, PAGE, Some("home"), 3);
    store.delete_visits(vec![here]).unwrap();
    visited(&store, PAGE, Some("home"), 4);
    assert!(store.take_gone_pages().unwrap().is_empty());
}

#[test]
fn a_page_visited_again_before_the_app_asks_is_not_gone() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    for (at, everything) in [(1, false), (3, true)] {
        let id = visited(&store, PAGE, None, at);
        let other = visited(&store, "https://b.example/", None, at);
        if everything {
            store.clear_history().unwrap();
        } else {
            store.delete_visits(vec![id, other]).unwrap();
        }
        let moved = visited(&store, "https://c.example/", None, at + 1);
        store
            .amend_visit(moved, Some(PAGE.to_owned()), None)
            .unwrap();
        let gone = store.take_gone_pages().unwrap();
        assert!(!gone.covers(PAGE, None), "everything: {everything}");
        assert!(gone.covers("https://b.example/", None));
    }
}

fn shown(store: &Store, tab: &str, navigation_id: u64, url: &str, title: &str) {
    let commit = NavigationCommit {
        tab_id: tab.to_owned(),
        navigation_id,
        url: url.to_owned(),
        title: title.to_owned(),
        favicon_url: None,
        transition: Transition::Link,
        can_go_back: false,
        can_go_forward: false,
        committed_ms: 10,
    };
    store.commit_navigation(commit).unwrap();
}

fn tab_in(store: &Store) -> String {
    let request = OpenRequest::new("https://start.example/", TabOrigin::Typed);
    let opened = store.apply(TabAction::Open { request }, 1).unwrap();
    opened.opened.unwrap().id
}

#[test]
fn a_new_title_for_a_deleted_page_does_not_bring_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    let tab = tab_in(&store);
    for (navigation_id, everything) in [(1, false), (2, true)] {
        shown(&store, &tab, navigation_id, PAGE, "First");
        if everything {
            store.clear_history().unwrap();
        } else {
            store
                .delete_history_urls(vec![PAGE.to_owned()], None)
                .unwrap();
        }
        shown(&store, &tab, navigation_id, PAGE, "Second");
        assert!(store.history_page(None, "", 10).unwrap().is_empty());
        assert!(covers(&store), "everything: {everything}");
    }
}

#[test]
fn the_answer_fits_the_history_however_visits_and_deletions_cross() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), false, Arc::new(|_| ())).unwrap();
    let tab = tab_in(&store);
    let (mut kept, mut gone) = (0, 0);
    for round in 0..400 {
        visited(&store, PAGE, None, 5);
        shown(&store, &tab, 2 * round + 1, "https://b.example/", "");
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                start.wait();
                match round % 3 {
                    0 => store.clear_history().map(|_| ()),
                    1 => store.delete_history_range(0, 100).map(|_| ()),
                    _ => store
                        .delete_history_urls(vec![PAGE.to_owned()], None)
                        .map(|_| ()),
                }
                .unwrap();
            });
            start.wait();
            shown(&store, &tab, 2 * round + 2, PAGE, "");
        });
        let is_gone = covers(&store);
        let left = store.history_page(None, "", 1000).unwrap();
        let is_left = left.iter().any(|visit| visit.url == PAGE);
        assert_eq!(is_gone, !is_left, "round {round}");
        *(if is_left { &mut kept } else { &mut gone }) += 1;
    }
    println!("CROSSED: the visit stayed {kept} times, was deleted {gone} times");
}
