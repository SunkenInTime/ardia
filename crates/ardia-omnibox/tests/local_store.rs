use ardia_omnibox::local_store::{
    Browsing, DATABASE_FILE, LocalPage, LocalStore, LocalStoreError, MOST_BOOKMARKS, MOST_PAGES,
    StorablePage,
};
use proptest::prelude::*;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const DAY: i64 = 86_400_000;
const NOW: i64 = 1_798_000_000_000;

fn page(url: &str, title: &str, visits: u32, typed: u32, days_ago: i64) -> LocalPage {
    LocalPage {
        url: url.to_owned(),
        title: title.to_owned(),
        visit_count: visits,
        typed_count: typed,
        last_visit_ms: NOW - days_ago * DAY,
        ..LocalPage::default()
    }
}

fn storable(pages: &[LocalPage]) -> Vec<StorablePage> {
    pages
        .iter()
        .map(|page| StorablePage::new(Browsing::Regular, page).expect("a storable page"))
        .collect()
}

fn record(store: &LocalStore, pages: &[LocalPage]) {
    store
        .record_history(store.sync_ticket(), &storable(pages))
        .expect("history is recorded");
}

fn opened(folder: &Path) -> LocalStore {
    LocalStore::open(folder).expect("the cache opens")
}

fn with(pages: &[LocalPage]) -> (TempDir, LocalStore) {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let store = opened(folder.path());
    record(&store, pages);
    (folder, store)
}

fn found(store: &LocalStore, typed: &str) -> Vec<String> {
    let pages = store.query_instant(typed, NOW, usize::MAX);
    pages.into_iter().map(|page| page.url).collect()
}

fn everything(store: &LocalStore) -> BTreeMap<String, LocalPage> {
    let pages = store.query_instant("", NOW, usize::MAX);
    pages.into_iter().map(|p| (p.url.clone(), p)).collect()
}

