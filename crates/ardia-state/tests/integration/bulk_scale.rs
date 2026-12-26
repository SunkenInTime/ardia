use std::hint::black_box;
use std::time::Instant;

use crate::common::World;
use ardia_state::actions::Action;
use ardia_state::arrangement::Arrangement;
use ardia_state::auto_clean_up::candidates;
use ardia_state::ids::{BookmarkId, IdGen, TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::splits::SplitSide;
use ardia_state::state::BrowserState;

const TABS: usize = 2_000;

fn world_of(tabs: usize) -> (World, WindowId, Vec<TabId>) {
    let mut w = World::new();
    let window = w.open();
    let ids = (0..tabs)
        .map(|i| w.open_tab(&window, &format!("https://site{i}.example.com/page/{i}")))
        .collect();
    (w, window, ids)
}

fn timed(w: &World, runs: usize, act: impl Fn(&mut BrowserState, &IdGen)) -> f64 {
    let mut times: Vec<f64> = (0..runs)
        .map(|run| {
            let mut state = w.state.clone();
            let ids = IdGen::with_launch(format!("bulk-{run}").as_str());
            let start = Instant::now();
            act(&mut state, &ids);
            let took = start.elapsed().as_secs_f64() * 1e3;
            black_box(state);
            took
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

#[test]
fn clean_up_and_synced_closes_record_where_each_tab_was() {
    for synced in [false, true] {
        let mut w = World::new();
        let window = w.open();
        let other = w.create_profile("Other");
        let mut tabs = Vec::new();
        for i in 0..60usize {
            let url = format!("https://site{i}.example.com/");
            tabs.push(if i % 3 == 0 {
                w.tab_in(&window, &other, &url)
            } else {
                w.open_tab(&window, &url)
            });
        }
        let closing: Vec<TabId> = tabs.iter().rev().step_by(4).cloned().collect();
        let before = w.state.clone();
        w.act(if synced {
            Action::CloseSyncedTabs {
                tabs: closing.clone(),
            }
        } else {
            Action::CleanUpTabs {
                tabs: closing.clone(),
            }
        });
        let lists = &w.state.closed;
        let entries = if synced {
            &lists.tabs
        } else {
            &lists.cleaned_tabs
        };
        let closed: Vec<&TabId> = closing
            .iter()
            .filter(|id| w.state.tab(id.as_str()).is_none())
            .collect();
        assert!(closed.len() + 2 >= closing.len());
        assert_eq!(entries.len(), closed.len());
        for (entry, id) in entries.iter().zip(closed) {
            let tab = before.tab(id.as_str()).unwrap();
            let index = before.windows[&window].tab_ids.iter().position(|t| t == id);
            assert_eq!(entry.tab_id.as_ref(), Some(id));
            assert_eq!(Some(entry.index), index);
            assert_eq!(
                entry.profile_index,
                before.profile_index(&window, &tab.profile_id, id)
            );
        }
    }
}

#[test]
fn closing_a_tab_shares_the_closed_windows_it_did_not_change() {
    let (mut w, window, tabs) = world_of(4);
    let closing = w.open();
    w.open_tab(&closing, "https://closed.example.com/");
    w.act(Action::CloseWindow { window: closing });
    let before = w.state.clone();
    w.close(&[&tabs[1]]);
    assert_eq!(w.state.closed.tabs.len(), before.closed.tabs.len() + 1);
    assert_eq!(before.closed.windows.len(), 1);
    assert!(std::ptr::eq(
        &before.closed.windows[0],
        &w.state.closed.windows[0]
    ));
    assert!(w.state.windows.contains_key(&window));
}

#[test]
fn bookmark_removal_records_each_first_place_once() {
    let ids = IdGen::with_launch("bulk-places");
    let mut tree = ardia_state::bookmarks::BookmarkTree::new("places", 0);
    let bar = tree.bar();
    let folder = tree.add_folder(&ids, &bar, None, "Folder", 0).unwrap();
    let mut picked = Vec::new();
    for i in 0..40usize {
        let parent = if i % 2 == 0 { &bar } else { &folder };
        let url = format!("https://b{i}.example/");
        picked.push(tree.add_url(&ids, parent, None, "Page", &url, 0).unwrap());
    }
    let mut wanted: Vec<BookmarkId> = picked.iter().rev().step_by(3).cloned().collect();
    let once = wanted.clone();
    wanted.extend(once.iter().take(4).cloned());
    wanted.push(BookmarkId::new("missing"));
    let removed = tree.removal_of(&wanted);
    assert_eq!(removed.places.len(), once.len());
    for (place, id) in removed.places.iter().zip(&once) {
        let siblings = tree.children(place.parent.as_str());
        assert_eq!(&place.id, id);
        assert_eq!(Some(place.index), siblings.iter().position(|c| c == id));
    }
    assert!(tree.can_remove_any(&wanted));
    assert!(!tree.can_remove_any(&[BookmarkId::new("missing"), bar]));
    wanted.push(folder);
    let with_folder = tree.removal_of(&wanted);
    assert!(
        with_folder
            .places
            .iter()
            .all(|p| p.parent != wanted[wanted.len() - 1])
    );
}

fn compared_pairwise(a: &str, b: &str) -> bool {
    fn parts(url: &str) -> (&str, &str) {
        let page = url.split_once('#').map_or(url, |(page, _)| page);
        let (path, query) = page.split_at(page.find('?').unwrap_or(page.len()));
        (path.strip_suffix('/').unwrap_or(path), query)
    }
    let ((a_path, a_query), (b_path, b_query)) = (parts(a), parts(b));
    a_query == b_query && ardia_state::omnibox::url::same_page(a_path, b_path)
}

#[test]
fn pages_compare_the_same_by_form_as_in_pairs() {
    let bases = [
        "chrome://settings",
        "ardia://settings",
        "chrome://settings/passwords",
        "ardia://settings/passwords",
        "view-source:chrome://settings",
        "view-source:ardia://settings",
        "https://a.example",
        "https://a.example/page",
        "http://a.example",
        "about:blank",
        "",
        "Chrome://settings",
    ];
    let urls: Vec<String> = bases
        .iter()
        .flat_map(|base| {
            ["", "/", "//", "?q=1", "/?q=1", "#x", "/#x", "?q=1#x"]
                .map(|end| format!("{base}{end}"))
        })
        .collect();
    for a in &urls {
        for b in &urls {
            assert_eq!(
                ardia_state::tabs::same_page_key(a, b),
                compared_pairwise(a, b),
                "{a} and {b}"
            );
        }
    }
}

#[test]
fn bench_bulk_actions() {
    if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
        return;
    }
    let (mut w, window, tabs) = world_of(TABS);
    let now = w.now;
    let unused = timed(&w, 9, |state, _| {
        black_box(candidates(state, &window, 86_400_000, now, None));
    });
    println!("unused tab count, {TABS} pages: {unused:.3} ms");

    let half: Vec<TabId> = tabs.iter().step_by(2).cloned().collect();
    let clean = timed(&w, 5, |state, ids| {
        let tabs = half.clone();
        state.apply(Action::CleanUpTabs { tabs }, now, ids).unwrap();
    });
    println!("clean up {} of {TABS} tabs: {clean:.3} ms", half.len());

    let synced = timed(&w, 5, |state, ids| {
        let tabs = half.clone();
        state
            .apply(Action::CloseSyncedTabs { tabs }, now, ids)
            .unwrap();
    });
    println!(
        "synced close of {} of {TABS} tabs: {synced:.3} ms",
        half.len()
    );

    let profile = w.default_profile();
    let from = Arrangement::of(&w.state, &window, &profile).unwrap();
    let mut to = from.clone();
    to.tabs.rotate_left(1);
    let undo = timed(&w, 5, |state, ids| {
        let (from, to) = (Box::new(from.clone()), Box::new(to.clone()));
        state
            .apply(Action::Rearrange { from, to }, now, ids)
            .unwrap();
    });
    println!("undo a sidebar move, {TABS} tabs: {undo:.3} ms");

    for i in 0..10usize {
        let closing = w.open();
        for t in 0..200usize {
            w.open_tab(&closing, &format!("https://closed{i}.example.com/{t}"));
        }
        w.act(Action::CloseWindow { window: closing });
    }
    let one = tabs[TABS / 2].clone();
    let close = timed(&w, 21, |state, ids| {
        let held = state.clone();
        let tabs = vec![one.clone()];
        state
            .apply(
                Action::CloseTabs {
                    tabs,
                    last_closes_window: false,
                },
                now,
                ids,
            )
            .unwrap();
        black_box(held);
    });
    println!("close one tab, 10 closed windows of 200: {close:.3} ms");
}

#[test]
fn undoing_a_clear_puts_every_page_back_where_it_was() {
    let (mut w, window, tabs) = world_of(40);
    let other = w.create_profile("Other");
    for i in 0..6usize {
        w.tab_in(&window, &other, &format!("https://other{i}.example.com/"));
    }
    w.set_pin(&tabs[3], Some(TabPin::TILE));
    w.set_pin(&tabs[5], Some(TabPin::Row));
    for (name, at) in [("First", 10), ("Second", 20)] {
        w.act(Action::CreateGroup {
            name: name.into(),
            tabs: vec![tabs[at].clone(), tabs[at + 7].clone(), tabs[at + 3].clone()],
        });
    }
    w.act(Action::DropIntoSplit {
        tab: tabs[31].clone(),
        anchor: tabs[30].clone(),
        side: SplitSide::Right,
    });
    let before = w.state.clone();
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
    assert!(w.order(&window).len() < before.windows[&window].tab_ids.len());
    w.act(Action::UndoClear {
        window: window.clone(),
    });
    let mut had_pages = before.windows[&window].tab_ids.clone();
    had_pages.retain(|id| !before.tab(id.as_str()).unwrap().url.is_empty());
    assert!(had_pages.len() >= 46);
    assert_eq!(w.order(&window), had_pages);
    assert_eq!(w.state.splits.len(), before.splits.len());
    let members = |s: &BrowserState| -> Vec<(String, Vec<TabId>)> {
        let mut all: Vec<_> = s
            .groups
            .values()
            .map(|g| (g.id.to_string(), g.tab_ids.clone()))
            .collect();
        all.sort();
        all
    };
    assert_eq!(members(&w.state), members(&before));
}

#[test]
fn bench_undoing_a_clear() {
    if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
        return;
    }
    let (mut w, window, tabs) = world_of(1_000);
    for g in 0..40usize {
        w.act(Action::CreateGroup {
            name: format!("Group {g}"),
            tabs: tabs[g * 10..g * 10 + 10].to_vec(),
        });
    }
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
    let now = w.now;
    let undo = timed(&w, 5, |state, ids| {
        let window = window.clone();
        state.apply(Action::UndoClear { window }, now, ids).unwrap();
    });
    println!("undo clearing 1000 tabs in 40 groups: {undo:.3} ms");
}

#[test]
fn bench_bulk_bookmark_removal() {
    if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
        return;
    }
    let ids = IdGen::with_launch("bulk-bookmarks");
    let mut tree = ardia_state::bookmarks::BookmarkTree::new("bulk", 0);
    let bar = tree.bar();
    let folder = tree.add_folder(&ids, &bar, None, "Many", 0).unwrap();
    let all: Vec<BookmarkId> = (0..5_000)
        .map(|i| {
            tree.add_url(
                &ids,
                &folder,
                None,
                "Page",
                &format!("https://b{i}.example"),
                0,
            )
            .unwrap()
        })
        .collect();
    let start = Instant::now();
    black_box(tree.removal_of(&all));
    let removal = start.elapsed().as_secs_f64() * 1e3;
    let start = Instant::now();
    assert_eq!(tree.remove_many(&all), all.len());
    let remove = start.elapsed().as_secs_f64() * 1e3;
    println!("bookmarks, 5000 in a folder: plan {removal:.3} ms, remove {remove:.3} ms");
}
