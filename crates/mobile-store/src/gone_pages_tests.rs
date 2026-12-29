use rusqlite::Connection;

use super::*;
use crate::history::{
    Transition, VisitInput, delete_range, delete_urls, delete_visits, newest, record,
};

const PAGES: [&str; 4] = [
    "https://a.example/page",
    "https://a.example/page/#part",
    "https://a.example/page#/route",
    "https://a.example/page//",
];
const SPACES: [Option<&str>; 2] = [None, Some("work")];
const ASKED: [&str; 8] = [
    "https://a.example/page",
    "https://a.example/page/",
    "https://a.example/page//",
    "https://a.example/page#other",
    "https://a.example/page#/route",
    "https://a.example/page2",
    "https://a.example/page?q",
    "https://a.example/",
];

fn store_of(kept: usize) -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    crate::schema::migrate(&mut conn).unwrap();
    let tx = conn.transaction().unwrap();
    for (at, (space, url)) in SPACES
        .iter()
        .flat_map(|space| PAGES.map(|url| (space, url)))
        .enumerate()
    {
        if kept & (1 << at) != 0 {
            record(
                &tx,
                &VisitInput {
                    url: url.to_owned(),
                    title: String::new(),
                    transition: Transition::Link,
                    space_id: space.map(str::to_owned),
                    visited_ms: i64::try_from(at).unwrap(),
                    is_private: false,
                },
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    conn
}

type Seen = Vec<(String, Space)>;

fn visits(conn: &Connection) -> Seen {
    let all = newest(conn, u32::MAX).unwrap();
    all.into_iter().map(|v| (v.url, v.space_id)).collect()
}

type Asked = Option<(&'static str, Option<Option<&'static str>>)>;

fn check(before: &Seen, after: &Seen, asked: Asked, gone: &GonePages, what: &str) {
    let has = |visits: &Seen, url: &str, space: Option<Option<&str>>| {
        visits.iter().any(|(of, at)| {
            page_key(of) == page_key(url) && space.is_none_or(|space| at.as_deref() == space)
        })
    };
    let mut deleted: Seen = before.clone();
    for visit in after {
        let at = deleted.iter().position(|v| v == visit).unwrap();
        deleted.remove(at);
    }
    if let Some((url, Some(space))) = asked {
        deleted.push((url.to_owned(), space.map(str::to_owned)));
    }
    let asked_for = |url: &str| asked.is_some_and(|(page, _)| page_key(page) == page_key(url));
    for url in ASKED {
        for space in SPACES {
            let expected = if has(after, url, None) {
                has(&deleted, url, Some(space)) && !has(after, url, Some(space))
            } else {
                has(&deleted, url, None) || asked_for(url)
            };
            assert_eq!(
                gone.covers(url, space),
                expected,
                "{what}: {url} in {space:?}, before {before:?}, after {after:?}"
            );
        }
    }
}

#[test]
fn a_page_is_gone_exactly_when_a_deletion_left_no_visit_to_it() {
    for kept in 0..1usize << (PAGES.len() * SPACES.len()) {
        let run = |what: &str, asked: Asked, delete: &dyn Fn(&Transaction<'_>) -> GonePages| {
            let mut conn = store_of(kept);
            let before = visits(&conn);
            let tx = conn.transaction().unwrap();
            let gone = delete(&tx);
            tx.commit().unwrap();
            check(&before, &visits(&conn), asked, &gone, what);
        };
        for id in 1..=8 {
            run("one visit", None, &|tx| delete_visits(tx, &[id]).unwrap().1);
        }
        for (from, to) in [(0, 8), (0, 4), (2, 6), (4, 4)] {
            run("a time range", None, &|tx| {
                delete_range(tx, from, to).unwrap().1
            });
        }
        for url in PAGES {
            for space in [None, Some(None), Some(Some("work"))] {
                run("an address", Some((url, space)), &|tx| {
                    delete_urls(tx, &[url.to_owned()], space).unwrap().1
                });
            }
        }
    }
}

#[test]
fn deletions_add_up_until_everything_is_gone() {
    let one = |space: Option<&str>, page: &str| GonePages {
        by_space: HashMap::from([(space.map(str::to_owned), HashSet::from([page.to_owned()]))]),
        ..GonePages::default()
    };
    let mut gone = GonePages::default();
    assert!(gone.is_empty());
    gone.add(one(Some("work"), "https://a.example"));
    gone.add(one(Some("work"), "https://b.example"));
    gone.add(one(None, "https://c.example"));
    assert!(gone.covers("https://a.example/", Some("work")));
    assert!(gone.covers("https://b.example/#part", Some("work")));
    assert!(!gone.covers("https://a.example/", None));
    assert!(gone.covers("https://c.example/", None));
    assert!(!gone.covers("https://c.example/", Some("work")));
    gone.add(GonePages::everything());
    gone.add(one(None, "https://c.example"));
    assert_eq!(gone, GonePages::everything());
    assert!(gone.covers("https://never.example/", Some("home")));
}

#[test]
fn only_pages_without_a_visit_stay_gone() {
    let every = || PAGES.iter().map(|url| page_key(url));
    let answers = [
        GonePages {
            everywhere: every().collect(),
            ..GonePages::default()
        },
        GonePages {
            by_space: SPACES
                .map(|space| (space.map(str::to_owned), every().collect()))
                .into(),
            ..GonePages::default()
        },
        GonePages::everything(),
    ];
    for kept in 0..1usize << (PAGES.len() * SPACES.len()) {
        let conn = store_of(kept);
        let left = visits(&conn);
        for answer in &answers {
            let mut gone = answer.clone();
            gone.keep_visited(&conn).unwrap();
            for url in PAGES {
                for space in SPACES {
                    let is_left = left
                        .iter()
                        .any(|(of, at)| page_key(of) == page_key(url) && at.as_deref() == space);
                    assert_eq!(
                        gone.covers(url, space),
                        !is_left,
                        "{url} in {space:?}, history {left:?}"
                    );
                }
            }
        }
    }
}