fn on_disk(folder: &Path, text: &str) -> bool {
    fs::read_dir(folder)
        .expect("the folder lists")
        .map(|entry| fs::read(entry.expect("an entry").path()).expect("a readable file"))
        .any(|bytes| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
}

#[test]
fn a_new_launch_answers_from_the_last_one_with_no_engine() {
    let mut mail = page("https://Mail.Example.com", "Inbox", 9, 4, 0);
    mail.favicon_url = Some("https://mail.example.com/icon.png".to_owned());
    let (folder, store) = with(&[mail.clone(), page("https://b.example/", "Other", 1, 0, 3)]);
    drop(store);
    let store = opened(folder.path());
    mail.url = "https://mail.example.com/".to_owned();
    assert_eq!(store.query_instant("mai", NOW, 5), [mail]);
}

#[test]
fn addresses_and_titles_match_by_prefix_word_and_substring() {
    let (_folder, store) = with(&[
        page("https://github.com/", "Code", 2, 0, 0),
        page("https://github.com/atlas/docs", "Atlas handbook", 2, 0, 0),
        page("https://news.example/story", "Tigers win", 2, 0, 0),
    ]);
    let (root, docs) = ("https://github.com/", "https://github.com/atlas/docs");
    for typed in [
        "git",
        "github.com",
        "github.com/",
        "https://www.github.com/",
        "GITHUB",
    ] {
        assert!(found(&store, typed).contains(&root.to_owned()), "{typed}");
    }
    for typed in [
        "atlas",
        "handbook",
        "docs",
        "github atlas",
        "github.com/atl",
    ] {
        assert_eq!(found(&store, typed), [docs], "{typed}");
    }
    assert_eq!(found(&store, "iger"), ["https://news.example/story"]);
    assert!(found(&store, "zebra").is_empty());
}

#[test]
fn typed_addresses_lead_and_more_typing_never_ranks_lower() {
    let (_folder, store) = with(&[
        page("https://docs-a.example/", "", 10, 0, 1),
        page("https://docs-b.example/", "", 5, 3, 1),
    ]);
    assert_eq!(found(&store, "docs")[0], "https://docs-b.example/");
    for typed in 0..12 {
        let (_folder, store) = with(&[
            page("https://docs-a.example/", "", 12, typed, 1),
            page("https://docs-b.example/", "", 12, typed + 1, 1),
        ]);
        assert_eq!(
            found(&store, "docs")[0],
            "https://docs-b.example/",
            "{typed}"
        );
    }
}

#[test]
fn recent_and_bookmarked_pages_lead_equal_ones() {
    let first = page("https://docs-a.example/", "", 4, 1, 200);
    let second = page("https://docs-b.example/", "", 4, 1, 1);
    let (_folder, store) = with(&[first.clone(), second.clone()]);
    assert_eq!(found(&store, "docs")[0], second.url);

    let first = page(&first.url, "", 4, 1, 1);
    let (_folder, store) = with(&[first.clone(), second.clone()]);
    assert_eq!(found(&store, "docs")[0], first.url);
    store
        .replace_bookmarks(&storable(std::slice::from_ref(&second)))
        .expect("bookmarks");
    assert_eq!(found(&store, "docs")[0], second.url);
}

#[test]
fn a_full_cache_answers_the_same_whatever_order_it_was_filled_in() {
    let mut pages: Vec<_> = (0..MOST_PAGES)
        .map(|n| {
            let url = format!("https://site{}.example/docs/{n}", n % 700);
            let used = u32::try_from(n % 13).expect("small") + 1;
            page(&url, &format!("Note {n}"), used, used % 3, (n % 90) as i64)
        })
        .collect();
    let (_folder, forward) = with(&pages);
    pages.reverse();
    let (_folder, backward) = with(&pages);
    for typed in ["s", "site6", "note 99", "docs/4", "example"] {
        let first = forward.query_instant(typed, NOW, 8);
        assert_eq!(first.len(), 8, "{typed}");
        assert_eq!(first, backward.query_instant(typed, NOW, 8), "{typed}");
        let all = forward.query_instant(typed, NOW, usize::MAX);
        assert_eq!(first, all[..8], "{typed}");
    }
}

#[test]
#[ignore = "@mantrakp04 until 2027-03-31: opt-in timing benchmark #17741, cargo test --release -p ardia-omnibox --test local_store -- --ignored --nocapture"]
fn a_full_cache_answers_in_under_a_millisecond() {
    let pages: Vec<_> = (0..MOST_PAGES)
        .map(|n| {
            let url = format!("https://site{}.example/docs/section/{n}?view=list", n % 700);
            page(
                &url,
                &format!("Meeting notes for project {n}"),
                3,
                1,
                (n % 90) as i64,
            )
        })
        .collect();
    let (folder, store) = with(&pages);
    drop(store);
    let start = std::time::Instant::now();
    let store = opened(folder.path());
    println!("open with {MOST_PAGES} pages: {:?}", start.elapsed());
    for typed in ["s", "e", "site42", "meeting", "project 77", "zebra", ""] {
        let mut times: Vec<_> = (0..500)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(store.query_instant(typed, NOW, 8));
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!("{typed:?}: p50 {:?}, p99 {:?}", times[250], times[495]);
        assert!(times[250].as_micros() < 1000, "{typed:?}: {:?}", times[250]);
    }
}

#[test]
fn a_deleted_page_is_gone_from_memory_disk_and_the_next_launch() {
    type Delete = fn(&LocalStore) -> Result<(), LocalStoreError>;
    let deletes: [(&str, Delete); 4] = [
        ("url", |s| s.delete_url("https://WWW.secret.example/plan")),
        ("host", |s| s.delete_host("secret.example")),
        ("since", |s| s.delete_since(NOW - DAY)),
        ("all", |s| s.clear_all()),
    ];
    for (name, delete) in deletes {
        let (folder, store) = with(&[
            page("https://www.secret.example/plan", "Hushed", 3, 1, 0),
            page("https://kept.example/", "Kept", 3, 1, 9),
        ]);
        assert!(on_disk(folder.path(), "secret.example/plan"), "{name}");
        delete(&store).expect(name);
        assert!(found(&store, "secret").is_empty(), "{name}");
        for left in ["secret.example", "Hushed"] {
            assert!(!on_disk(folder.path(), left), "{name} left {left}");
        }
        assert_eq!(found(&store, "kept").is_empty(), name == "all", "{name}");
        drop(store);
        assert!(found(&opened(folder.path()), "secret").is_empty(), "{name}");
    }
}

#[test]
fn a_bookmark_outlives_its_history_and_keeps_nothing_from_it() {
    let mut visited = page("https://a.example/", "Private page title", 7, 2, 0);
    visited.favicon_url = Some("https://a.example/visited.png".to_owned());
    let (folder, store) = with(&[visited.clone()]);
    let mark = page("https://a.example/", "My mark", 0, 0, 0);
    store
        .replace_bookmarks(&storable(&[mark]))
        .expect("bookmarks");
    record(&store, &[visited]);
    store.delete_host("a.example").expect("deleted");
    let left = LocalPage {
        url: "https://a.example/".to_owned(),
        title: "My mark".to_owned(),
        is_bookmark: true,
        ..LocalPage::default()
    };
    assert_eq!(store.query_instant("", NOW, 9), [left]);
    assert!(!on_disk(folder.path(), "Private page title"));
    assert!(!on_disk(folder.path(), "visited.png"));
    store.replace_bookmarks(&[]).expect("no bookmarks");
    assert!(everything(&store).is_empty());
}

#[test]
fn a_page_typed_but_never_counted_as_visited_is_deleted_by_time() {
    let typed = page("https://typed.example/", "Typed", 0, 1, 0);
    let (folder, store) = with(&[typed, page("https://none.example/", "None", 0, 0, 0)]);
    assert_eq!(found(&store, ""), ["https://typed.example/"]);
    store.delete_since(NOW - DAY).expect("deleted");
    assert!(everything(&store).is_empty());
    assert!(!on_disk(folder.path(), "typed.example"));
}

#[test]
fn replacing_history_drops_obsolete_metadata_even_when_the_address_stays() {
    let mut before = page("https://a.example/", "Obsolete", 2, 0, 0);
    before.favicon_url = Some("https://a.example/previous.png".into());
    for title in ["", "Updated"] {
        for icon in [None, Some("https://a.example/latest.png")] {
            for bookmarked in [false, true] {
                let (folder, store) = with(std::slice::from_ref(&before));
                let mut next = page(&before.url, title, 1, 0, 1);
                next.favicon_url = icon.map(str::to_owned);
                if bookmarked {
                    let mark = page(&before.url, "Saved", 0, 0, 0);
                    store.replace_bookmarks(&storable(&[mark])).unwrap();
                }
                store
                    .replace_history(&storable(std::slice::from_ref(&next)))
                    .unwrap();
                if bookmarked {
                    next.is_bookmark = true;
                    next.title = "Saved".into();
                }
                let check = |store: &LocalStore| {
                    assert_eq!(everything(store)[&next.url], next);
                    assert!(found(store, "obsolete").is_empty());
                };
                check(&store);
                for removed in ["Obsolete", "previous.png"] {
                    assert!(!on_disk(folder.path(), removed), "{removed}");
                }
                drop(store);
                check(&opened(folder.path()));
            }
        }
    }
}

#[test]
fn a_partial_history_update_still_keeps_the_known_title_and_icon() {
    let mut before = page("https://a.example/", "Known", 1, 0, 0);
    before.favicon_url = Some("https://a.example/known.png".into());
    let (_folder, store) = with(std::slice::from_ref(&before));
    record(&store, &[page(&before.url, "", 2, 0, 0)]);
    before.visit_count = 2;
    assert_eq!(store.query_instant("known", NOW, 9), [before]);
}

#[test]
fn removing_a_bookmark_with_visits_erases_its_title_and_icon() {
    let visit = page("https://a.example/", "", 3, 1, 0);
    let mut mark = page(&visit.url, "Personal label", 0, 0, 0);
    mark.favicon_url = Some("https://a.example/mark.png".into());
    let (folder, store) = with(std::slice::from_ref(&visit));
    store.replace_bookmarks(&storable(&[mark])).unwrap();
    assert_eq!(found(&store, "personal").len(), 1);
    store.replace_bookmarks(&[]).unwrap();
    assert_eq!(everything(&store)[&visit.url], visit);
    for removed in ["Personal label", "mark.png"] {
        assert!(!on_disk(folder.path(), removed), "{removed}");
    }
    drop(store);
    assert_eq!(everything(&opened(folder.path()))[&visit.url], visit);
}

#[test]
fn a_removed_bookmark_leaves_the_disk_at_once() {
    let (folder, store) = with(&[]);
    let mark = page("https://mark.example/", "Quiet mark", 0, 0, 0);
    store
        .replace_bookmarks(&storable(&[mark]))
        .expect("bookmarks");
    let asked = store.sync_ticket();
    store.replace_bookmarks(&[]).expect("no bookmarks");
    for left in ["mark.example", "Quiet mark"] {
        assert!(!on_disk(folder.path(), left), "{left}");
    }
    let after = store.record_history(asked, &[]);
    assert!(after.is_ok(), "bookmarks are not a deletion: {after:?}");
}

#[test]
fn an_oversized_file_opens_within_the_limit_and_still_deletes_everything() {
    let (folder, store) = with(&[page("https://a.example/", "A", 1, 0, 0)]);
    drop(store);
    edit(
        &folder.path().join(DATABASE_FILE),
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10500)
         INSERT INTO pages SELECT 'https://n' || i || '.example/', '', 1, 0, 1, 0, NULL,
         'n' || i || '.example' FROM n",
    );
    let store = opened(folder.path());
    assert_eq!(everything(&store).len(), MOST_PAGES);
    store.delete_since(0).expect("deleted");
    assert!(everything(&store).is_empty());
    drop(store);
    assert!(everything(&opened(folder.path())).is_empty());
}

#[test]
fn history_read_before_a_deletion_cannot_bring_pages_back() {
    let pages = [page("https://a.example/", "A", 1, 0, 0)];
    let (_folder, store) = with(&pages);
    let asked = store.sync_ticket();
    store.clear_all().expect("cleared");
    let late = store.record_history(asked, &storable(&pages));
    assert!(matches!(late, Err(LocalStoreError::Refused(_))), "{late:?}");
    assert!(everything(&store).is_empty());
    record(&store, &pages);
    assert_eq!(everything(&store).len(), 1);
}

#[test]
fn incognito_and_unsafe_pages_cannot_be_made_storable() {
    let visit = page("https://a.example/", "A", 1, 0, 0);
    assert!(StorablePage::new(Browsing::Incognito, &visit).is_none());
    for url in [
        "",
        "a.example",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "ardia://settings",
        "https://me:secret@a.example/",
        "https://a.example/\u{202e}gpj",
        "https://a.example/\nx",
        &format!("https://a.example/{}", "x".repeat(4096)),
    ] {
        let page = page(url, "A", 1, 0, 0);
        assert!(
            StorablePage::new(Browsing::Regular, &page).is_none(),
            "{url}"
        );
    }
}

#[test]
fn the_cache_stays_bounded_and_drops_little_used_old_pages_first() {
    let mut pages: Vec<_> = (0..MOST_PAGES)
        .map(|n| page(&format!("https://n{n}.example/"), "", 1, 0, 30))
        .collect();
    pages[0] = page("https://typed.example/", "", 1, 1, 300);
    pages[1] = page("https://oldest.example/", "", 1, 0, 200);
    let (_folder, store) = with(&pages);
    record(&store, &[page("https://new.example/", "", 1, 0, 0)]);
    assert_eq!(everything(&store).len(), MOST_PAGES);
    assert!(found(&store, "oldest").is_empty());
    assert_eq!(found(&store, "typed").len(), 1);
    assert_eq!(found(&store, "new.").len(), 1);

    let marks: Vec<_> = (0..=MOST_BOOKMARKS)
        .map(|n| page(&format!("https://mark{n}.example/"), "", 0, 0, 0))
        .collect();
    let before = everything(&store);
    let refused = store.replace_bookmarks(&storable(&marks));
    assert!(matches!(refused, Err(LocalStoreError::Refused(_))));
    assert_eq!(everything(&store), before);
    store
        .replace_bookmarks(&storable(&marks[1..]))
        .expect("bookmarks");
    let kept = everything(&store);
    assert_eq!(kept.len(), MOST_PAGES);
    let marked = kept.values().filter(|page| page.is_bookmark).count();
    assert_eq!(marked, MOST_BOOKMARKS);
}

#[test]
fn a_file_this_version_did_not_write_is_replaced_by_an_empty_cache() {
    type Damage = fn(&Path);
    let edits: [(&str, Damage); 7] = [
        ("garbage", |path| {
            fs::write(path, "not a database".repeat(900)).expect("written");
        }),
        ("cut short", |path| {
            let bytes = fs::read(path).expect("read");
            fs::write(path, &bytes[..bytes.len() / 2]).expect("written");
        }),
        ("a newer version", |path| {
            edit(path, "PRAGMA user_version = 2")
        }),
        ("an extra trigger", |path| {
            edit(
                path,
                "CREATE TRIGGER t AFTER DELETE ON pages BEGIN SELECT 1; END",
            );
        }),
        ("a script address", |path| {
            edit(path, "UPDATE pages SET url = 'javascript:alert(1)'");
        }),
        ("a flag that is neither 0 nor 1", |path| {
            edit(path, "UPDATE pages SET is_bookmark = 2");
        }),
        ("a wrong host", |path| {
            edit(path, "UPDATE pages SET host = 'b'")
        }),
    ];
    for (name, damage) in edits {
        let (folder, store) = with(&[page("https://a.example/", "A", 1, 0, 0)]);
        drop(store);
        damage(&folder.path().join(DATABASE_FILE));
        let store = opened(folder.path());
        assert!(everything(&store).is_empty(), "{name}");
        record(&store, &[page("https://b.example/", "B", 1, 0, 0)]);
        drop(store);
        assert_eq!(everything(&opened(folder.path())).len(), 1, "{name}");
    }
}

fn edit(path: &Path, sql: &str) {
    let conn = Connection::open(path).expect("opened");
    conn.execute_batch(sql).expect("edited");
}

#[test]
fn a_cache_in_use_is_refused_and_left_alone() {
    let (folder, store) = with(&[page("https://a.example/", "A", 1, 0, 0)]);
    let second = LocalStore::open(folder.path()).err();
    assert!(
        matches!(second, Some(LocalStoreError::Sqlite(_))),
        "{second:?}"
    );
    record(&store, &[page("https://b.example/", "B", 1, 0, 0)]);
    drop(store);
    assert_eq!(everything(&opened(folder.path())).len(), 2);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn whatever_is_stored_reads_back_unchanged(url in "https?://[a-z]{1,8}\\.[a-z]{2,4}(/[ -~]{0,24})?", title in ".{0,40}") {
        let page = page(&url, &title, 1, 0, 0);
        if let Some(kept) = StorablePage::new(Browsing::Regular, &page) {
            let folder = tempfile::tempdir().expect("a scratch folder");
            let store = opened(folder.path());
            store.record_history(store.sync_ticket(), &[kept]).expect("recorded");
            let before = everything(&store);
            drop(store);
            prop_assert_eq!(before.len(), 1);
            prop_assert_eq!(before, everything(&opened(folder.path())));
        }
    }
}
